<template>
  <div class="flex flex-col h-full" @keydown="onKeydown">
    <!-- Search header -->
    <div class="px-6 py-4 border-b border-border-default bg-surface-base">
      <div class="flex gap-2 items-center">
        <input
          ref="searchInput"
          type="text"
          v-model="rawQuery"
          @input="onSearchInput"
          placeholder="Search messages... (try from:player or in:channel)"
          class="flex-1 px-4 py-2 bg-surface-elevated border border-border-light rounded text-text-primary focus:outline-none focus:border-accent-gold"
        />
        <button
          @click="refresh()"
          :disabled="loading"
          class="w-9 h-9 p-0 bg-surface-elevated border border-border-light rounded text-text-primary text-xl cursor-pointer transition-all flex items-center justify-center hover:bg-border-default hover:border-border-hover disabled:opacity-50 disabled:cursor-not-allowed"
          title="Refresh"
        >
          &#10227;
        </button>
      </div>

      <!-- Active filter chips -->
      <div
        v-if="parsed.sender || parsed.channel || parsed.textWords.length > 0"
        class="flex gap-2 mt-2 flex-wrap"
      >
        <span
          v-for="(word, i) in parsed.rawTokens.length > 0
            ? parsed.rawTokens
            : parsed.textWords"
          :key="'text-' + word + '-' + i"
          class="inline-flex items-center gap-1 px-2.5 py-1 bg-text-secondary/15 text-text-primary text-sm rounded-full"
        >
          {{ word }}
          <button
            @click="removeTextWord(word)"
            class="ml-0.5 w-4 h-4 flex items-center justify-center bg-transparent border-none text-text-muted cursor-pointer hover:text-text-primary text-xs leading-none"
          >
            &times;
          </button>
        </span>
        <span
          v-if="parsed.sender"
          class="inline-flex items-center gap-1 px-2.5 py-1 bg-accent-blue/15 text-accent-blue text-sm rounded-full"
        >
          from:{{ parsed.sender }}
          <button
            @click="removeOperator('from')"
            class="ml-0.5 w-4 h-4 flex items-center justify-center bg-transparent border-none text-accent-blue/60 cursor-pointer hover:text-accent-blue text-xs leading-none"
          >
            &times;
          </button>
        </span>
        <span
          v-if="parsed.channel"
          class="inline-flex items-center gap-1 px-2.5 py-1 bg-accent-gold/15 text-accent-gold text-sm rounded-full"
        >
          in:{{ parsed.channel }}
          <button
            @click="removeOperator('in')"
            class="ml-0.5 w-4 h-4 flex items-center justify-center bg-transparent border-none text-accent-gold/60 cursor-pointer hover:text-accent-gold text-xs leading-none"
          >
            &times;
          </button>
        </span>
      </div>

      <!-- Day-log mode: the clicked entry in its real log; the query box above
           stays live, so refining and jumping to another result is one edit away -->
      <div
        v-if="dayLogMode"
        class="mt-2 flex items-center gap-3 text-xs text-text-muted flex-wrap"
      >
        <span>
          Showing the full log for
          <span class="font-semibold text-accent-gold">{{
            dateNav.activeDay.value
          }}</span>
          <span v-if="windowTotal !== undefined && windowTotal > 0">
            — {{ windowTotal.toLocaleString() }} messages</span
          >
        </span>
        <button
          @click="backToResults"
          class="px-3 py-1 bg-surface-elevated border border-border-light rounded text-text-secondary text-xs cursor-pointer hover:bg-surface-hover hover:text-text-primary transition-all"
        >
          &larr; Back to results
        </button>
      </div>

      <!-- Result count -->
      <div
        v-else-if="windowTotal !== undefined"
        class="mt-2 text-xs text-text-muted"
      >
        {{ windowTotal.toLocaleString() }} matching message{{
          windowTotal === 1 ? "" : "s"
        }}
        {{
          dateNav.activeDay.value
            ? `on ${dateNav.activeDay.value}`
            : "across all history"
        }}
      </div>
    </div>

    <!-- Results / day log -->
    <ChatMessageList
      ref="listRef"
      :messages="messages"
      :loading="loading || insertPending"
      :has-more="hasMore && !insertPending"
      :has-newer="hasNewer && !insertPending"
      :show-channel="true"
      :sort-order="sortOrder"
      :clickable="!dayLogMode"
      :highlight-id="jumpTargetId ?? undefined"
      :highlight-terms="parsed.termKinds"
      :date-nav="dateNav"
      :window-start="offset"
      :window-total="windowTotal"
      :seek-token="seekToken"
      @load-more="loadMore"
      @load-newer="loadNewer"
      @toggle-sort="toggleSort"
      @message-click="onMessageClick"
    />
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted, nextTick, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { ChatMessage, ChatFilter } from "../../types/database";
import ChatMessageList from "./ChatMessageList.vue";
import { parseSearchQuery } from "../../utils/parseSearchQuery";
import { useChatDateNav } from "../../composables/useChatDateNav";

