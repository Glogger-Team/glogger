/**
 * Pure pins for the auto-skillbook rebuild scheduler.
 * Run: node --test src/composables/autoSkillbookScheduler.test.ts
 */
// @ts-ignore: no @types/node on purpose (see statehelmPlannerLogic.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose (see statehelmPlannerLogic.test.ts)
import assert from "node:assert/strict";
import {
  createSchedulerState,
  reduceScheduler,
  REBUILD_DEBOUNCE_MS,
  REBUILD_MAX_WAIT_MS,
} from "./autoSkillbookScheduler.ts";

function step(state: any, input: any) {
  return reduceScheduler(state, input);
}

function delayOf(result: any): number {
  assert.equal(result.actions[0]?.type, "schedule");
  return result.actions[0].delayMs;
}

/** Three real failing passes, each entered from its own backoff timer. */
function driveToExhaustion() {
  let r = step(createSchedulerState(), { type: "tick", now: 1000 });
  const rounds = [
    [1750, 1800, 750],
    [2550, 2600, 1500],
    [4100, 4150, 3000],
  ];
  for (const [startAt, failAt, expected] of rounds) {
    const start = step(r.state, {
      type: "rebuildStart",
      now: startAt,
      fromBackoff: r.state.backoffArmed,
    });
    assert.equal(
      start.actions[0]?.type,
      "rebuild",
      "a backoff timer's rebuildStart must be allowed",
    );
    r = step(start.state, { type: "rebuildFailure", now: failAt });
    assert.equal(delayOf(r), expected);
  }
  // Fourth failing pass has no retry budget left: exhaustion, no new timer.
  const lastStart = step(r.state, {
    type: "rebuildStart",
    now: 7150,
    fromBackoff: r.state.backoffArmed,
  });
  assert.equal(lastStart.actions[0]?.type, "rebuild");
  r = step(lastStart.state, { type: "rebuildFailure", now: 7200 });
  assert.deepEqual(r.actions, []);
  return r;
}

