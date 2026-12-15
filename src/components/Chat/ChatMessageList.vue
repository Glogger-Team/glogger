<template>
  <div class="flex flex-col flex-1 min-h-0 bg-surface-base">
    <!-- Date navigation toolbar (always visible while date nav is active) -->
    <div
      v-if="dateNav"
      class="flex items-center gap-2 px-4 py-2 border-b border-border-default bg-surface-base flex-wrap"
    >
      <label class="text-xs text-text-muted" for="chat-day-select">Day</label>
      <select
        id="chat-day-select"
        :value="dateNav.activeDay.value ?? ''"
        @change="onDaySelect(($event.target as HTMLSelectElement).value)"
        class="px-2 py-1 bg-surface-elevated border border-border-light rounded text-text-primary text-xs cursor-pointer focus:outline-none focus:border-accent-gold max-w-45"
      >
        <option value="">All history</option>
        <option v-for="d in dateNav.days.value" :key="d.day" :value="d.day">
          {{ d.day }} ({{ d.count }})
        </option>
      </select>
      <input
        type="date"
        :value="dateNav.activeDay.value ?? ''"
        :min="minDay"
        :max="maxDay"
        @change="onDayInput(($event.target as HTMLInputElement).value)"
        class="px-2 py-1 bg-surface-elevated border border-border-light rounded text-text-primary text-xs cursor-pointer focus:outline-none focus:border-accent-gold"
        title="Jump to a specific day"
      />
      <template v-if="dateNav.isPastView.value">
        <button
          @click="dateNav.stepDay(-1)"
          :disabled="!dateNav.canStepDay(-1)"
          class="px-2 py-1 bg-surface-elevated border border-border-light rounded text-text-primary text-xs cursor-pointer hover:bg-border-default disabled:opacity-40 disabled:cursor-not-allowed"
          title="Newer day"
        >
          &#9664;
        </button>
        <span class="text-xs font-semibold text-accent-gold">{{
          dateNav.activeDay.value
        }}</span>
        <button
          @click="dateNav.stepDay(1)"
          :disabled="!dateNav.canStepDay(1)"
          class="px-2 py-1 bg-surface-elevated border border-border-light rounded text-text-primary text-xs cursor-pointer hover:bg-border-default disabled:opacity-40 disabled:cursor-not-allowed"
          title="Older day"
        >
          &#9654;
        </button>
        <button
          @click="dateNav.jumpToDay(null)"
          class="px-3 py-1 bg-accent-gold/90 text-surface-base text-xs font-semibold rounded-full cursor-pointer hover:bg-accent-gold transition-all"
          title="Clear the day filter and return to live browsing"
        >
          &#8593; Back to Live
        </button>
      </template>
      <!-- Sort order: kept here (not in the scrolling list) so it stays
           reachable once a day is several pages long -->
      <button
        v-if="sortOrder"
        @click="emit('toggle-sort')"
        class="ml-auto px-3 py-1 bg-surface-elevated border border-border-default text-text-secondary text-xs rounded cursor-pointer hover:bg-surface-hover hover:text-text-primary transition-all"
        :title="
          sortOrder === 'desc'
            ? 'Showing newest first — click for oldest first'
            : 'Showing oldest first — click for newest first'
        "
      >
        {{
          sortOrder === "desc" ? "&#9660; Newest first" : "&#9650; Oldest first"
        }}
      </button>
    </div>
    <!-- Initial loading (no messages yet) -->
    <div
      v-if="loading && messages.length === 0"
      class="flex flex-col items-center justify-center flex-1 text-text-muted"
    >
      <div
        class="w-10 h-10 border-3 border-border-default border-t-accent-gold rounded-full animate-spin mb-4"
      ></div>
      <p>Loading messages...</p>
    </div>
    <div
      v-else-if="!loading && messages.length === 0"
      class="flex flex-col items-center justify-center flex-1 text-text-muted"
    >
      <p class="my-1">No messages found</p>
      <p class="text-sm text-text-dim">
        Try importing chat logs from the Management tab
      </p>
      <button
        v-if="hasMore && !appendPending"
        @click="requestLoadMore"
        class="mt-3 px-3 py-1.5 rounded-full border border-border-light text-xs text-text-secondary cursor-pointer hover:bg-surface-hover"
      >
        Retry loading messages
      </button>
    </div>
    <div
      v-else
      class="relative flex-1 overflow-y-auto p-4 focus:outline-none [overflow-anchor:none]"
      ref="messagesContainer"
      tabindex="0"
      @scroll="onScroll"
      @keydown="onKeydown"
    >
      <!-- Jump to present / newer-above status. The "newer" affordance is
             pinned to the top edge (not left in the flow at the top of the
             loaded window) so it is visible exactly while rows exist above.
             "Jump to Present" is hidden in that case: the window's top is not
             the present, so scrolling there means "load the rows above", which
             is what the pill does (and what reaching the top edge triggers). -->
      <div
        class="sticky top-0 z-10 flex justify-between items-center gap-2 pb-2 pointer-events-none"
      >
        <button
          v-if="hasNewer"
          @click="requestLoadNewer"
          class="pointer-events-auto inline-flex items-center gap-2 px-3 py-1 rounded-full bg-surface-elevated/95 border border-border-light text-xs text-text-secondary cursor-pointer hover:bg-surface-hover hover:text-text-primary transition-all shadow-lg"
          :title="`Rows above the loaded window — click, keep scrolling up, or hold PageUp`"
        >
          <span
            v-if="loading && lastRequest === 'newer'"
            class="w-3.5 h-3.5 border-2 border-border-default border-t-accent-gold rounded-full animate-spin"
          ></span>
          <span v-else>&#9650;</span>
          {{ newerLabel
          }}<template v-if="newerAbove > 0">
            · {{ newerAbove.toLocaleString() }} above</template
          >
        </button>
        <span v-else />
        <button
          v-if="showJumpToPresent && !hasNewer"
          @click="jumpToPresent"
          class="pointer-events-auto px-4 py-1 bg-accent-gold/90 text-surface-base text-xs font-semibold rounded-full shadow-lg cursor-pointer hover:bg-accent-gold transition-all"
        >
          &#8593; Jump to Present
        </button>
      </div>
      <!-- Tell conversation layout -->
      <template v-if="isTellView">
        <template v-for="(group, gi) in dayGroups" :key="'g-' + gi">
          <div v-if="group.day" class="text-center my-3">
            <span
              class="px-3 py-1 bg-surface-elevated border border-border-light rounded-full text-xs font-semibold text-text-secondary"
            >
              {{ group.day }}
            </span>
          </div>
          <div
            v-for="msg in group.messages"
            :key="msg.id"
            :data-message-id="msg.id"
            class="flex mb-1"
            :class="msg.from_player ? 'justify-end' : 'justify-start'"
          >
            <div
              class="max-w-[75%] rounded-lg px-3 py-2 leading-relaxed"
              :class="
                msg.from_player
                  ? 'bg-accent-blue/15 rounded-br-sm'
                  : 'bg-surface-elevated rounded-bl-sm'
              "
            >
              <div class="flex items-baseline gap-2 mb-0.5">
                <span
                  class="text-xs font-semibold"
                  :class="
                    msg.from_player ? 'text-accent-blue' : 'text-accent-gold'
                  "
                >
                  {{ msg.from_player ? "You" : msg.sender || "Unknown" }}
                </span>
                <span class="text-text-dim text-xs">{{
                  formatTime(msg.timestamp)
                }}</span>
              </div>
              <span class="text-text-primary text-sm break-words">
                <MessageWithItemLinks
                  v-if="msg.item_links && msg.item_links.length > 0"
                  :message="msg.message"
                  :item-links="msg.item_links"
                  :highlight-terms="highlightTerms ?? []"
                />
                <ChatHighlighted
                  v-else-if="(highlightTerms ?? []).length > 0"
                  :message="msg.message"
                  :terms="highlightTerms ?? []"
                />
                <template v-else>{{ msg.message }}</template>
              </span>
            </div>
          </div>
        </template>
      </template>
      <!-- Standard channel layout -->
      <template v-else>
        <template v-for="(group, gi) in dayGroups" :key="'g-' + gi">
          <div v-if="group.day" class="text-center my-3">
            <span
              class="px-3 py-1 bg-surface-elevated border border-border-light rounded-full text-xs font-semibold text-text-secondary"
            >
              {{ group.day }}
            </span>
          </div>
          <div
            v-for="msg in group.messages"
            :key="msg.id"
            :data-message-id="msg.id"
            :ref="
              (el) => {
                if (highlightId === msg.id) highlightEl = el as HTMLElement;
              }
            "
            class="flex gap-2 p-2 mb-1 rounded leading-relaxed transition-colors hover:bg-surface-card"
            :class="{
              'opacity-70': msg.is_system,
              'bg-accent-blue/5 hover:bg-accent-blue/10':
                msg.from_player === true && highlightId !== msg.id,
              'cursor-pointer': clickable,
              'bg-accent-gold/10 border-l-2 border-accent-gold':
                highlightId === msg.id,
            }"
            @click="clickable ? emit('message-click', msg) : undefined"
          >
            <span class="shrink-0 whitespace-nowrap text-text-muted text-sm">{{
              formatTime(msg.timestamp)
            }}</span>
            <span
              v-if="showChannel && msg.channel"
              class="shrink-0 font-semibold text-sm"
              :class="channelColorClass(msg.channel)"
            >
              [{{ msg.channel }}]
            </span>
            <span v-if="msg.sender" class="shrink-0 text-sender font-medium"
              >{{ formatSender(msg) }}:</span
            >
            <span
              class="flex-1 text-text-primary break-words"
              :class="{ 'text-text-system italic': msg.is_system }"
            >
              <MessageWithItemLinks
                v-if="msg.item_links && msg.item_links.length > 0"
                :message="msg.message"
                :item-links="msg.item_links"
                :highlight-terms="highlightTerms ?? []"
              />
              <ChatHighlighted
                v-else-if="(highlightTerms ?? []).length > 0"
                :message="msg.message"
                :terms="highlightTerms ?? []"
              />
              <template v-else>{{ msg.message }}</template>
            </span>
          </div>
        </template>
      </template>
      <!-- Pinned bottom status: the trailing affordance used to sit a whole
             page below the fold (the loader fires 200px from the bottom), so
             there was no sign that another page was coming or available -->
      <div
        v-if="hasMore || showEnd"
        class="sticky bottom-0 z-10 flex justify-center pt-2 pointer-events-none"
      >
        <span
          v-if="loading && lastRequest !== 'newer'"
          class="pointer-events-auto inline-flex items-center gap-2 px-3 py-1 rounded-full bg-surface-elevated/95 border border-border-light text-xs text-text-muted shadow-lg"
        >
          <span
            class="w-3.5 h-3.5 border-2 border-border-default border-t-accent-gold rounded-full animate-spin"
          ></span>
          Loading messages&#8230;{{ progress }}
        </span>
        <button
          v-else-if="hasMore && !appendPending"
          @click="requestLoadMore"
          class="pointer-events-auto inline-flex items-center gap-2 px-3 py-1 rounded-full bg-surface-elevated/95 border border-border-light text-xs text-text-secondary cursor-pointer hover:bg-surface-hover hover:text-text-primary transition-all shadow-lg"
          title="More rows below — click, keep scrolling, or hold PageDown"
        >
          &#9660; More messages below{{ progress }}
        </button>
        <span
          v-else-if="!appendPending"
          class="bg-surface-base px-2 py-0.5 text-xs text-text-dim"
        >
          {{ endLabel }}{{ bottomProgress }}
        </span>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, nextTick, onUnmounted } from "vue";
