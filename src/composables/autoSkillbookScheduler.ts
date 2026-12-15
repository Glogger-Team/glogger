/**
 * Pure scheduling state machine for the auto-skillbook rebuild.
 *
 * No Vue, Tauri, timer or storage imports: the owning composable feeds inputs
 * and executes the returned actions. This mirrors the shipped retry/debounce
 * semantics exactly (750 ms trailing debounce, 3000 ms max-wait, capped
 * backoff, one-shot 1000 ms re-arm after exhaustion, listener retry cap).
 */

export const REBUILD_DEBOUNCE_MS = 750;
export const REBUILD_MAX_WAIT_MS = 3000;
export const REBUILD_MAX_RETRIES = 3;
export const EXHAUSTED_REARM_MS = 1000;
export const LISTENER_MAX_RETRIES = 3;

export interface AutoSkillbookSchedulerState {
  /** Failures in the current episode; reset on success or control change. */
  retryCount: number;
  /** A backoff timer owns the episode (no competing debounce permitted). */
  backoffArmed: boolean;
  /** The single post-exhaustion re-arm has already been used. */
  exhaustedRearmUsed: boolean;
  /** Max-wait anchor (epoch ms), zero when no trigger is pending. */
  firstPendingAt: number;
  /** A rebuild timer is currently armed in the owning adapter. */
  pending: boolean;
  /** A trigger arrived during a pass and must be consumed by its follow-up. */
  needsRebuild: boolean;
  /** Monotonic trigger counter (diagnostic / test pin). */
  gen: number;
  /** A rebuild pass is in flight. */
  passInFlight: boolean;
  /** A post-exhaustion re-arm timer is the current episode's only trigger. */
  rearmActive: boolean;
  /** A listener retry timer is currently armed in the owning adapter. */
  listenerPending: boolean;
  /** Listener attach attempts in the current episode. */
  listenerRetryCount: number;
}

export type AutoSkillbookSchedulerInput =
  | { type: "tick"; now: number }
  | { type: "rebuildStart"; now: number; fromBackoff?: boolean }
  | { type: "rebuildSuccess"; now: number }
  | { type: "rebuildFailure"; now: number }
  | { type: "controlChange"; now: number }
  | {
      type: "listenerAttachResult";
      ok: boolean;
      lateAttach: boolean;
      now: number;
    }
  | { type: "listenerRetryReset"; now: number };

export interface ScheduleAction {
  type: "schedule";
  delayMs: number;
  channel?: "rebuild" | "listener";
  /** Timer fired from a failure backoff: its start is allowed to consume it. */
  fromBackoff?: boolean;
}

export type SchedulerAction =
  ScheduleAction | { type: "rebuild" } | { type: "none" };

export interface SchedulerResult {
  state: AutoSkillbookSchedulerState;
  actions: SchedulerAction[];
}

export function createSchedulerState(): AutoSkillbookSchedulerState {
  return {
    retryCount: 0,
    backoffArmed: false,
    exhaustedRearmUsed: false,
    firstPendingAt: 0,
    pending: false,
    needsRebuild: false,
    gen: 0,
    passInFlight: false,
    rearmActive: false,
    listenerPending: false,
    listenerRetryCount: 0,
  };
}

function schedule(
  delayMs: number,
  channel: "rebuild" | "listener" = "rebuild",
): ScheduleAction {
  return { type: "schedule", delayMs, channel };
}