describe("auto-skillbook rebuild scheduler", () => {
  it("uses a 750ms trailing debounce", () => {
    let r = step(createSchedulerState(), { type: "tick", now: 1000 });
    assert.equal(delayOf(r), REBUILD_DEBOUNCE_MS);
    assert.equal(r.state.gen, 1);
    assert.equal(r.state.pending, true);
    r = step(r.state, { type: "tick", now: 1200 });
    assert.equal(delayOf(r), REBUILD_DEBOUNCE_MS);
    assert.equal(r.state.gen, 2);
  });

  it("caps the max-wait at 3s from the first pending trigger", () => {
    let r = step(createSchedulerState(), { type: "tick", now: 1000 });
    r = step(r.state, { type: "tick", now: 1500 });
    r = step(r.state, { type: "tick", now: 2000 });
    r = step(r.state, { type: "tick", now: 3500 });
    assert.equal(delayOf(r), Math.max(0, REBUILD_MAX_WAIT_MS - (3500 - 1000)));
  });

  it("caps failure backoff at 3 attempts with a rebuild per retry start", () => {
    const r = driveToExhaustion();
    assert.equal(r.state.retryCount, 3);
    assert.equal(
      r.state.backoffArmed,
      false,
      "no backoff waits after exhaustion",
    );
  });

  it("allows only the timer-fired start to consume backoff (transition table)", () => {
    const transitions: Array<{
      input: any;
      action: string | null;
      backoff: boolean;
      pass: boolean;
      needs?: boolean;
    }> = [
      {
        input: { type: "tick", now: 1000 },
        action: "schedule",
        backoff: false,
        pass: false,
      },
      {
        input: { type: "rebuildStart", now: 1750 },
        action: "rebuild",
        backoff: false,
        pass: true,
      },
      {
        input: { type: "rebuildFailure", now: 1800 },
        action: "schedule",
        backoff: true,
        pass: false,
      },
      {
        input: { type: "rebuildStart", now: 1900 },
        action: null,
        backoff: true,
        pass: false,
        needs: true,
      },
      {
        input: { type: "rebuildStart", now: 2550, fromBackoff: true },
        action: "rebuild",
        backoff: false,
        pass: true,
      },
      {
        input: { type: "rebuildSuccess", now: 2600 },
        action: null,
        backoff: false,
        pass: false,
      },
    ];
    let r = step(createSchedulerState(), transitions[0].input);
    assert.equal(r.actions[0]?.type, transitions[0].action);
    for (const transition of transitions.slice(1)) {
      r = step(r.state, transition.input);
      assert.equal(
        r.actions[0]?.type ?? null,
        transition.action,
        `action for ${transition.input.type}`,
      );
      assert.equal(r.state.backoffArmed, transition.backoff);
      assert.equal(r.state.passInFlight, transition.pass);
      if (transition.needs !== undefined) {
        assert.equal(r.state.needsRebuild, transition.needs);
      }
    }
    assert.equal(r.state.retryCount, 0);
    assert.equal(r.state.firstPendingAt, 0);
  });

  it("re-arms an exhausted episode once with a timer, never immediately", () => {
    const exhausted = driveToExhaustion();
    let r = step(exhausted.state, { type: "tick", now: 5000 });
    assert.equal(
      r.actions[0]?.type,
      "schedule",
      "must not rebuild immediately",
    );
    assert.equal(delayOf(r), 1000);
    assert.equal(r.state.exhaustedRearmUsed, true);
    r = step(r.state, { type: "tick", now: 5200 });
    assert.deepEqual(r.actions, []);
    r = step(r.state, { type: "rebuildStart", now: 6000 });
    assert.equal(r.actions[0]?.type, "rebuild");
    r = step(r.state, { type: "rebuildSuccess", now: 6100 });
    assert.equal(r.state.retryCount, 0);
    assert.equal(r.state.exhaustedRearmUsed, false);
  });

  it("converts a mid-pass trigger into a follow-up rebuild", () => {
    let r = step(createSchedulerState(), { type: "rebuildStart", now: 1000 });
    assert.equal(r.actions[0]?.type, "rebuild");
    r = step(r.state, { type: "tick", now: 1100 });
    assert.equal(r.state.needsRebuild, true);
    assert.deepEqual(r.actions, []);
    r = step(r.state, { type: "rebuildSuccess", now: 1200 });
    assert.equal(r.actions[0]?.type, "rebuild");
    assert.equal(r.state.needsRebuild, false);
  });

  it("starts a fresh bounded episode on a control change", () => {
    let r = step(createSchedulerState(), { type: "tick", now: 1000 });
    r = step(r.state, { type: "rebuildStart", now: 1750 });
    r = step(r.state, { type: "rebuildFailure", now: 1800 });
    assert.equal(r.state.retryCount, 1);
    r = step(r.state, { type: "controlChange", now: 1900 });
    assert.equal(r.state.retryCount, 0);
    assert.equal(r.state.backoffArmed, false);
    assert.equal(delayOf(r), REBUILD_DEBOUNCE_MS);
  });

  it("retries listener attachment with a cap", () => {
    let r = step(createSchedulerState(), {
      type: "listenerAttachResult",
      ok: false,
      lateAttach: false,
      now: 1000,
    });
    assert.equal(delayOf(r), 1000);
    assert.equal((r.actions[0] as { channel?: string })?.channel, "listener");
    assert.equal(r.state.listenerPending, true);
    for (const [at, expected] of [
      [2000, 2000],
      [4000, 4000],
    ]) {
      r = step(r.state, {
        type: "listenerAttachResult",
        ok: false,
        lateAttach: false,
        now: at,
      });
      assert.equal(delayOf(r), expected);
    }
    r = step(r.state, {
      type: "listenerAttachResult",
      ok: false,
      lateAttach: false,
      now: 8000,
    });
    assert.deepEqual(r.actions, []);
    assert.equal(r.state.listenerRetryCount, 3);
    assert.equal(r.state.listenerPending, false);
  });

  it("pins listener success with and without a late attach", () => {
    let r = step(createSchedulerState(), {
      type: "listenerAttachResult",
      ok: false,
      lateAttach: false,
      now: 1000,
    });
    r = step(r.state, {
      type: "listenerAttachResult",
      ok: true,
      lateAttach: false,
      now: 2000,
    });
    assert.deepEqual(r.actions, []);
    assert.equal(r.state.listenerRetryCount, 0);
    assert.equal(r.state.listenerPending, false);

    r = step(r.state, {
      type: "listenerAttachResult",
      ok: true,
      lateAttach: true,
      now: 3000,
    });
    assert.equal(delayOf(r), REBUILD_DEBOUNCE_MS);
    assert.equal(r.state.listenerRetryCount, 0);
  });

  it("restores a fresh bounded listener episode after exhaustion", () => {
    let r = step(createSchedulerState(), {
      type: "listenerAttachResult",
      ok: false,
      lateAttach: false,
      now: 1000,
    });
    for (const at of [2000, 4000, 8000]) {
      r = step(r.state, {
        type: "listenerAttachResult",
        ok: false,
        lateAttach: false,
        now: at,
      });
    }
    assert.equal(r.state.listenerRetryCount, 3);
    r = step(r.state, { type: "listenerRetryReset", now: 9000 });
    assert.equal(r.state.listenerRetryCount, 0);
    r = step(r.state, {
      type: "listenerAttachResult",
      ok: false,
      lateAttach: false,
      now: 9100,
    });
    assert.equal(delayOf(r), 1000, "a fresh retry must be scheduled");
  });

  it("clears the anchor and counters on success", () => {
    let r = step(createSchedulerState(), { type: "tick", now: 1000 });
    r = step(r.state, { type: "rebuildStart", now: 1750 });
    r = step(r.state, { type: "rebuildFailure", now: 1800 });
    assert.equal(r.state.firstPendingAt, 1000);
    r = step(r.state, {
      type: "rebuildStart",
      now: 2550,
      fromBackoff: true,
    });
    r = step(r.state, { type: "rebuildSuccess", now: 2600 });
    assert.equal(r.state.firstPendingAt, 0);
    assert.equal(r.state.retryCount, 0);
    assert.equal(r.state.backoffArmed, false);
  });
});
