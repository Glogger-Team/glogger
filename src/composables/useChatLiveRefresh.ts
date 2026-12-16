import { onUnmounted, ref, type Ref } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/**
 * Live-refresh hook for the chat message tabs.
 *
 * Listens for the backend `chat-messages-inserted` event (emitted per drain
 * batch with the inserted row count). Each batch first refreshes the day list
 * (a new-day arrival postdates the cached list), then reloads the sidebar
 * list via `onInsert` when the view provides one. When the view is parked at
 * the live head (descending order, no older pages loaded, active day
 * latest-or-unset) the hook calls `reset(true)` to refetch through the view's
 * own loader while keeping rows mounted (no blank spinner / scroll jump);
 * it stays under the existing `useChatRequestGuard` generation guard.
 * Otherwise the batch count accumulates in `pendingCount` for the
 * view's N-new-messages pill, whose click calls `showNewest()`: plain
 * `reset()` would repeat the stale window (oldest page under asc order, or
 * the selected past day) and clear the count without showing the messages.
 *
 * `hasOlderPages` is view-owned pagination state (set in the load-more path,
 * cleared in `reset()`/selection changes): the raw `offset` cannot detect the
 * newest page because loaders advance it on every successful load, including
 * the first one. The listener is removed on unmount; a registration that
 * resolves after unmount is released immediately.
 */
export function useChatLiveRefresh(options: {
  sortOrder: Ref<"asc" | "desc">;
  hasOlderPages: Ref<boolean>;
  dateNav: {
    activeDay: Ref<string | null>;
    days: Ref<Array<{ day: string }>>;
    loadDays: () => Promise<void>;
    jumpToDay: (day: string | null) => void;
  };
  /** `keepRows` is set for live-head refreshes: the list stays mounted (no
   *  blank spinner / scroll jump) until the replacement page arrives. */
  reset: (keepRows?: boolean) => void;
  onInsert?: () => void;
}) {
  const pendingCount = ref(0);
  // Per-view instance state: each mounted tab marks its own pending/epoch on
  // the shared event and clears only after its own post-insert flight commits.
  const insertEpoch = ref(0);
  const insertPendingGate = ref(false);
  let unlisten: UnlistenFn | null = null;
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

  async function handleInsert(count: number): Promise<void> {
    // Supersede every in-flight load before the async classification window,
    // and block appends until a post-insert flight has committed.
    insertEpoch.value += 1;
    insertPendingGate.value = true;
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
      pendingCount.value += count;
    }
  }

  // Retryable subscription. Every load entry point awaits subscribe(), so a
  // transient listen() failure is retried on the next load instead of leaving
  // the tab deaf for the whole mount. There is no success-only `ready` latch.
  let subscribeInFlight: Promise<void> | null = null;
  let subscriptionFailed = false;
  async function subscribe(): Promise<void> {
    if (unlisten || !mounted) return;
    if (subscribeInFlight) return subscribeInFlight;
    subscribeInFlight = (async () => {
      try {
        const stop = await listen<number>("chat-messages-inserted", (event) => {
          void handleInsert(
            typeof event.payload === "number" ? event.payload : 1,
          );
        });
        if (mounted) {
          unlisten = stop;
          // A load may have completed while the listener was down; an insert
          // in that gap was missed and its offset window is stale. Invalidate
          // it and reload page 0 now that registration finally succeeded.
          if (subscriptionFailed) {
            subscriptionFailed = false;
            insertEpoch.value += 1;
            options.reset(false);
          }
        } else {
          stop();
        }
      } catch (e) {
        console.error("Failed to subscribe to chat inserts:", e);
        subscriptionFailed = true;
        // No listener installed: the next load retries. The load still runs
        // so no view hangs on an empty, non-spinning list.
      } finally {
        subscribeInFlight = null;
      }
    })();
    return subscribeInFlight;
  }

  onUnmounted(() => {
    mounted = false;
    if (unlisten) unlisten();
  });

  return {
    pendingCount,
    showNewest,
    insertEpoch,
    insertPendingGate,
    subscribe,
  };
}