const rawQuery = ref("");
const messages = ref<ChatMessage[]>([]);
const loading = ref(false);
const hasMore = ref(true);
const hasNewer = ref(false);
/** Index (within the current window's query) of the FIRST loaded row */
const offset = ref(0);
const sortOrder = ref<"asc" | "desc">("desc");
const searchInput = ref<HTMLInputElement>();
const listRef = ref<InstanceType<typeof ChatMessageList>>();
const resultCount = ref<number | null>(null);
const LIMIT = 100;

// Date navigation
const dateNav = useChatDateNav();

// Day-log mode: clicking a result opens the entry inside its day's real log
// (channel colours, rows on both sides, pagination that does not dead-end)
// instead of a fixed context window. The query box stays live above it.
const dayLogMode = ref(false);
const dayLogCount = ref(0);
const jumpTargetId = ref<number | null>(null);
let jumpTarget: ChatMessage | null = null;
const seekToken = ref(0);
/** Day selection to restore when leaving day-log mode */
let preJumpDay: string | null = null;
/** True while this view sets the day itself (jump / back to results), so the
 *  day watcher does not start a competing load */
let selfSelectingDay = false;

let searchTimeout: number | null = null;
// Query generation: bumped whenever the query changes — a page-0 results
// load AND a new day-log window (seek / day start). Ordinary pagination must
// NOT bump it — if it did, a page-2 start racing the page-0 count would discard
// the only count response and later pages never request another one, leaving
// the label empty. A late count from a retired query must not set hasMore for
// the live window. Search generation guards row writes within one query.
let queryGeneration = 0;
let searchGeneration = 0;
/** An insert arrived after the current window was fetched: totals are stale
 *  and more rows may exist, so drop the exhausted facts until the next load. */
const insertPending = ref(false);
/** Bumped on every insert; an in-flight count/row fetch that started before it
 *  must not apply stale totals or clear the pending flag. */
let insertEpoch = 0;
let insertMounted = true;
let unlistenInsert: UnlistenFn | null = null;
let rebuildQueued = false;
let rebuildSeq = 0;
/** Only the newest count flight for a query/epoch may commit its total. */
let recountSeq = 0;
/** Set only while the list is actually mounted and focused (at insert time),
 *  never sampled during a rebuild when the container is unmounted. */
let pendingFocusRestore = false;
/** Coalesce rebuilds so an insert burst (or scrolling during count latency)
 *  cannot cancel every in-flight count and leave pending latched forever.
 *  Supersession is tracked by rebuildSeq, not searchGeneration: refresh()
 *  delegates to a loader that bumps searchGeneration by design, so comparing
 *  that generation across the await would make the focus block unreachable. */
