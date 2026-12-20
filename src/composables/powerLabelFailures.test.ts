/**
 * Pins the picker's power-label failure notice lifecycle: failures from a
 * previous report must not keep "Power labels unavailable" stuck when the next
 * report's labels load or when stale keys are no longer displayed.
 */
// @ts-ignore: no @types/node on purpose (see src/composables/useZoneKeys.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { PowerLabelFailureState } from "./powerLabelFailures.ts";

describe("power label failure state", () => {
  it("clears stale failures when the next displayed report loads", () => {
    const state = new PowerLabelFailureState();
    state.recordFailure(["OldPower:4"]);
    assert.equal(
      state.prune(new Set(["OldPower:4"])),
      true,
      "failed slot shows the raw-power notice",
    );

    state.reset();
    assert.equal(
      state.recordSuccess(["NewPower:2"], new Set(["NewPower:2"])),
      false,
      "seed reset + successful new report clears the notice",
    );

    state.recordFailure(["OldPower:4"]);
    assert.equal(
      state.recordSuccess(["NewPower:2"], new Set(["NewPower:2"])),
      false,
      "report swap without reset prunes the no-longer-displayed failure",
    );

    state.recordFailure(["OldPower:4"]);
    assert.equal(
      state.prune(new Set(["NewPower:2"])),
      false,
      "all-cached path (needed.size === 0) prunes stale failures",
    );
  });

  it("keeps the notice until every displayed failed key loads", () => {
    const state = new PowerLabelFailureState();
    const reachable = new Set(["HeadPower:4", "ChestPower:4"]);
    state.recordFailure(reachable);
    assert.equal(state.recordSuccess(["HeadPower:4"], reachable), true);
    assert.equal(state.recordSuccess(["ChestPower:4"], reachable), false);
  });

  it("ignores a stale lookup failure after a newer success for the same key", async () => {
    const state = new PowerLabelFailureState();
    const cached = new Set<string>();
    const reachable = new Set(["Blaze:4"]);
    const gateA = Promise.withResolvers<void>();
    const gateB = Promise.withResolvers<void>();
    let labelError = false;
    const run = async (
      gate: Promise<void>,
      requestKeys: string[],
    ): Promise<boolean> => {
      try {
        await gate;
        for (const key of requestKeys) cached.add(key);
        labelError = state.recordSuccess(cached, reachable);
      } catch {
        state.recordFailure(requestKeys);
        labelError = state.prune(reachable, cached);
      }
      return labelError;
    };

    const a = run(gateA.promise, ["Blaze:4"]);
    const b = run(gateB.promise, ["Blaze:4"]);
    gateB.resolve(undefined);
    await b;
    assert.equal(labelError, false, "newer success keeps the notice clear");

    gateA.reject(new Error("late failure"));
    assert.equal(
      await a,
      false,
      "late failure for a cached key must not re-arm the notice",
    );
    assert.equal(labelError, false);

    // Needed.size === 0 path: a failure for an already-cached reachable key
    // must be dropped by prune(reachable, cached).
    state.recordFailure(["Blaze:4"]);
    assert.equal(
      state.prune(reachable, cached),
      false,
      "cached reachable failure is cleared on the all-cached path",
    );
  });

  it("ignores old-report failure after a disjoint new report succeeds", async () => {
    const state = new PowerLabelFailureState();
    const oldEpoch = state.epoch();
    state.recordFailure(["OldPower:4"]);
    state.reset();
    const newEpoch = state.epoch();
    let labelError = false;

    // New report loads its own disjoint key successfully.
    labelError =
      state.completeSuccess(
        newEpoch,
        ["NewPower:2"],
        new Set(["NewPower:2"]),
      ) ?? labelError;
    assert.equal(labelError, false);

    // Old report's lookup rejects late, captured against old reachable keys
    // while the current report only has NewPower:2 cached.
    const late = state.completeFailure(
      oldEpoch,
      ["OldPower:4"],
      new Set(["OldPower:4"]),
      new Set(["NewPower:2"]),
    );
    assert.equal(
      late,
      null,
      "stale epoch completion is ignored, not applied to the new report",
    );
    assert.equal(labelError, false, "old failure must not arm the notice");
  });

  it("ignores old-report success after a disjoint new report fails", async () => {
    const state = new PowerLabelFailureState();
    state.reset();
    const oldEpoch = state.epoch();
    state.reset();
    const newEpoch = state.epoch();
    let labelError = false;

    // Current report fails to load NewPower:2.
    labelError =
      state.completeFailure(
        newEpoch,
        ["NewPower:2"],
        new Set(["NewPower:2"]),
        new Set(["OldPower:4"]),
      ) ?? labelError;
    assert.equal(labelError, true, "current failure arms the notice");

    // Old report's success for OldPower:4 arrives after the new failure.
    const late = state.completeSuccess(
      oldEpoch,
      ["OldPower:4"],
      new Set(["OldPower:4"]),
    );
    assert.equal(
      late,
      null,
      "stale epoch success is ignored, not pruned into the new report",
    );
    assert.equal(
      labelError,
      true,
      "old success must not prune the current report's failure",
    );
  });

  it("recomputes reachable keys at completion for disjoint report swaps", () => {
    const state = new PowerLabelFailureState();
    state.reset();
    const epoch = state.epoch();
    const currentReachable = new Set(["NewPower:2"]);
    const currentCache = new Set(["NewPower:2"]);

    state.completeSuccess(epoch, currentCache, currentReachable);
    const lateFailure = state.completeFailure(
      epoch,
      ["OldPower:4"],
      currentReachable,
      currentCache,
    );
    assert.equal(
      lateFailure,
      false,
      "old key outside recomputed current reachable is pruned",
    );
  });
});
