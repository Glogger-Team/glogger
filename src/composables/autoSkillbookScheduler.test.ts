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

  it("caps failure backoff at 3 attempts with 750/1500/3000 waits", () => {
    let r = step(createSchedulerState(), { type: "tick", now: 1000 });
    r = step(r.state, { type: "rebuildStart", now: 1750 });
    assert.equal(r.actions[0]?.type, "rebuild");
    r = step(r.state, { type: "rebuildFailure", now: 1800 });
    assert.equal(delayOf(r), 750);
    assert.equal(r.state.backoffArmed, true);
    r = step(r.state, { type: "rebuildStart", now: 2550 });
    r = step(r.state, { type: "rebuildFailure", now: 2600 });
    assert.equal(delayOf(r), 1500);
    r = step(r.state, { type: "rebuildStart", now: 4100 });
    r = step(r.state, { type: "rebuildFailure", now: 4150 });
    assert.equal(delayOf(r), 3000);
    assert.equal(r.state.retryCount, 3);
  });

  it("re-arms an exhausted episode once with a timer, never immediately", () => {
    let s = createSchedulerState();
    s = { ...s, retryCount: 3 };
    let r = step(s, { type: "tick", now: 1000 });
    assert.equal(
      r.actions[0]?.type,
      "schedule",
      "must not rebuild immediately",
    );
    assert.equal(delayOf(r), 1000);
    assert.equal(r.state.exhaustedRearmUsed, true);
    r = step(r.state, { type: "tick", now: 1200 });
    assert.deepEqual(r.actions, []);
    r = step(r.state, { type: "rebuildStart", now: 2000 });
    assert.equal(r.actions[0]?.type, "rebuild");
    r = step(r.state, { type: "rebuildSuccess", now: 2100 });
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
    r = step(r.state, {
      type: "listenerAttachResult",
      ok: false,
      lateAttach: false,
      now: 2000,
    });
    assert.equal(delayOf(r), 2000);
    r = step(r.state, {
      type: "listenerAttachResult",
      ok: false,
      lateAttach: false,
      now: 4000,
    });
    assert.equal(delayOf(r), 4000);
    r = step(r.state, {
      type: "listenerAttachResult",
      ok: false,
      lateAttach: false,
      now: 8000,
    });
    assert.deepEqual(r.actions, []);
    assert.equal(r.state.listenerRetryCount, 3);
  });

  it("clears the anchor and counters on success", () => {
    let r = step(createSchedulerState(), { type: "tick", now: 1000 });
    r = step(r.state, { type: "rebuildStart", now: 1750 });
    r = step(r.state, { type: "rebuildFailure", now: 1800 });
    assert.equal(r.state.firstPendingAt, 1000);
    r = step(r.state, { type: "rebuildStart", now: 2550 });
    r = step(r.state, { type: "rebuildSuccess", now: 2600 });
    assert.equal(r.state.firstPendingAt, 0);
    assert.equal(r.state.retryCount, 0);
    assert.equal(r.state.backoffArmed, false);
  });
});