function scheduleRebuild(): void {
  if (!insertMounted || rebuildQueued) return;
  const seq = ++rebuildSeq;
  rebuildQueued = true;
  void nextTick().then(async () => {
    rebuildQueued = false;
    if (!insertMounted || seq !== rebuildSeq) return;
    // An automatic rebuild must not pull focus away from the live search box.
    await refresh(false);
    // A newer rebuild owns the restore flag; only this rebuild may clear it.
    if (seq !== rebuildSeq) return;
    if (pendingFocusRestore) {
      await nextTick();
      if (seq !== rebuildSeq) return;
      if (listRef.value?.isFocused()) {
        pendingFocusRestore = false;
      } else {
        const active = document.activeElement;
        if (!active || active === document.body) {
          // Decide here, when rows have remounted, not at queue time.
          listRef.value?.focus();
          await nextTick();
          if (seq !== rebuildSeq) return;
          // Never leave the flag latched: a later insert must not steal focus
          // from wherever the user moved after a no-op focus() attempt.
          pendingFocusRestore = false;
        } else {
          // The user moved focus (e.g. to the search box) — never steal it.
          pendingFocusRestore = false;
        }
      }
    }
    // A failed rebuild never reaches the focus branches: do not leave the
    // restore flag latched into a later insert.
    if (seq === rebuildSeq) pendingFocusRestore = false;
  });
}
/** A failed load must release the pending latch: otherwise loading stays true
 *  (spinner) and every edge guard is dead until a manual toolbar refresh. */
function releasePendingOnFailure(generation: number, epoch: number): void {
  if (generation === searchGeneration && epoch === insertEpoch) {
    insertPending.value = false;
  }
}
/** While an insert is pending the snapshot total no longer describes the
 *  window, so its progress readout is hidden until a fresh count arrives. */
const windowTotal = computed(() =>
  insertPending.value
    ? undefined
    : dayLogMode.value
      ? dayLogCount.value
      : (resultCount.value ?? undefined),
);

const parsed = computed(() => parseSearchQuery(rawQuery.value));

/** Result-list filter: parsed query (text/sender/channel) + day filter */
function resultFilter(): ChatFilter {
  const p = parsed.value;
  return {
    searchText: p.text || undefined,
    sender: p.sender || undefined,
    channel: p.channel || undefined,
    ...dateNav.filterParams(),
  };
}

function fetchPage(
  filter: ChatFilter,
  start: number,
  limit = LIMIT,
): Promise<ChatMessage[]> {
  return invoke<ChatMessage[]>("get_chat_messages", {
    ...filter,
    limit,
    offset: start,
    sortOrder: sortOrder.value,
  });
}

/** An all-duplicate page means the offset window is stale after a non-event
 *  import/purge. Advance past it and recount so pagination makes progress
 *  instead of refetching the same duplicates forever. */
function recoverStalePage(
  generation: number,
  epoch: number,
  filter: ChatFilter,
  direction: "more" | "newer",
  kind: "results" | "day",
): void {
  if (direction === "more") offset.value += LIMIT;
  else offset.value = Math.max(0, offset.value - LIMIT);
  void invoke<number>("count_chat_messages", filter)
    .then((total) => {
      if (generation !== searchGeneration || epoch !== insertEpoch) return;
      if (kind === "results") resultCount.value = total;
      else dayLogCount.value = total;
      hasMore.value = offset.value + messages.value.length < total;
      if (direction === "newer") hasNewer.value = offset.value > 0;
    })
    .catch((e) => console.error("Failed to recount a duplicate page:", e));
}

/** Re-fetch the results total for a captured query/filter. Counts are per
 *  query, so an ordinary page start must not cancel the only in-flight count;
 *  only a new query or an insert invalidates it. A failed count keeps More
 *  available so the next page can re-issue it. */
async function recount(
  countGeneration: number,
  filter: ChatFilter,
  windowGeneration?: number,
): Promise<void> {
  const epoch = insertEpoch;
  const seq = ++recountSeq;
  try {
    const n = await invoke<number>("count_chat_messages", filter);
    // A later count for the same query/epoch supersedes this one: never let
    // an older flight commit a total or clear the pending latch.
    if (
      seq !== recountSeq ||
      countGeneration !== queryGeneration ||
      (windowGeneration !== undefined && windowGeneration !== searchGeneration)
    )
      return;
    if (epoch !== insertEpoch) {
      scheduleRebuild();
      return;
    }
    resultCount.value = n;
    hasMore.value = offset.value + messages.value.length < n;
    insertPending.value = false;
  } catch (e) {
    if (seq !== recountSeq) return;
    console.error("Failed to recount messages:", e);
    // Only this query/window may react to its own failed count: a stale
    // failure must not re-enable More on a different window.
    if (
      countGeneration === queryGeneration &&
      epoch === insertEpoch &&
      (windowGeneration === undefined ||
        windowGeneration === searchGeneration) &&
      resultCount.value === null
    ) {
      hasMore.value = true;
    }
    // A failed count must release the latch too — otherwise loading stays true
    // and the More affordance that would re-issue it is unreachable.
    if (countGeneration === queryGeneration && epoch === insertEpoch) {
      insertPending.value = false;
    }
  }
}