import type { ChatMessage } from "../../types/database";
import MessageWithItemLinks from "./MessageWithItemLinks.vue";
import ChatHighlighted, { type HighlightTerm } from "./ChatHighlighted.vue";
import {
  formatSmart,
  getDisplayOffsetSeconds,
} from "../../composables/useTimestamp";
import { displayDayOf } from "../../utils/displayDay";
import type { ChatDateNav } from "../../composables/useChatDateNav";

const props = defineProps<{
  messages: ChatMessage[];
  loading: boolean;
  showChannel?: boolean;
  hasMore?: boolean;
  /** An insert is pending and appends are gated: hide the inert More button */
  appendPending?: boolean;
  /** Rows newer than the loaded window exist (set when a day jump lands mid-day) */
  hasNewer?: boolean;
  autoScroll?: boolean;
  sortOrder?: "asc" | "desc";
  clickable?: boolean;
  highlightId?: number;
  /** Search terms highlighted in message bodies (FTS results) */
  highlightTerms?: HighlightTerm[];
  /** Date navigation state; omit to hide the date toolbar entirely */
  dateNav?: ChatDateNav;
  /** Index, within the current query, of the FIRST loaded row (0 when the
   *  window starts at the beginning). Used for the pinned "N of M" progress. */
  windowStart?: number;
  /** Total rows the current query can load, when the caller knows it */
  windowTotal?: number;
  /** Incremented by the caller on every new seek/jump so a re-seek to the same
   *  message id can re-centre even though the highlight prop is unchanged. */
  seekToken?: number;
}>();