/** Reduce one input; never mutates the supplied state. */
export function reduceScheduler(
  state: AutoSkillbookSchedulerState,
  input: AutoSkillbookSchedulerInput,
): SchedulerResult {
  const next: AutoSkillbookSchedulerState = { ...state };
  const actions: SchedulerAction[] = [];
  const now = input.now;

  switch (input.type) {
    case "tick": {
      next.gen++;
      if (state.backoffArmed) {
        next.needsRebuild = true;
        break;
      }
      if (state.retryCount >= REBUILD_MAX_RETRIES) {
        // Exhausted: consume the tick; one bounded re-arm with a timer only.
        next.needsRebuild = false;
        if (!state.exhaustedRearmUsed) {
          next.exhaustedRearmUsed = true;
          next.rearmActive = true;
          next.retryCount = 0;
          next.firstPendingAt = now;
          next.pending = true;
          actions.push(schedule(EXHAUSTED_REARM_MS));
        }
        break;
      }
      if (state.passInFlight || state.rearmActive) {
        // The in-flight pass / re-arm reads fresh state; no competing timer.
        next.needsRebuild = true;
        break;
      }
      if (state.retryCount > 0) {
        next.needsRebuild = true;
        break;
      }
      if (next.firstPendingAt === 0) next.firstPendingAt = now;
      next.pending = true;
      const remaining = REBUILD_MAX_WAIT_MS - (now - next.firstPendingAt);
      actions.push(
        schedule(Math.max(0, Math.min(REBUILD_DEBOUNCE_MS, remaining))),
      );
      break;
    }
    case "rebuildStart": {
      if (state.passInFlight || (state.backoffArmed && !input.fromBackoff)) {
        next.needsRebuild = true;
        break;
      }
      // The backoff timer's own start consumes the flag; a direct start
      // during backoff is refused above.
      next.backoffArmed = false;
      next.passInFlight = true;
      next.pending = false;
      next.needsRebuild = false;
      actions.push({ type: "rebuild" });
      break;
    }
    case "rebuildSuccess": {
      next.passInFlight = false;
      next.retryCount = 0;
      next.exhaustedRearmUsed = false;
      next.rearmActive = false;
      // A timer armed during the pass is converted into a follow-up rebuild.
      if (state.pending) next.needsRebuild = true;
      next.pending = false;
      next.firstPendingAt = 0;
      next.backoffArmed = false;
      if (next.needsRebuild) {
        next.needsRebuild = false;
        actions.push({ type: "rebuild" });
      }
      break;
    }
    case "rebuildFailure": {
      next.passInFlight = false;
      next.needsRebuild = false;
      if (state.retryCount < REBUILD_MAX_RETRIES) {
        next.retryCount++;
        if (next.firstPendingAt === 0) next.firstPendingAt = now;
        const wait = Math.min(
          REBUILD_DEBOUNCE_MS * 2 ** (next.retryCount - 1),
          REBUILD_MAX_WAIT_MS,
        );
        next.pending = true;
        next.backoffArmed = true;
        actions.push({ ...schedule(wait), fromBackoff: true });
      } else {
        // No backoff timer is armed after exhaustion, so ticks can reach the
        // one-shot re-arm branch above.
        next.firstPendingAt = 0;
        next.backoffArmed = false;
      }
      break;
    }
    case "controlChange": {
      next.gen++;
      next.pending = false;
      next.backoffArmed = false;
      next.retryCount = 0;
      next.exhaustedRearmUsed = false;
      next.rearmActive = false;
      next.firstPendingAt = now;
      next.needsRebuild = false;
      actions.push(schedule(REBUILD_DEBOUNCE_MS));
      break;
    }
    case "listenerAttachResult": {
      if (input.ok) {
        next.listenerRetryCount = 0;
        next.listenerPending = false;
        if (input.lateAttach) {
          next.gen++;
          next.pending = false;
          next.backoffArmed = false;
          next.retryCount = 0;
          next.exhaustedRearmUsed = false;
          next.rearmActive = false;
          next.firstPendingAt = now;
          next.needsRebuild = false;
          actions.push(schedule(REBUILD_DEBOUNCE_MS));
        }
        break;
      }
      if (state.listenerRetryCount < LISTENER_MAX_RETRIES) {
        next.listenerRetryCount++;
        const wait = 1000 * 2 ** (next.listenerRetryCount - 1);
        next.listenerPending = true;
        actions.push(schedule(wait, "listener"));
      } else {
        next.listenerPending = false;
      }
      break;
    }
    case "listenerRetryReset": {
      next.listenerRetryCount = 0;
      next.listenerPending = false;
      break;
    }
  }

  return { state: next, actions };
}