// ─── Results mode ────────────────────────────────────────────────

async function loadResults(reset: boolean) {
  // The common reload path also retries a failed insert subscription.
  if (!insertSubscribed) void subscribeToInserts();
  loading.value = true;
  // Keep the pending flag until a count arrives: rows alone cannot refresh a
  // snapshot total that an insert invalidated.
  const wasPending = insertPending.value;
  const epoch = insertEpoch;
  if (reset) {
    offset.value = 0;
    resultCount.value = null;
    // A fresh query must not inherit the old window's rows or exhausted state:
    // the More path appends, so stale rows would mix two queries if it fails.
    messages.value = [];
    hasMore.value = true;
    hasNewer.value = false;
  }
  const countGeneration = reset ? ++queryGeneration : queryGeneration;
  const generation = ++searchGeneration;
  const start = reset ? 0 : offset.value + messages.value.length;
  // ONE filter for the page and its count: re-deriving it after the await could
  // ask for the count of a query the rendered rows do not belong to.
  const filter = resultFilter();
  try {
    const rows = await fetchPage(filter, start);
    // An insert during the fetch shifts desc indices — discard those rows;
    // the epoch guard in finally schedules an immediate rebuild, and More is
    // blocked while the rebuild is pending.
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    // An index-based page can overlap the window after a non-event import;
    // commit only ids genuinely new to this window.
    const seen = new Set(messages.value.map((m) => m.id));
    const fresh = rows.filter((r) => !seen.has(r.id));
    if (!reset && fresh.length === 0) {
      // A fully duplicate page is a stale offset window, not exhaustion:
      // advance and recount instead of refetching the same page forever.
      recoverStalePage(generation, epoch, filter, "more", "results");
      return;
    }
    messages.value = reset ? fresh : [...messages.value, ...fresh];
    // Exhaustion comes from the page just fetched: a full page always keeps
    // More available, even if a pre-fetch snapshot total says it was the end
    // (a non-event bulk import can add rows between count and append).
    const known = resultCount.value;
    hasMore.value =
      rows.length === LIMIT ||
      (known !== null && offset.value + messages.value.length < known);
    if (
      reset ||
      wasPending ||
      resultCount.value === null ||
      rows.length === 0
    ) {
      // Count over the captured filter (no limit/offset); a page start does
      // not cancel the only in-flight count for this query, and a query with
      // no count yet must re-issue one on its next page.
      // Lease this count to the window that issued it: a racing append's
      // full-page probe must not be overwritten by a fetch-time total.
      void recount(countGeneration, filter, generation);
    }
  } catch (e) {
    console.error("Failed to search messages:", e);
    releasePendingOnFailure(generation, epoch);
  } finally {
    // A superseded loader must not schedule anything — the newer load owns
    // the window. Only the current generation may react to an insert epoch.
    if (generation === searchGeneration) {
      if (epoch !== insertEpoch) {
        // Rows were discarded by an insert: keep loading true so the empty
        // branch cannot claim "No messages found", and rebuild.
        scheduleRebuild();
      } else {
        loading.value = false;
      }
    }
  }
}

function exitDayLog() {
  dayLogMode.value = false;
  dayLogCount.value = 0;
  jumpTargetId.value = null;
  jumpTarget = null;
  hasNewer.value = false;
}

/** Fresh result list for the current query + day filter */
function reloadResults(): Promise<void> {
  exitDayLog();
  return loadResults(true);
}

/** Leave the day log and return to the result list the jump started from */
function backToResults() {
  const day = preJumpDay;
  exitDayLog();
  if (dateNav.activeDay.value !== day) {
    selfSelectingDay = true;
    dateNav.jumpToDay(day);
    void nextTick().then(() => {
      selfSelectingDay = false;
    });
  }
  loadResults(true);
}

// ─── Day-log mode ────────────────────────────────────────────────

/** Open the clicked entry inside its day's log, centred so the rows on both
 *  sides are the real neighbours rather than a fixed ±N sample. */
