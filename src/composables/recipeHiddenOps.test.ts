// @ts-ignore: no @types/node on purpose (see src/composables/useZoneKeys.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  appendPendingOp,
  applyHiddenOp,
  applyPendingOps,
  pendingEntryIdsForKey,
  rebasePendingOps,
  removePendingOps,
  type HiddenIdsOp,
  type PendingHiddenOp,
} from "./recipeHiddenOps.ts";

const hide = (itemId: number): HiddenIdsOp => ({ kind: "hide", itemId });
const restore: HiddenIdsOp = { kind: "restore" };

describe("recipeHiddenOps", () => {
  it("applies hide idempotently and restore clears all", () => {
    assert.deepEqual(applyHiddenOp([7], hide(3)), [7, 3]);
    assert.deepEqual(applyHiddenOp([7, 3], hide(3)), [7, 3]);
    assert.deepEqual(applyHiddenOp([7, 3], restore), []);
  });

  it("keeps queued ops in order and filters by identity key", () => {
    let queue: PendingHiddenOp<string>[] = [];
    queue = appendPendingOp(queue, "a", hide(1));
    queue = appendPendingOp(queue, "b", hide(99));
    queue = appendPendingOp(queue, "a", restore);
    queue = appendPendingOp(queue, "a", hide(2));

    assert.deepEqual(
      queue.map((entry) => entry.id),
      [1, 2, 3, 4],
    );
    assert.deepEqual(pendingEntryIdsForKey(queue, "a"), [1, 3, 4]);
    assert.deepEqual(applyPendingOps([5, 6], queue, "a"), [2]);
    assert.deepEqual(applyPendingOps([5, 6], queue, "b"), [5, 6, 99]);
  });

  it("rebases all pending ops for one identity onto live ids", () => {
    let queue: PendingHiddenOp<string>[] = [];
    queue = appendPendingOp(queue, "a", hide(1));
    queue = appendPendingOp(queue, "b", hide(99));
    queue = appendPendingOp(queue, "a", restore);
    queue = appendPendingOp(queue, "a", hide(2));

    const plan = rebasePendingOps(queue, "a", [7, 9]);
    assert.deepEqual(plan.ids, [2]);
    assert.deepEqual(plan.entryIds, [1, 3, 4]);
  });

  it("rebases earlier failures on current live ids, never a stale snapshot", () => {
    let queue: PendingHiddenOp<string>[] = [];
    queue = appendPendingOp(queue, "a", hide(1));
    // Another write committed id 9 while the hide of 1 was still pending.
    const plan = rebasePendingOps(queue, "a", [9]);
    assert.deepEqual(plan.ids, [9, 1]);
  });

  it("composes superseded failures in chronological order", () => {
    let queue: PendingHiddenOp<string>[] = [];
    queue = appendPendingOp(queue, "a", hide(1));
    queue = appendPendingOp(queue, "a", hide(2));
    assert.deepEqual(rebasePendingOps(queue, "a", []).ids, [1, 2]);

    let restoreQueue: PendingHiddenOp<string>[] = [];
    restoreQueue = appendPendingOp(restoreQueue, "a", restore);
    restoreQueue = appendPendingOp(restoreQueue, "a", hide(2));
    // restore happened first: input ids are cleared, then 2 is hidden.
    assert.deepEqual(rebasePendingOps(restoreQueue, "a", [4, 5]).ids, [2]);
  });

  it("removes only the entries a write persisted", () => {
    let queue: PendingHiddenOp<string>[] = [];
    queue = appendPendingOp(queue, "a", hide(1));
    queue = appendPendingOp(queue, "b", hide(99));
    queue = appendPendingOp(queue, "a", hide(2));

    const firstPlan = rebasePendingOps(queue, "a", []);
    const remaining = removePendingOps(queue, firstPlan.entryIds);
    assert.deepEqual(
      remaining.map((entry) => entry.id),
      [2],
    );
    assert.deepEqual(pendingEntryIdsForKey(remaining, "a"), []);
    assert.deepEqual(remaining[0].op, hide(99));

    assert.deepEqual(removePendingOps(remaining, []), remaining);
    assert.equal(removePendingOps(remaining, []).length, 1);
  });
});
