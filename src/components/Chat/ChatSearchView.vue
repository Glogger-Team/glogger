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
      :load-failed="loadFailed"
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
import type {
  ChatMessage,
  ChatFilter,
  ChatPage,
  ChatSeekWindow,
} from "../../types/database";
import type { ChatMessagesInsertedPayload } from "../../types/chatEvents";
import ChatMessageList from "./ChatMessageList.vue";
import {
  parseSearchQuery,
  type ParsedSearchQuery,
} from "../../utils/parseSearchQuery";
import { useChatDateNav } from "../../composables/useChatDateNav";
import {
  createChatInsertSubscription,
  foldSearchText,
  isJsonChannel,
} from "../../composables/useChatLiveRefresh";

const rawQuery = ref("");
const messages = ref<ChatMessage[]>([]);
const loading = ref(false);
const hasMore = ref(true);
const loadFailed = ref(false);
const hasNewer = ref(false);
/** Index (within the current window's query) of the FIRST loaded row */
const offset = ref(0);
const sortOrder = ref<"asc" | "desc">("desc");
const searchInput = ref<HTMLInputElement>();
const listRef = ref<InstanceType<typeof ChatMessageList>>();
/** Total from the most recent get_chat_page response — one snapshot for rows
 *  and count, so no separate count flight (or count inference) is needed. */
const pageTotal = ref<number | null>(null);
const LIMIT = 100;

// Date navigation
const dateNav = useChatDateNav();

// Day-log mode: clicking a result opens the entry inside its day's real log
// (channel colours, rows on both sides, pagination that does not dead-end)
// instead of a fixed context window. The query box stays live above it.
const dayLogMode = ref(false);
const jumpTargetId = ref<number | null>(null);
let jumpTarget: ChatMessage | null = null;
const seekToken = ref(0);
/** Day selection to restore when leaving day-log mode */
let preJumpDay: string | null = null;
/** True while this view sets the day itself (jump / back to results), so the
 *  day watcher does not start a competing load */
let selfSelectingDay = false;

let searchTimeout: number | null = null;
/** Guards row writes within one query: a superseded page load must not commit
 *  its rows or flags. The total now arrives with its own rows, so no separate
 *  query-generation count lease is needed. */
let searchGeneration = 0;
/** An insert arrived after the current window was fetched: the page is stale
 *  and more rows may exist, so hide the readout until a fresh page arrives. */
const insertPending = ref(false);
/** Bumped on every insert; an in-flight page fetch that started before it must
 *  not commit stale rows or clear the pending flag. */
let insertEpoch = 0;
let insertMounted = true;
let rebuildQueued = false;
let rebuildSeq = 0;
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
    // An automatic rebuild must not pull focus away from the live search box,
    // nor re-arm a jump highlight the reader already consumed.
    await refresh(false, true);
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
    if (messages.value.length === 0) loadFailed.value = true;
  }
}
/** While an insert is pending the page no longer describes the window, so its
 *  progress readout is hidden until a fresh page response arrives. */
const windowTotal = computed(() => {
  if (
    insertPending.value ||
    pageTotal.value === null ||
    pageTotal.value < messages.value.length
  )
    return undefined;
  return pageTotal.value;
});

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

/** Conservative check that one inserted message can satisfy a search term:
 *  false only when the term definitely cannot match the message/sender. */
function messageMayMatchTerm(
  meta: ChatMessagesInsertedPayload["messages"][number],
  term: string,
): boolean {
  const haystack = foldSearchText(`${meta.message}\u0000${meta.sender ?? ""}`);
  // Literal (LIKE-fallback) and FTS terms can both tokenize differently from
  // the raw query (quotes split words, punctuation is dropped); requiring each
  // alphanumeric run to appear is conservative — it never rejects a possible
  // backend match. Punctuation-only terms stay conservatively matched.
  const pieces = term.match(/[\p{L}\p{N}]+/gu);
  if (!pieces || pieces.length === 0) return true;
  return pieces.every((piece) => haystack.includes(foldSearchText(piece)));
}