async function onMessageClick(msg: ChatMessage) {
  // The click originates in the list; record it before clearing rows, since an
  // insert arriving mid-seek samples focus while the container is unmounted.
  if (listRef.value?.isFocused()) pendingFocusRestore = true;
  if (!dayLogMode.value) preJumpDay = dateNav.activeDay.value;
  const day = dateNav.dayOf(msg.timestamp);
  dayLogMode.value = true;
  jumpTarget = msg;
  jumpTargetId.value = msg.id;
  dayLogCount.value = 0;
  messages.value = [];
  offset.value = 0;
  hasMore.value = true;
  hasNewer.value = false;
  if (dateNav.activeDay.value !== day) {
    selfSelectingDay = true;
    dateNav.jumpToDay(day);
    await nextTick();
    selfSelectingDay = false;
  }
  await seekToTarget(msg);
}

/** Load a window centred on `msg` within its day, in the current sort order. */
async function seekToTarget(msg: ChatMessage, focusList = true) {
  // Every fresh seek/jump re-owns the scroll position, even when the target
  // message id is unchanged (toggle-sort, refresh, re-clicking a result).
  seekToken.value += 1;
  const day = dateNav.dayOf(msg.timestamp);
  const bounds = dateNav.boundsForDay(day);
  loading.value = true;
  // A fresh centred window is also reached directly by refresh/toggleSort.
  // Clear the old window before fetching — the More path appends, so keeping
  // its rows/offset would mix two windows if the seek fails.
  messages.value = [];
  offset.value = 0;
  dayLogCount.value = 0;
  hasNewer.value = false;
  hasMore.value = true;
  // Pending stays set until this window's own count lands (below).
  // New day-log query: retire any in-flight results count before issuing this
  // window's own counts, so a late count cannot set hasMore for this window.
  const epoch = insertEpoch;
  ++queryGeneration;
  const generation = ++searchGeneration;
  try {
    // Rows at or before the target's timestamp place it in the window for
    // either sort direction. Rows sharing its exact second (`group`) can be
    // several at once, so the window centres on that run rather than on its
    // first row — a wide run would otherwise push the target out of the page.
    const [total, upTo, group] = await Promise.all([
      invoke<number>("count_chat_messages", { ...bounds }),
      invoke<number>("count_chat_messages", {
        ...bounds,
        endTime: msg.timestamp,
      }),
      invoke<number>("count_chat_messages", {
        ...bounds,
        startTime: msg.timestamp,
        endTime: msg.timestamp,
      }),
    ]);
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    const runSpan = Math.max(1, Math.min(group, LIMIT));
    const runStart = sortOrder.value === "desc" ? total - upTo : upTo - group;
    const start = Math.max(
      0,
      Math.min(
        runStart - Math.floor((LIMIT - runSpan) / 2),
        Math.max(0, total - LIMIT),
      ),
    );
    const rows = await fetchPage(bounds, start);
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    dayLogCount.value = total;
    insertPending.value = false;
    messages.value = rows;
    offset.value = start;
    // Carry the full-page probe: a stale total from an import between count
    // and fetch must not strand the tail at an exact-end boundary.
    hasMore.value = rows.length === LIMIT || start + rows.length < total;
    hasNewer.value = start > 0;
  } catch (e) {
    console.error("Failed to open the message in its day log:", e);
    releasePendingOnFailure(generation, epoch);
  } finally {
    // A superseded loader must not schedule anything — the newer load owns
    // the window. Only the current generation may react to an insert epoch.
    if (generation === searchGeneration) {
      if (epoch !== insertEpoch) {
        // Rows were discarded by an insert: keep loading true so the empty
        // branch cannot claim "No messages found", and rebuild.
        scheduleRebuild();
      } else {
        loading.value = false;
      }
    }
  }
  // Do not steal focus for a discarded seek, or from wherever the user moved
  // while the seek was in flight (e.g. the live search box).
  if (focusList && generation === searchGeneration && epoch === insertEpoch) {
    await nextTick();
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    const active = document.activeElement;
    if (!active || active === document.body) listRef.value?.focus();
    // The seek handled focus itself: a later insert rebuild must not re-focus
    // from body after the user has moved on.
    pendingFocusRestore = false;
  }
}

