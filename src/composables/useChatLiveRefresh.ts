import { onUnmounted, ref, type Ref } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { ChatMessagesInsertedPayload } from "../types/chatEvents";

/** True for `JSON:<Type>` channels (SQLite `LIKE 'JSON:%'` is ASCII
 *  case-insensitive). */
export function isJsonChannel(channel: string | null): boolean {
  return channel !== null && channel.slice(0, 5).toLowerCase() === "json:";
}

/** Case/diacritic-folded text for conservative filter matching. Folding more
 *  than the SQL comparison keeps false positives possible but never drops a
 *  genuinely matching row. */
export function foldSearchText(value: string): string {
  return (
    value
      .normalize("NFD")
      .replace(/\p{M}/gu, "")
      // Lower → upper → lower closes Unicode casefold-only equivalences that
      // JS lowercase misses (µ/μ, ſ/s, Greek symbol variants, ẞ/ß, ligatures,
      // dotted/dotless I) and keeps folding a superset of SQLite FTS5
      // unicode61's simple case folding.
      .toLowerCase()
      .toUpperCase()
      .toLowerCase()
      // JS lowercases Greek capital sigma context-sensitively at word end
      // (Σ → ς), while SQLite's case folding is not context-sensitive;
      // collapse both sigmas to σ so folded matching stays a superset.
      .replace(/\u03c2/g, "\u03c3")
  );
}

/** View-visible filter fields mirrored from `ChatMessageFilter` (day bounds
 *  are applied separately from `dateNav`). `tellPartner` overrides
 *  channel/sender like the backend's `build_chat_where`. */
export interface ChatInsertFilter {
  channel?: string | null;
  sender?: string | null;
  searchText?: string | null;
  itemName?: string | null;
  hasItemLinks?: boolean;
  tellPartner?: string | null;
  jsonScope?: "only" | "exclude";
  startTime?: string | null;
  endTime?: string | null;
}

/** True when an inserted message can satisfy a free-text query. Conservative:
 *  each token-character run in the query must appear in the message or sender;
 *  punctuation-only queries stay matched because they cannot be tokenized
 *  reliably against FTS/LIKE semantics. */
export function messageMayMatchSearchText(
  meta: ChatMessagesInsertedPayload["messages"][number],
  searchText: string,
): boolean {
  // SQLite FTS5 unicode61 treats these New Tai Lue / Vedic L&N codepoints as
  // separators (verified against the bundled SQLite 3.54.1 table); splitting
  // them keeps query tokens aligned with the backend tokenizer. Any other
  // non-L/N character already splits the regex runs conservatively.
  const pieces = searchText
    .replace(/[\u19b0-\u19c0\u19c8\u19c9\u1cf2\u1cf3]+/gu, " ")
    .match(/[\p{L}\p{N}]+/gu);
  if (!pieces || pieces.length === 0) return true;
  const haystack = foldSearchText(`${meta.message}\u0000${meta.sender ?? ""}`);
  return pieces.every((piece) => haystack.includes(foldSearchText(piece)));
}

/** Count inserted rows that can match a `get_chat_messages` filter. Mirrors
 *  `build_chat_where` field-by-field; text matching is conservative so a
 *  genuinely matching row is never dropped. */
export function countMatchingChatInserts(
  payload: ChatMessagesInsertedPayload,
  filter: ChatInsertFilter,
): number {
  if (payload.messages.length === 0) return payload.count;
  let matched = 0;
  for (const meta of payload.messages) {
    if (filter.startTime && meta.timestamp < filter.startTime) continue;
    if (filter.endTime && meta.timestamp > filter.endTime) continue;
    if (filter.tellPartner) {
      if (meta.channel !== "Tell") continue;
      if (
        !meta.sender ||
        meta.sender.toLowerCase() !== filter.tellPartner.toLowerCase()
      )
        continue;
    } else {
      if (
        filter.channel &&
        (!meta.channel ||
          meta.channel.toLowerCase() !== filter.channel.toLowerCase())
      )
        continue;
      if (
        filter.sender &&
        (!meta.sender ||
          meta.sender.toLowerCase() !== filter.sender.toLowerCase())
      )
        continue;
    }
    if (filter.jsonScope === "only" && !isJsonChannel(meta.channel)) continue;
    if (filter.jsonScope === "exclude" && isJsonChannel(meta.channel)) continue;
    if (filter.hasItemLinks === true && meta.itemNames.length === 0) continue;
    if (filter.hasItemLinks === false && meta.itemNames.length > 0) continue;
    if (filter.itemName) {
      const needle = foldSearchText(filter.itemName);
      if (!meta.itemNames.some((name) => foldSearchText(name).includes(needle)))
        continue;
    }
    if (
      filter.searchText &&
      !messageMayMatchSearchText(meta, filter.searchText)
    )
      continue;
    matched += 1;
  }
  return matched;
}