/** Number of inserted rows that can match the currently visible filter. */
function countMatchingInserts(
  payload: ChatMessagesInsertedPayload,
  filter: ChatFilter,
  termKinds: ParsedSearchQuery["termKinds"],
): number {
  if (payload.messages.length === 0) return payload.count;
  let matched = 0;
  for (const meta of payload.messages) {
    if (filter.startTime && meta.timestamp < filter.startTime) continue;
    if (filter.endTime && meta.timestamp > filter.endTime) continue;
    if (filter.channel) {
      if (
        !meta.channel ||
        meta.channel.toLowerCase() !== filter.channel.toLowerCase()
      )
        continue;
    }
    if (filter.sender) {
      if (
        !meta.sender ||
        meta.sender.toLowerCase() !== filter.sender.toLowerCase()
      )
        continue;
    }
    if (filter.jsonScope === "only" && !isJsonChannel(meta.channel)) continue;
    if (filter.jsonScope === "exclude" && isJsonChannel(meta.channel)) continue;
    if (
      filter.searchText &&
      termKinds.length > 0 &&
      !termKinds.every((term) => messageMayMatchTerm(meta, term.term))
    )
      continue;
    matched += 1;
  }
  return matched;
}

/** Handle one live insert batch, filtering out batches that cannot affect the
 *  visible results/day log before invalidating the snapshot or arming the
 *  pending latch. */
function handleInsertPayload(payload: ChatMessagesInsertedPayload): void {
  // The day list is global (all channels and days): keep its counts fresh
  // even when this batch cannot touch the visible window.
  void dateNav.loadDays();
  const filter: ChatFilter = dayLogMode.value
    ? { ...dateNav.filterParams() }
    : resultFilter();
  const termKinds = dayLogMode.value ? [] : parsed.value.termKinds;
  if (countMatchingInserts(payload, filter, termKinds) === 0) return;
  // Sample focus while rows are still mounted; a later insert during the
  // rebuild must not overwrite this with false just because rows are gone.
  if (listRef.value?.isFocused()) pendingFocusRestore = true;
  insertEpoch += 1;
  insertPending.value = true;
  scheduleRebuild();
}
/** Rows and their total from one backend snapshot. No separate count flight:
 *  exhaustion (`hasMore`) comes from the same read as the rows. */
function fetchPage(
  filter: ChatFilter,
  start: number,
  limit = LIMIT,
): Promise<ChatPage> {
  return invoke<ChatPage>("get_chat_page", {
    ...filter,
    limit,
    offset: start,
    sortOrder: sortOrder.value,
  });
}

/** The count arrives with its rows: use that snapshot's total directly. A
 *  max-blend would resurrect a pre-purge total and suppress the boundary check.
 *  The header already hides a total below the rendered row count. */
function commitTotal(total: number): void {
  pageTotal.value = total;
  loadFailed.value = false;
}

// ─── Results mode ────────────────────────────────────────────────