/** Start of the selected day (day change while browsing a day log) */
async function loadDayLogStart() {
  jumpTarget = null;
  jumpTargetId.value = null;
  const bounds = dateNav.filterParams();
  loading.value = true;
  // Day change / refresh restarts at row 0: clear the old window before fetching
  // so a failed load leaves an empty, honest window — never mixed day rows.
  messages.value = [];
  offset.value = 0;
  dayLogCount.value = 0;
  hasNewer.value = false;
  hasMore.value = true;
  // Pending stays set until this day's count lands (below).
  // New day-log query: retire the previous query's count lease as above.
  const epoch = insertEpoch;
  ++queryGeneration;
  const generation = ++searchGeneration;
  try {
    const [rows, total] = await Promise.all([
      fetchPage(bounds, 0),
      invoke<number>("count_chat_messages", { ...bounds }),
    ]);
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    dayLogCount.value = total;
    insertPending.value = false;
    messages.value = rows;
    offset.value = 0;
    // Same full-page probe as the seek arm: don't trust a stale boundary total.
    hasMore.value = rows.length === LIMIT || rows.length < total;
    hasNewer.value = false;
  } catch (e) {
    console.error("Failed to load the day log:", e);
    releasePendingOnFailure(generation, epoch);
  } finally {
    // A superseded loader must not schedule anything — the newer load owns
    // the window. Only the current generation may react to an insert epoch.
    if (generation === searchGeneration) {
      if (epoch !== insertEpoch) {
        // Rows were discarded by an insert: keep loading true so the empty
        // branch cannot claim "No messages found", and rebuild.
        scheduleRebuild();
      } else {
        loading.value = false;
      }
    }
  }
}

async function loadDayLogMore() {
  const bounds = dateNav.filterParams();
  const start = offset.value + messages.value.length;
  loading.value = true;
  const epoch = insertEpoch;
  const generation = ++searchGeneration;
  try {
    const rows = await fetchPage(bounds, start);
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    if (rows.length === 0) {
      // A stale-high total can make an empty page look like exhaustion.
      // Recount now instead of leaving a More button that only yields empties.
      hasMore.value = true;
      void invoke<number>("count_chat_messages", bounds)
        .then((total) => {
          if (generation !== searchGeneration || epoch !== insertEpoch) return;
          dayLogCount.value = total;
          hasMore.value = offset.value + messages.value.length < total;
        })
        .catch((e) => console.error("Failed to recount the day log:", e));
      return;
    }
    // Same id discipline as the prepend and results append: no duplicate tail.
    const seen = new Set(messages.value.map((m) => m.id));
    const fresh = rows.filter((r) => !seen.has(r.id));
    if (fresh.length === 0) {
      recoverStalePage(generation, epoch, bounds, "more", "day");
      return;
    }
    messages.value = [...messages.value, ...fresh];
    // A full page keeps More even against a stale total (see loadResults).
    hasMore.value =
      rows.length === LIMIT || start + rows.length < dayLogCount.value;
  } catch (e) {
    console.error("Failed to load the day log:", e);
    releasePendingOnFailure(generation, epoch);
  } finally {
    // A superseded loader must not schedule anything — the newer load owns
    // the window. Only the current generation may react to an insert epoch.
    if (generation === searchGeneration) {
      if (epoch !== insertEpoch) {
        // Rows were discarded by an insert: keep loading true so the empty
        // branch cannot claim "No messages found", and rebuild.
        scheduleRebuild();
      } else {
        loading.value = false;
      }
    }
  }
}