const isTellView = computed(() => {
  return (
    props.messages.length > 0 &&
    props.messages[0].channel === "Tell" &&
    !props.showChannel
  );
});

/** Messages grouped by display-timezone day; `day` is null for the first
 *  group when the list spans only one day (no header needed for live
 *  browsing). */
const dayGroups = computed(() => {
  const offset = getDisplayOffsetSeconds();
  const groups: Array<{ day: string | null; messages: ChatMessage[] }> = [];
  let current: { day: string | null; messages: ChatMessage[] } | null = null;
  let currentDay: string | null = null;
  let anyDayChange = false;
  for (const msg of props.messages) {
    const day = displayDayOf(msg.timestamp, offset);
    if (!current || day !== currentDay) {
      if (current && day !== currentDay) anyDayChange = true;
      current = { day, messages: [] };
      groups.push(current);
      currentDay = day;
    }
    current.messages.push(msg);
  }
  // Only show headers when the loaded window actually spans multiple days
  if (!anyDayChange && groups.length === 1) {
    groups[0].day = null;
  }
  return groups;
});

// Date picker bounds: only days that actually have messages
const minDay = computed(() =>
  props.dateNav && props.dateNav.days.value.length > 0
    ? props.dateNav.days.value[props.dateNav.days.value.length - 1].day
    : undefined,
);
const maxDay = computed(() =>
  props.dateNav && props.dateNav.days.value.length > 0
    ? props.dateNav.days.value[0].day
    : undefined,
);