async function loadResults(reset: boolean) {
  // The common reload path also retries a failed insert subscription.
  if (!insertSubscription.isSubscribed()) await subscribeToInserts();
  loading.value = true;
  const epoch = insertEpoch;
  if (reset) {
    offset.value = 0;
    pageTotal.value = null;
    // A fresh query must not inherit the old window's rows or exhausted state:
    // the More path appends, so stale rows would mix two queries if it fails.
    // Clear-then-load: cache the visible anchor before the rows unmount so the
    // list can restore it when this window arrives.
    listRef.value?.captureAnchor();
    messages.value = [];
    hasMore.value = true;
    hasNewer.value = false;
  }
  const generation = ++searchGeneration;
  const start = reset ? 0 : offset.value + messages.value.length;
  const filter = resultFilter();
  try {
    const page = await fetchPage(filter, start);
    // An insert during the fetch invalidates the snapshot; finally rebuilds.
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    messages.value = reset ? page.rows : [...messages.value, ...page.rows];
    commitTotal(page.total);
    hasMore.value = page.hasMore;
    insertPending.value = false;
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
  pageTotal.value = null;
  jumpTargetId.value = null;
  jumpTarget = null;
  hasNewer.value = false;
}

/** Fresh result list for the current query + day filter */
function reloadResults(automatic = false): Promise<void> {
  exitDayLog();
  // Manual query/sort changes clear first and restart at the top. An automatic
  // insert rebuild must preserve the anchor captured at the clear site.
  if (!automatic) listRef.value?.markDayReset();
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
  listRef.value?.markDayReset();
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
  pageTotal.value = null;
  // Clear-then-load: capture the visible anchor before the rows unmount.
  listRef.value?.captureAnchor();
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
async function seekToTarget(
  msg: ChatMessage,
  focusList = true,
  freshSeek = true,
) {
  if (!insertSubscription.isSubscribed()) await subscribeToInserts();
  // Only a genuine user seek (click / toggle / toolbar refresh) re-owns the
  // highlight: an automatic insert rebuild must not re-arm a consumed token.
  if (freshSeek) {
    seekToken.value += 1;
    // A previous found=false/failed seek dropped the token but kept the
    // target. Re-arm it so this manual seek can actually re-centre the row.
    jumpTargetId.value = msg.id;
  }
  const day = dateNav.dayOf(msg.timestamp);
  const bounds = dateNav.boundsForDay(day);
  loading.value = true;
  // A fresh centred window is also reached directly by refresh/toggleSort.
  // Clear the old window before fetching — the More path appends, so keeping
  // its rows/offset would mix two windows if the seek fails.
  // Clear-then-load: capture the visible anchor before the rows unmount.
  listRef.value?.captureAnchor();
  messages.value = [];
  offset.value = 0;
  pageTotal.value = null;
  hasNewer.value = false;
  hasMore.value = true;
  // Pending stays set until this window's own page lands (below).
  const epoch = insertEpoch;
  const generation = ++searchGeneration;
  try {
    // ONE snapshot computes the day total, the position of the target's
    // timestamp run and the centred rows. A same-second group larger than the
    // page can push the target out; `found` bounds that failure.
    const window = await invoke<ChatSeekWindow>("get_chat_seek_window", {
      ...bounds,
      timestamp: msg.timestamp,
      targetId: msg.id,
      limit: LIMIT,
      sortOrder: sortOrder.value,
    });
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    commitTotal(window.total);
    insertPending.value = false;
    messages.value = window.rows;
    offset.value = window.offset;
    hasMore.value = window.hasMore;
    hasNewer.value = window.offset > 0;
    if (!window.found) {
      // Drop only the highlight token: the centred target must survive so a
      // later rebuild/refresh/toggle can still re-centre on it.
      jumpTargetId.value = null;
    }
  } catch (e) {
    console.error("Failed to open the message in its day log:", e);
    // Keep the target and re-arm its token so the empty-state Retry can
    // re-seek and centre it instead of appending to an empty day-log window.
    if (generation === searchGeneration && epoch === insertEpoch) {
      jumpTargetId.value = msg.id;
      seekToken.value += 1;
    }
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
  if (!insertSubscription.isSubscribed()) await subscribeToInserts();
  jumpTarget = null;
  jumpTargetId.value = null;
  const bounds = dateNav.filterParams();
  loading.value = true;
  // Day change / refresh restarts at row 0: clear the old window before fetching
  // so a failed load leaves an empty, honest window — never mixed day rows.
  // Clear-then-load: capture the visible anchor before the rows unmount.
  listRef.value?.captureAnchor();
  messages.value = [];
  offset.value = 0;
  pageTotal.value = null;
  hasNewer.value = false;
  hasMore.value = true;
  // Pending stays set until this day's page lands (below).
  const epoch = insertEpoch;
  const generation = ++searchGeneration;
  try {
    const page = await fetchPage(bounds, 0);
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    commitTotal(page.total);
    insertPending.value = false;
    messages.value = page.rows;
    offset.value = 0;
    hasMore.value = page.hasMore;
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
  if (!insertSubscription.isSubscribed()) await subscribeToInserts();
  const bounds = dateNav.filterParams();
  const start = offset.value + messages.value.length;
  loading.value = true;
  const epoch = insertEpoch;
  const generation = ++searchGeneration;
  try {
    const page = await fetchPage(bounds, start);
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    messages.value = [...messages.value, ...page.rows];
    commitTotal(page.total);
    hasMore.value = page.hasMore;
    insertPending.value = false;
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
  if (!insertSubscription.isSubscribed()) await subscribeToInserts();
  const bounds = dateNav.filterParams();
  const start = Math.max(0, offset.value - LIMIT);
  // Fetch exactly the rows missing above the window. With rows and total from
  // one snapshot there is no stale index to compensate for: the block starts
  // at `start` and the committed window starts there too.
  const missing = offset.value - start;
  if (missing <= 0) return;
  loading.value = true;
  const epoch = insertEpoch;
  const generation = ++searchGeneration;
  try {
    const page = await fetchPage(bounds, start, missing);
    if (generation !== searchGeneration || epoch !== insertEpoch) return;
    messages.value = [...page.rows, ...messages.value];
    offset.value = start;
    commitTotal(page.total);
    insertPending.value = false;
    hasNewer.value = start > 0;
    // page.hasMore describes the fetched block's offset, not the whole window.
    // After prepending, the window ends at offset + messages.length; using the
    // block probe here revives a phantom More at an exact-end boundary.
    hasMore.value = offset.value + messages.value.length < page.total;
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
  // An empty day-log window after a failed seek has no tail to append: the
  // Retry affordance must re-centre the retained target, not page forward.
  if (dayLogMode.value && jumpTarget && messages.value.length === 0) {
    void seekToTarget(jumpTarget);
    return;
  }
  if (dayLogMode.value) void loadDayLogMore();
  else void loadResults(false);
}

function loadNewer() {
  if (loading.value || insertPending.value || !dayLogMode.value) return;
  void loadDayLogNewer();
}

async function refresh(focusList = true, automatic = false): Promise<void> {
  // Retry a failed insert subscription rather than staying deaf for the session.
  if (!insertSubscription.isSubscribed()) await subscribeToInserts();
  if (dayLogMode.value) {
    if (jumpTarget) await seekToTarget(jumpTarget, focusList, !automatic);
    else {
      // Mirror reloadResults: a manual day-log refresh restarts at the top,
      // while an automatic insert rebuild preserves the captured anchor.
      if (!automatic) listRef.value?.markDayReset();
      await loadDayLogStart();
    }
  } else await reloadResults(automatic);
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
    // Mark before the clear-then-load: the arriving window must reset to the
    // top, not restore the old day's captured anchor.
    listRef.value?.markDayReset();
    hasNewer.value = false;
    if (day && dayLogMode.value) void loadDayLogStart();
    else reloadResults();
  },
);

const insertSubscription = createChatInsertSubscription({
  onInsert: handleInsertPayload,
  onLateAttach: () => {
    // A page may have loaded while the listener was down: an insert in that
    // gap was missed, so invalidate the window and reload page 0.
    insertEpoch += 1;
    insertPending.value = false;
    // Abort the loader that was in flight while the listener was down; its
    // generation guard will discard the result on resume. Queue the rebuild
    // instead of re-entering it inside the subscribe promise.
    searchGeneration += 1;
    scheduleRebuild();
  },
});
function subscribeToInserts(): Promise<void> {
  return insertSubscription.subscribe();
}

onMounted(async () => {
  // Subscribe eagerly; transient registration failures retry with backoff.
  await subscribeToInserts();
  if (!insertMounted) return;
  loadResults(true);
  dateNav.loadDays();
  nextTick(() => searchInput.value?.focus());
});

onUnmounted(() => {
  insertMounted = false;
  insertSubscription.stop();
});
</script>