async function loadDayLogNewer() {
  const bounds = dateNav.filterParams();
  const previousOffset = offset.value;
  const start = Math.max(0, previousOffset - LIMIT);
  // Fetch exactly the rows missing above the window. Clamping at row 0 must not
  // re-fetch rows the window already holds: that duplicated them in the list and
  // left `offset` at 0 with an oversized window, so the next append resumed past
  // the real end of the window and stranded the rows in between.
  const missing = offset.value - start;
  if (missing <= 0) return;
  loading.value = true;
  const epoch = insertEpoch;
  const generation = ++searchGeneration;
  try {
    const rows = await fetchPage(bounds, start, missing);
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    if (rows.length < missing) {
      // Empty or partial prepend: a block shorter than the requested gap cannot
      // be trusted to end at the old window — a non-event bulk import/purge
      // shifts indices. Committing it would overlap/duplicate loaded rows, and
      // moving offset back would strand the gap. Recount instead of trusting a
      // stale-high total, and re-arm Newer so the rows above the window stay
      // reachable for a safe retry.
      void invoke<number>("count_chat_messages", bounds)
        .then((total) => {
          if (generation !== searchGeneration || epoch !== insertEpoch) return;
          dayLogCount.value = total;
          // A non-event purge can put the whole window past the new total:
          // re-arming Newer there would loop forever on short fetches.
          if (total <= offset.value) {
            void loadDayLogStart();
            return;
          }
          hasMore.value = offset.value + messages.value.length < total;
          // The short fetch may have been transient: re-arm Newer so the user
          // can retry instead of losing the older rows permanently.
          hasNewer.value = offset.value > 0;
        })
        .catch((e) => console.error("Failed to recount the day log:", e));
      return;
    }
    // A full-length block can still cover shifted rows after a non-event
    // import/purge (no insert event fires). Validate by id, not by index: the
    // block [start, offset) sits ABOVE the window. In desc order those are
    // newer rows with greater ids; in asc order the same index range holds
    // older rows with smaller ids. An adjacency-equality check can never pass
    // — rows[last] is at offset-1, messages[0] at offset.
    // Keyset-style anchor: the backend command pages by offset, so enforce the
    // boundary on the fetched rows themselves. Only ids strictly on the newer
    // side (desc) or older side (asc) of the window's first row may be committed
    // — adjacency is then guaranteed by the id relation, not inferred from a
    // direction check that a non-event import can satisfy across a gap.
    const firstId = messages.value[0]?.id;
    const anchored =
      firstId === undefined
        ? rows
        : rows.filter((r) =>
            sortOrder.value === "desc" ? r.id > firstId : r.id < firstId,
          );
    const windowIds = new Set(messages.value.map((m) => m.id));
    const deduped = anchored.filter((r) => !windowIds.has(r.id));
    if (deduped.length === 0) {
      recoverStalePage(generation, epoch, bounds, "newer", "day");
      return;
    }
    messages.value = [...deduped, ...messages.value];
    // Only genuinely new rows shift the window start. A non-event import can
    // fill the gap with a pre-existing boundary row that passes the direction
    // check; committing every fetched id would overlap and the next append
    // would duplicate those rows. One new row consumes one index.
    offset.value = previousOffset - deduped.length;
    hasNewer.value = offset.value > 0;
    // Recompute from the page just fetched: never carry a stale true forward,
    // but keep More on a full probe so an import between count and fetch cannot
    // strand the tail.
    hasMore.value =
      rows.length === LIMIT ||
      offset.value + messages.value.length < dayLogCount.value;
  } catch (e) {
    console.error("Failed to load the day log:", e);
    releasePendingOnFailure(generation, epoch);
  } finally {
    // A superseded loader must not schedule anything — the newer load owns
    // the window. Only the current generation may react to an insert epoch.
    if (generation === searchGeneration) {
      if (epoch !== insertEpoch) {
        // Rows were discarded by an insert: keep loading true so the empty
        // branch cannot claim "No messages found", and rebuild.
        scheduleRebuild();
      } else {
        loading.value = false;
      }
    }
  }
}

// ─── Toolbar / pagination plumbing ───────────────────────────────

function loadMore() {
  // A pending insert invalidates the snapshot total and offsets: wait for the
  // scheduled rebuild instead of paging against stale bookkeeping.
  if (loading.value || insertPending.value) return;
  if (dayLogMode.value) void loadDayLogMore();
  else void loadResults(false);
}

function loadNewer() {
  if (loading.value || insertPending.value || !dayLogMode.value) return;
  void loadDayLogNewer();
}

async function refresh(focusList = true): Promise<void> {
  // Retry a failed insert subscription rather than staying deaf for the session.
  if (!insertSubscribed) void subscribeToInserts();
  if (dayLogMode.value)
    await (jumpTarget
      ? seekToTarget(jumpTarget, focusList)
      : loadDayLogStart());
  else await reloadResults();
}