const emit = defineEmits<{
  "load-more": [];
  "load-newer": [];
  "toggle-sort": [];
  "message-click": [msg: ChatMessage];
}>();

const messagesContainer = ref<HTMLElement>();
const highlightEl = ref<HTMLElement | null>(null);
const showJumpToPresent = ref(false);

let loadMoreEmitted = false;
let loadNewerEmitted = false;
/** Set when a day change takes over the position, so the messages watcher lets
 *  that reset stand instead of re-anchoring */
let dayResetPending = false;
/** A jump's highlight is consumed once: later appends with the same highlight
 *  prop must not yank the viewport back to the target row. */
let consumedHighlightId: number | null = null;
// A new seek (or a cleared/changed highlight) owns the position again; appends
// under an unchanged seek token must not re-centre.
watch([() => props.seekToken, () => props.highlightId], () => {
  consumedHighlightId = null;
});
/** Which edge the in-flight request came from, so the right pinned pill shows
 *  a spinner (a "newer" load must not read as "loading more" at the bottom) */
const lastRequest = ref<"more" | "newer" | null>(null);

/** Top of the list holds newer rows when sorting newest-first, older when
 *  sorting oldest-first. */
const upDirection = computed(() =>
  props.sortOrder === "asc" ? "older" : "newer",
);
/** Top-pill label: the action it performs, or the in-flight state */
const newerLabel = computed(
  () =>
    `${props.loading && lastRequest.value === "newer" ? "Loading" : "Load"} ${upDirection.value} messages`,
);
/** Index just past the last loaded row, within the current query */
const loadedEnd = computed(
  () => (props.windowStart ?? 0) + props.messages.length,
);
/** " · 300 of 4,656" when the caller knows the query's total. Suppress it on
 *  every surface once the loaded count reaches the total: X===Y adds nothing
 *  on an exact-end page, and X>Y is a stale snapshot after a non-event import. */
const progress = computed(() =>
  props.windowTotal === undefined || loadedEnd.value >= props.windowTotal
    ? ""
    : ` · ${loadedEnd.value.toLocaleString()} of ${props.windowTotal.toLocaleString()}`,
);
/** Rows known to exist above the loaded window */
const newerAbove = computed(() => props.windowStart ?? 0);
/** Bottom boundary reached: no older rows are being fetched and the list is
 *  non-empty. The marker is a neutral note — see `endLabel` on why no count
 *  claim is made from a fetch-time snapshot. */
const showEnd = computed(
  () =>
    !props.appendPending &&
    !props.loading &&
    !props.hasMore &&
    props.messages.length > 0,
);
/** Plain boundary note. A total is a fetch-time snapshot: bulk import/purge
 *  and other non-live mutations need not emit an insert event, so no caller
 *  can vouch that "All N loaded" is still true. Never claim completeness. */
const endLabel = "End of the loaded window";
/** The end marker uses the same suppressed readout as button and spinner. */
const bottomProgress = computed(() => progress.value);

function requestLoadMore() {
  if (props.loading || !props.hasMore || props.appendPending) return;
  loadMoreEmitted = true;
  lastRequest.value = "more";
  emit("load-more");
}

function requestLoadNewer() {
  if (props.loading || !props.hasNewer || props.appendPending) return;
  loadNewerEmitted = true;
  lastRequest.value = "newer";
  emit("load-newer");
}

function onScroll() {
  if (!messagesContainer.value) return;

  const el = messagesContainer.value;

  // Cache a real anchor while the list has layout: a live replacement during a
  // v-show-hidden visit can only be re-anchored from a previously visible read.
  captureVisibleAnchor();

  // Show "Jump to Present" when scrolled more than 300px from the top
  showJumpToPresent.value = el.scrollTop > 300;

  if (props.loading) return;
  const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;

  // Trigger load when within 200px of either edge
  if (props.hasMore && !loadMoreEmitted && distanceFromBottom < 200) {
    requestLoadMore();
  }
  if (props.hasNewer && !loadNewerEmitted && el.scrollTop < 200) {
    requestLoadNewer();
  }
}

