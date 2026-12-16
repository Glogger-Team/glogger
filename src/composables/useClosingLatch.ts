import { ref } from "vue";

/**
 * One-shot latch for a closing overlay: blocks re-entry (double-click,
 * confirm during the leave transition, confirm after a parent-initiated
 * close) and self-heals after `delayMs` so a parent that keeps the overlay
 * open cannot brick it. At most one timer is ever live and it always
 * belongs to the newest latch; `reset()` (called on open) kills it.
 *
 * `onHeal` runs when the latch self-heals — use it to restore whatever
 * session state the collapsed open-watcher never reset.
 */
export function useClosingLatch(delayMs = 300, onHeal?: () => void) {
  const latched = ref(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  function clearTimer() {
    if (timer) {
      clearTimeout(timer);
      timer = undefined;
    }
  }

  function latch() {
    latched.value = true;
    // A stale timer from a previous cycle must never clear this latch.
    clearTimer();
    timer = setTimeout(() => {
      latched.value = false;
      timer = undefined;
      onHeal?.();
    }, delayMs);
  }

  function reset() {
    latched.value = false;
    clearTimer();
  }

  return { latched, latch, reset };
}