export interface ChatInsertSubscriptionOptions {
  onInsert: (payload: ChatMessagesInsertedPayload) => void;
  /** Called when registration succeeds after at least one failure: an insert
   *  may have landed while the listener was down, so the consumer must
   *  invalidate its window. */
  onLateAttach?: () => void;
}

export interface ChatInsertSubscription {
  subscribe: () => Promise<void>;
  stop: () => void;
  isSubscribed: () => boolean;
}

const INSERT_RETRY_BASE_MS = 1000;
const INSERT_RETRY_MAX_MS = 30_000;

/**
 * Eager retrying subscription for `chat-messages-inserted`.
 *
 * Shares one in-flight registration and one listener (no duplicates), and
 * re-arms a failed registration with capped exponential backoff so a
 * transient `listen()` failure never leaves the view deaf until the next user
 * load. Loads calling `subscribe()` retry immediately when a retry timer is
 * pending; success cancels pending retries and resets the backoff. `stop()`
 * releases the listener and cancels retries on unmount.
 */
export function createChatInsertSubscription(
  options: ChatInsertSubscriptionOptions,
): ChatInsertSubscription {
  let unlisten: UnlistenFn | null = null;
  let inFlight: Promise<void> | null = null;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  let failures = 0;
  let stopped = false;

  function clearRetryTimer(): void {
    if (retryTimer !== null) {
      clearTimeout(retryTimer);
      retryTimer = null;
    }
  }

  function attempt(): Promise<void> {
    if (stopped || unlisten) return Promise.resolve();
    if (inFlight) return inFlight;
    inFlight = (async () => {
      try {
        const stop = await listen<ChatMessagesInsertedPayload>(
          "chat-messages-inserted",
          (event) => {
            if (!stopped) options.onInsert(event.payload);
          },
        );
        if (stopped) {
          stop();
          return;
        }
        unlisten = stop;
        clearRetryTimer();
        const wasDown = failures > 0;
        failures = 0;
        if (wasDown) options.onLateAttach?.();
      } catch (e) {
        if (stopped) return;
        failures += 1;
        console.error("Failed to subscribe to chat inserts:", e);
        const delay = Math.min(
          INSERT_RETRY_BASE_MS * 2 ** Math.min(failures - 1, 10),
          INSERT_RETRY_MAX_MS,
        );
        clearRetryTimer();
        retryTimer = setTimeout(() => {
          retryTimer = null;
          void attempt();
        }, delay);
      } finally {
        inFlight = null;
      }
    })();
    return inFlight;
  }

  async function subscribe(): Promise<void> {
    if (stopped || unlisten) return;
    // A load entry point retries immediately instead of waiting out backoff.
    clearRetryTimer();
    await attempt();
  }

  function stop(): void {
    stopped = true;
    clearRetryTimer();
    const stopListening = unlisten;
    unlisten = null;
    stopListening?.();
  }

  return {
    subscribe,
    stop,
    isSubscribed: () => unlisten !== null,
  };
}

/**
 * Live-refresh hook for the chat message tabs.
 *
 * Listens for the backend `chat-messages-inserted` event (emitted per drain
 * batch with the inserted row count plus per-row filter metadata). A batch
 * that cannot match the visible day filter still refreshes the global day
 * list / optional sidebar aggregate, but does not bump the epoch, arm the
 * pending gate or trigger a window reset. A relevant batch first refreshes
 * the day list (a new-day arrival postdates the cached list), then reloads
 * the sidebar list via `onInsert` when the view provides one. When the view
 * is parked at the live head (descending order, no older pages loaded, active
 * day latest-or-unset) the hook calls `reset(true)` to refetch through the
 * view's own loader while keeping rows mounted (no blank spinner / scroll
 * jump); it stays under the existing `useChatRequestGuard` generation guard.
 * Otherwise the matching batch count accumulates in `pendingCount` for the
 * view's N-new-messages pill, whose click calls `showNewest()`: plain
 * `reset()` would repeat the stale window (oldest page under asc order, or
 * the selected past day) and clear the count without showing the messages.
 *
 * `hasOlderPages` is view-owned pagination state (set in the load-more path,
 * cleared in `reset()`/selection changes): the raw `offset` cannot detect the
 * newest page because loaders advance it on every successful load, including
 * the first one. The listener is removed on unmount; a registration that
 * resolves after unmount is released immediately, and transient registration
 * failures retry with capped backoff.
 */