// Reset emit guards when loading state changes
watch(
  () => props.loading,
  (isLoading) => {
    if (!isLoading) {
      loadMoreEmitted = false;
      loadNewerEmitted = false;
      lastRequest.value = null;
    }
  },
);

function pageScroll(dir: 1 | -1) {
  const el = messagesContainer.value;
  if (!el) return;
  el.scrollBy({ top: dir * Math.max(120, el.clientHeight * 0.9) });
}

/** Focus the log so PageUp/PageDown drive it (used after a jump) */
function focus() {
  messagesContainer.value?.focus();
}

// PageUp/PageDown/Home/End drive the list while it has focus (holding a page
// key streams pages through the edge auto-loaders). stopPropagation keeps a
// parent (ChatSearchView) from double-handling the same keystroke.
function onKeydown(e: KeyboardEvent) {
  const el = messagesContainer.value;
  if (!el) return;
  if (e.key === "PageDown") pageScroll(1);
  else if (e.key === "PageUp") pageScroll(-1);
  else if (e.key === "Home") el.scrollTo({ top: 0 });
  else if (e.key === "End") el.scrollTo({ top: el.scrollHeight });
  else return;
  e.preventDefault();
  e.stopPropagation();
}

// Instant rather than smooth: a smooth scroll to the top passes through and
// ends inside the 200px top-edge trigger zone, so this explicit jump would
// silently request (and prepend) another page.
function jumpToPresent() {
  if (!messagesContainer.value) return;
  messagesContainer.value.scrollTo({ top: 0 });
}

function onDaySelect(value: string) {
  props.dateNav?.jumpToDay(value || null);
}

function onDayInput(value: string) {
  if (!value) return;
  // Clamp typed dates to the known day range (native min/max covers the picker;
  // typed entry is validated here).
  if (minDay.value && value < minDay.value) value = minDay.value;
  if (maxDay.value && value > maxDay.value) value = maxDay.value;
  props.dateNav?.jumpToDay(value);
}

function channelColorClass(channel: string): string {
  const map: Record<string, string> = {
    global: "text-channel-global",
    trade: "text-channel-trade",
    help: "text-channel-help",
    guild: "text-channel-guild",
    nearby: "text-channel-nearby",
    status: "text-channel-status",
    combat: "text-channel-combat",
    lfg: "text-channel-lfg",
    party: "text-channel-party",
  };
  return map[channel.toLowerCase()] || "text-text-secondary";
}

function formatTime(timestamp: string): string {
  return formatSmart(timestamp);
}

function formatSender(msg: ChatMessage): string {
  if (
    msg.channel === "Tell" &&
    msg.from_player !== null &&
    msg.from_player !== undefined
  ) {
    return msg.from_player ? "YOU" : msg.sender || "Unknown";
  }
  return msg.sender || "Unknown";
}

/** Consume a fresh jump highlight once, but only after its exact row is
 *  rendered and attached — a missed/short seek window must keep the token. */
function tryConsumeHighlight(): boolean {
  if (!props.highlightId || props.highlightId === consumedHighlightId) {
    return false;
  }
  const target = highlightEl.value;
  const container = messagesContainer.value;
  // A v-show-hidden tab has no layout: scrollIntoView there is a no-op. Keep
  // the token unconsumed so it can centre when the tab becomes visible again.
  const hasLayout =
    !!container &&
    container.getClientRects().length > 0 &&
    (typeof container.checkVisibility !== "function" ||
      container.checkVisibility());
  if (
    hasLayout &&
    target?.isConnected &&
    container.contains(target) &&
    target.dataset.messageId === String(props.highlightId)
  ) {
    target.scrollIntoView({ block: "center" });
    consumedHighlightId = props.highlightId;
    return true;
  }
  return false;
}

/** v-show hides with display:none, where offsetTop/scrollTop read zero. The
 *  last visible reading is the only valid anchor a hidden replacement can use. */
function isVisible(el: HTMLElement): boolean {
  return (
    el.getClientRects().length > 0 &&
    (typeof el.checkVisibility !== "function" || el.checkVisibility())
  );
}

type AnchorSnapshot = {
  scrollTop: number;
  anchorId?: string;
  anchorTop: number;
  oldRowTops: Map<string, number>;
  prevIds: Set<string>;
};
let lastVisibleAnchor: AnchorSnapshot = {
  scrollTop: 0,
  anchorTop: 0,
  oldRowTops: new Map(),
  prevIds: new Set(),
};
/** Refresh the cache from the actual DOM, not only on scroll: a tab can be
 *  hidden before any scroll event, leaving the cache empty at replacement. */