function onSearchInput() {
  if (searchTimeout) clearTimeout(searchTimeout);
  searchTimeout = window.setTimeout(() => {
    reloadResults();
  }, 300);
}

async function toggleSort() {
  sortOrder.value = sortOrder.value === "desc" ? "asc" : "desc";
  // Re-centre on the entry we jumped to; a plain day log restarts at its top
  if (dayLogMode.value && jumpTarget) await seekToTarget(jumpTarget);
  else refresh();
}

function removeTextWord(word: string) {
  // Remove the token exactly as it appears in the query. `\b` boundaries
  // fail on tokens starting/ending with non-word chars (quotes, `*`), so
  // match the escaped token between whitespace boundaries instead.
  const escaped = RegExp.escape(word);
  rawQuery.value = rawQuery.value
    .replace(new RegExp(`(?:^|(?<=\\s))${escaped}(?:(?=\\s)|$)`, "i"), "")
    .trim()
    .replace(/\s+/g, " ")
    .replace(/""/g, "");
  reloadResults();
}

function removeOperator(op: "from" | "in") {
  // Remove the operator from the raw query string
  const pattern =
    op === "from" ? /\bfrom:(?:"[^"]*"|[\S]+)/gi : /\bin:(?:"[^"]*"|[\S]+)/gi;
  rawQuery.value = rawQuery.value
    .replace(pattern, "")
    .trim()
    .replace(/\s+/g, " ");
  reloadResults();
}

/** PageUp/PageDown reach the log even while the query box has focus; the list
 *  handles them itself (and stops propagation) when it holds focus. */
function onKeydown(e: KeyboardEvent) {
  if (loading.value || insertPending.value) return;
  if (e.key !== "PageDown" && e.key !== "PageUp") return;
  const el = e.target as HTMLElement | null;
  // Day picker / date input keep their own key behaviour
  if (
    el &&
    (el.tagName === "SELECT" || (el as HTMLInputElement).type === "date")
  )
    return;
  e.preventDefault();
  listRef.value?.pageScroll(e.key === "PageDown" ? 1 : -1);
}

// Day filter changes reload: the day's log while browsing one, otherwise the
// (query-filtered) result list
watch(
  () => dateNav.activeDay.value,
  (day, prev) => {
    if (day === prev || selfSelectingDay) return;
    hasNewer.value = false;
    if (day && dayLogMode.value) void loadDayLogStart();
    else reloadResults();
  },
);

let insertSubscribed = false;
let insertSubscribing = false;
/** Subscription can fail (e.g. transient IPC setup). Retry on every refresh,
 *  so the view does not stay deaf and stale for the rest of the session. */
async function subscribeToInserts(): Promise<void> {
  // Set the in-flight guard synchronously: two overlapping refresh() calls
  // must not both register and leak the first listener.
  if (insertSubscribed || insertSubscribing || !insertMounted) return;
  insertSubscribing = true;
  try {
    const stop = await listen<number>("chat-messages-inserted", () => {
      // Any insert (matching or not — the payload is only a count) invalidates
      // the snapshot and in-flight work; rebuild under the new epoch. Refresh
      // the day list too, like the plain tabs' useChatLiveRefresh does.
      void dateNav.loadDays();
      // Sample focus while rows are still mounted; a later insert during the
      // rebuild must not overwrite this with false just because rows are gone.
      if (listRef.value?.isFocused()) pendingFocusRestore = true;
      insertEpoch += 1;
      insertPending.value = true;
      scheduleRebuild();
    });
    if (insertMounted) {
      unlistenInsert = stop;
      insertSubscribed = true;
    } else stop();
  } catch (e) {
    // Initial load still starts; refresh() retries on the next rebuild.
    console.error("Failed to subscribe to chat inserts:", e);
  } finally {
    insertSubscribing = false;
  }
}

onMounted(async () => {
  // Subscribe before the first load; a failure is retried by refresh().
  await subscribeToInserts();
  if (!insertMounted) return;
  loadResults(true);
  dateNav.loadDays();
  nextTick(() => searchInput.value?.focus());
});

onUnmounted(() => {
  insertMounted = false;
  unlistenInsert?.();
});
</script>