export function useChatLiveRefresh(options: {
  sortOrder: Ref<"asc" | "desc">;
  hasOlderPages: Ref<boolean>;
  dateNav: {
    activeDay: Ref<string | null>;
    days: Ref<Array<{ day: string }>>;
    loadDays: () => Promise<void>;
    boundsForDay: (day: string) => { startTime: string; endTime: string };
    jumpToDay: (day: string | null) => void;
  };
  /** `keepRows` is set for live-head refreshes: the list stays mounted (no
   *  blank spinner / scroll jump) until the replacement page arrives. */
  reset: (keepRows?: boolean) => void;
  onInsert?: () => void;
  /** View-visible query filter, read on every insert. Active-day bounds are
   *  applied separately from `dateNav`. Return `null` when the view has no
   *  active channel/conversation window, so no insert can affect it. */
  insertFilter?: () => ChatInsertFilter | null;
}) {
  const pendingCount = ref(0);
  // Per-view instance state: each mounted tab marks its own pending/epoch on
  // the shared event and clears only after its own post-insert flight commits.
  const insertEpoch = ref(0);
  const insertPendingGate = ref(false);
  let mounted = true;

  /** True when viewing the newest day (or no day filter at all). */
  function isLatestDay(): boolean {
    const active = options.dateNav.activeDay.value;
    if (!active) return true;
    const days = options.dateNav.days.value;
    if (days.length === 0) return true;
    return days[0].day === active;
  }

  function isLiveHead(): boolean {
    return (
      options.sortOrder.value === "desc" &&
      !options.hasOlderPages.value &&
      isLatestDay()
    );
  }

  /** Pending-pill action: jump to the newest window and reload it. */
  function showNewest(): void {
    pendingCount.value = 0;
    options.sortOrder.value = "desc";
    if (options.dateNav.activeDay.value !== null) {
      // The day watcher restarts the window for the unfiltered live view.
      options.dateNav.jumpToDay(null);
    } else {
      options.reset();
    }
  }

  /** Number of inserted rows that can match the visible query/day filter. */
  function countMatchingInserts(payload: ChatMessagesInsertedPayload): number {
    const descriptor = options.insertFilter?.();
    if (descriptor === null) return 0;
    const filter: ChatInsertFilter = { ...(descriptor ?? {}) };
    const active = options.dateNav.activeDay.value;
    if (active) {
      const bounds = options.dateNav.boundsForDay(active);
      filter.startTime = filter.startTime ?? bounds.startTime;
      filter.endTime = filter.endTime ?? bounds.endTime;
    }
    return countMatchingChatInserts(payload, filter);
  }

  function handleInsert(payload: ChatMessagesInsertedPayload): void {
    const matched = countMatchingInserts(payload);
    if (matched === 0) {
      // Day list and sidebar aggregates span all channels/days: keep them
      // fresh, but do not invalidate a window they cannot affect.
      void options.dateNav.loadDays();
      options.onInsert?.();
      return;
    }
    // Supersede every in-flight load before the async classification window,
    // and block appends until a post-insert flight has committed.
    insertEpoch.value += 1;
    insertPendingGate.value = true;
    void (async () => {
      try {
        await options.dateNav.loadDays();
      } catch {
        // Fall through with the cached day list.
      }
      options.onInsert?.();
      if (!mounted) return;
      if (isLiveHead()) {
        // Keep the rendered rows until the new page replaces them: clearing
        // here unmounts the scroll container (blank spinner, yanked scroll,
        // lost focus) on every live insert batch.
        options.reset(true);
      } else {
        // Parked (asc / past-day / multi-page) readers keep their rows and the
        // pill. A reset here would clear pendingCount and reload page 0,
        // truncating the history the pill exists to protect. The gate stays
        // armed until the user clicks the pill (showNewest) or reloads.
        pendingCount.value += matched;
      }
    })();
  }

  const subscription = createChatInsertSubscription({
    onInsert: handleInsert,
    onLateAttach: () => {
      // A load may have completed while the listener was down; an insert in
      // that gap was missed and its offset window is stale. Invalidate it and
      // reload page 0 now that registration finally succeeded.
      insertEpoch.value += 1;
      options.reset(false);
    },
  });

  async function subscribe(): Promise<void> {
    await subscription.subscribe();
  }

  onUnmounted(() => {
    mounted = false;
    subscription.stop();
  });

  return {
    pendingCount,
    showNewest,
    insertEpoch,
    insertPendingGate,
    subscribe,
  };
}