function captureVisibleAnchor(): void {
  const el = messagesContainer.value;
  if (!el || !isVisible(el)) return;
  const rows = Array.from(
    el.querySelectorAll<HTMLElement>("[data-message-id]"),
  );
  const anchorRow =
    rows.find((r) => r.offsetTop >= el.scrollTop) ?? rows[rows.length - 1];
  lastVisibleAnchor = {
    scrollTop: el.scrollTop,
    anchorId: anchorRow?.dataset.messageId,
    anchorTop: anchorRow?.offsetTop ?? el.scrollTop,
    oldRowTops: new Map(
      rows.map((r) => [r.dataset.messageId ?? "", r.offsetTop]),
    ),
    prevIds: new Set(rows.map((r) => r.dataset.messageId ?? "")),
  };
}
// A replacement while the tab is v-show-hidden is applied on reveal instead of
// discarded, so a returning reader keeps their place in the loaded history.
let deferredAnchor: AnchorSnapshot | null = null;
let deferredDayReset = false;

function applyDeferredAnchor(s: AnchorSnapshot, el: HTMLElement): void {
  // Re-anchor on the captured row, matching the visible prepend/replace paths.
  // A blanket top-reset here would discard the reader's row when a Newer page
  // arrives while the tab is hidden; only a wholesale change resets below.
  const rows = Array.from(
    el.querySelectorAll<HTMLElement>("[data-message-id]"),
  );
  if (s.anchorId) {
    const anchor = rows.find((r) => r.dataset.messageId === s.anchorId);
    if (anchor) {
      el.scrollTop = s.scrollTop + (anchor.offsetTop - s.anchorTop);
      return;
    }
  }
  const candidates = rows.filter((r) =>
    s.prevIds.has(r.dataset.messageId ?? ""),
  );
  const atOrAbove = candidates.filter(
    (r) => (s.oldRowTops.get(r.dataset.messageId ?? "") ?? 0) <= s.scrollTop,
  );
  const nearestBelow = candidates.reduce<HTMLElement | undefined>(
    (best, row) =>
      !best ||
      (s.oldRowTops.get(row.dataset.messageId ?? "") ?? 0) <
        (s.oldRowTops.get(best.dataset.messageId ?? "") ?? 0)
        ? row
        : best,
    undefined,
  );
  const preserved = atOrAbove[atOrAbove.length - 1] ?? nearestBelow;
  if (!preserved) {
    el.scrollTop = 0;
    return;
  }
  const id = preserved.dataset.messageId ?? "";
  el.scrollTop =
    s.scrollTop +
    (preserved.offsetTop - (s.oldRowTops.get(id) ?? preserved.offsetTop));
}

// Returning to a hidden tab restores layout without a Vue activation hook
// (App.vue uses v-show); re-attempt a still-unconsumed jump highlight, then
// replay a replacement anchor that was deferred while the tab had no layout.
let highlightObserver: ResizeObserver | null = null;
if (typeof ResizeObserver !== "undefined") {
  highlightObserver = new ResizeObserver(() => {
    if (tryConsumeHighlight()) {
      deferredAnchor = null;
      deferredDayReset = false;
      return;
    }
    const el = messagesContainer.value;
    if (!el || !isVisible(el)) return;
    if (deferredDayReset) {
      deferredDayReset = false;
      deferredAnchor = null;
      el.scrollTop = 0;
      return;
    }
    const snapshot = deferredAnchor;
    if (!snapshot) return;
    deferredAnchor = null;
    applyDeferredAnchor(snapshot, el);
  });
}
// The container only exists in the non-empty branch and remounts on page-0
// clears; (re)observe whenever the template ref changes, unobserving the old
// detached element so hidden-tab returns can still re-centre a jump.
watch(
  messagesContainer,
  (el, old) => {
    if (!highlightObserver) return;
    if (old) highlightObserver.unobserve(old);
    if (el) highlightObserver.observe(el);
  },
  { flush: "post" },
);
onUnmounted(() => highlightObserver?.disconnect());

watch(
  () => props.messages,
  async (next, prev) => {
    // Pre-flush: the DOM still holds the previous rows here. Refresh the
    // visible anchor even if no scroll event fired before a hide/rebuild.
    captureVisibleAnchor();
    // A hidden tab has no layout (display:none), so use the last visible
    // reading rather than the zeroed offsets it would report.
    const before = messagesContainer.value;
    // A clear-then-load unmounts the container, so it has no layout either.
    // Use the cached reading for EVERY anchor field, not just prevIds.
    const usingCache = !before || !isVisible(before);
    const heightBefore = usingCache ? 0 : (before?.scrollHeight ?? 0);
    const scrollTopBefore = usingCache
      ? lastVisibleAnchor.scrollTop
      : (before?.scrollTop ?? 0);
    // Remember the row currently at the viewport top so a replacement can
    // re-anchor on that exact message after the new rows render.
    const rowsBefore = Array.from(
      before?.querySelectorAll<HTMLElement>("[data-message-id]") ?? [],
    );
    const anchorRow =
      rowsBefore.find((r) => r.offsetTop >= scrollTopBefore) ??
      rowsBefore[rowsBefore.length - 1];
    const anchorId = usingCache
      ? lastVisibleAnchor.anchorId
      : anchorRow?.dataset.messageId;
    const anchorTopBefore = usingCache
      ? (lastVisibleAnchor.oldRowTops.get(anchorId ?? "") ??
        lastVisibleAnchor.anchorTop)
      : (anchorRow?.offsetTop ?? scrollTopBefore);
    // Capture every row's pre-render offset so a preserved predecessor can
    // give the exact inserted height (including heterogeneous row heights).
    const oldRowTops = usingCache
      ? lastVisibleAnchor.oldRowTops
      : new Map(
          rowsBefore.map((r) => [r.dataset.messageId ?? "", r.offsetTop]),
        );
    await nextTick();
    const el = messagesContainer.value;
    if (!el) return;
    const hidden = !isVisible(el);
    // A visible-path change has already anchored its own position: retire any
    // snapshot left from a hidden change so the ResizeObserver cannot replay it
    // on a later resize and double-shift the viewport.
    if (!hidden) {
      deferredAnchor = null;
      deferredDayReset = false;
    }
    // Consume a day-reset before the visibility guard: a hidden tab must not
    // carry the flag into a later messages change after the user re-scrolls.
    // A day change owns the position; the prepend test below cannot tell a
    // fresh superset window ending on the previous last row from a prepend.
    if (dayResetPending) {
      dayResetPending = false;
      if (hidden) deferredDayReset = true;
      else el.scrollTop = 0;
      return;
    }
    // A v-show-hidden tab has no layout: applying zeroed offsets now would
    // yank a scrolled reader. Defer the replacement anchor to the reveal path.
    if (hidden) {
      deferredAnchor = {
        scrollTop: scrollTopBefore,
        anchorId,
        anchorTop: anchorTopBefore,
        oldRowTops,
        // Search's clear-then-load rebuild leaves the prev prop empty; the
        // onScroll cache holds the ids that were actually visible at hide.
        prevIds: lastVisibleAnchor.prevIds,
      };
      return;
    }
    // Clear-then-load: the cached anchor was captured before the container
    // unmounted. Restore it on the arriving window when that row survives —
    // otherwise fall through to the normal fresh-window behavior.
    if (usingCache && anchorId) {
      const restored = Array.from(
        el.querySelectorAll<HTMLElement>("[data-message-id]"),
      ).find((r) => r.dataset.messageId === anchorId);
      if (restored) {
        el.scrollTop = scrollTopBefore + (restored.offsetTop - anchorTopBefore);
        return;
      }
    }
    // Prepend (rows above the window) keeps the last row and grows the list;
    // a plain append keeps the first row. Anything else is a fresh window.
    // The container carries `overflow-anchor: none` on purpose: Chromium's own
    // scroll anchoring compensates for the inserted rows too, and the two
    // compensations stacked into a double shift that landed the viewport near
    // the bottom (which then fired the bottom loader). This adjustment is the
    // single source of truth for prepend position.
    // Only a caller that tracks a window start can prepend rows above it.
    // Plain tabs have no `windowStart`: a page-0 keep-rows refresh (live-head)
    // replaces the list wholesale, even when a full LIMIT page drops its tail.
    const canPrepend = props.windowStart !== undefined;
    const prepended =
      canPrepend &&
      !!prev &&
      prev.length > 0 &&
      next.length > prev.length &&
      next[0]?.id !== prev[0]?.id &&
      next[next.length - 1]?.id === prev[prev.length - 1]?.id;
    const heightDelta = el.scrollHeight - heightBefore;
    if (prepended) {
      // A highlight arriving via a prepend gets the same one-shot centring;
      // only an untouched anchor shifts with the inserted height. Measure it
      // on a preserved row — total scrollHeight also includes the bottom
      // sticky affordance appearing/disappearing.
      if (tryConsumeHighlight()) return;
      const firstOldId = String(prev?.[0]?.id ?? "");
      const preservedFirst = Array.from(
        el.querySelectorAll<HTMLElement>("[data-message-id]"),
      ).find((r) => r.dataset.messageId === firstOldId);
      const oldTop = oldRowTops.get(firstOldId);
      el.scrollTop =
        preservedFirst && oldTop !== undefined
          ? scrollTopBefore + (preservedFirst.offsetTop - oldTop)
          : scrollTopBefore + heightDelta;
      return;
    }
    // A plain-tab keep-rows replacement changes the first row of a non-empty
    // list (full LIMIT page, short page, or shrink). Only live-head refresh
    // keeps rows and it only runs in desc order, so there is no asc case here.
    const replaced =
      !canPrepend &&
      !!prev &&
      prev.length > 0 &&
      next.length > 0 &&
      next[0]?.id !== prev[0]?.id;
    if (replaced) {
      // Desc puts newest rows at the top, where live-head followers sit.
      if (scrollTopBefore < 200) {
        el.scrollTop = 0;
        return;
      }
      // Shift by the height inserted at the TOP only — a full page also drops
      // tail rows below the reader, which must not move them. Re-anchor on the
      // preserved row that was at the viewport top; if it was dropped, use a
      // preserved predecessor's exact offset delta (see below).
      const newAnchor = anchorId
        ? Array.from(
            el.querySelectorAll<HTMLElement>("[data-message-id]"),
          ).find((r) => r.dataset.messageId === anchorId)
        : undefined;
      let shift: number;
      if (newAnchor) {
        shift = newAnchor.offsetTop - anchorTopBefore;
      } else {
        // The viewport-top row was dropped. Use the nearest preserved row's
        // exact offset delta (real inserted height, any row heights); if the
        // whole window changed, no anchor survives and a top reset is honest.
        const prevIds = new Set((prev ?? []).map((m) => String(m.id)));
        const newRows = Array.from(
          el.querySelectorAll<HTMLElement>("[data-message-id]"),
        );
        const candidates = rowsBefore.filter((oldRow) => {
          const id = oldRow.dataset.messageId;
          return (
            !!id &&
            prevIds.has(id) &&
            newRows.some((n) => n.dataset.messageId === id)
          );
        });
        // The nearest preserved predecessor at/above the viewport top, not
        // the first row of the list: it carries the exact inserted height.
        const atOrAbove = candidates.filter(
          (row) =>
            (oldRowTops.get(row.dataset.messageId ?? "") ?? row.offsetTop) <=
            scrollTopBefore,
        );
        // No row was above the viewport: take the one nearest it from below —
        // the smallest oldTop, not the bottommost row or the list's first row.
        const nearestBelow = candidates.reduce<HTMLElement | undefined>(
          (best, row) =>
            !best ||
            (oldRowTops.get(row.dataset.messageId ?? "") ?? row.offsetTop) <
              (oldRowTops.get(best.dataset.messageId ?? "") ?? best.offsetTop)
              ? row
              : best,
          undefined,
        );
        const preserved = atOrAbove[atOrAbove.length - 1] ?? nearestBelow;
        const pid = preserved?.dataset.messageId;
        const newPreserved = pid
          ? newRows.find((n) => n.dataset.messageId === pid)
          : undefined;
        if (!preserved || !newPreserved) {
          el.scrollTop = 0;
          return;
        }
        shift =
          newPreserved.offsetTop -
          (oldRowTops.get(pid!) ?? preserved.offsetTop);
      }
      el.scrollTop = scrollTopBefore + shift;
      return;
    }
    if (props.autoScroll) {
      el.scrollTop = el.scrollHeight;
      return;
    }
    // Instant, not smooth: a smooth scroll fires intermediate scroll events
    // (scrollTop < 200 on the way up) that would trip the top edge auto-loader.
    tryConsumeHighlight();
  },
);

// Day jumps/clears load a new window, but the scroll container keeps its old
// position. Reset to the top of the new window — correct for BOTH sort orders
// (desc = newest of the day, asc = oldest of the day). A fresh, not-yet-
// consumed jump highlight owns the position instead. `post` flush so the guard
// sees the highlight prop in the same flush the jump set it.
watch(
  () => props.dateNav?.activeDay.value,
  async () => {
    if (!props.dateNav || !messagesContainer.value) return;
    await nextTick();
    // Only a fresh (unconsumed) jump highlight owns the position; after it has
    // been scrolled to, a later day change may reset normally.
    if (props.highlightId && props.highlightId !== consumedHighlightId) return;
    dayResetPending = true;
    messagesContainer.value.scrollTop = 0;
  },
  { flush: "post" },
);

/** Lets a parent that rebuilds the window restore keyboard focus afterwards:
 *  clearing rows unmounts the scroll container and drops activeElement. */
function isFocused(): boolean {
  return messagesContainer.value?.contains(document.activeElement) ?? false;
}

defineExpose({
  pageScroll,
  focus,
  isFocused,
  captureAnchor: captureVisibleAnchor,
});
</script>
