/**
 * Pure queue/rebase semantics for RecipeItemsWidget's optimistic hidden-id
 * writes.
 *
 * An entry stays queued from the moment a user hide/restore click is queued
 * until a write containing it is confirmed persisted. Keeping in-flight and
 * failed operations in the same ordered queue means:
 * - a failed write's intent is never dropped by a later write, and a retry
 *   never has to reconstruct it from a stale hidden-id snapshot;
 * - a successful write removes exactly the entries whose ops it persisted;
 * - clearing all entries on identity reset prevents cross-character leaks.
 *
 * Ops are applied in chronological order. `hide` and `restore` are idempotent
 * set transforms, so rebasing queued ops onto live ids is stable both when the
 * live ids already include them (optimistic state) and when they were reverted
 * to DB truth after a failure.
 */

export type HiddenIdsOp =
  { kind: "hide"; itemId: number } | { kind: "restore" };

export interface PendingHiddenOp<K = string> {
  /** Queue-unique id so a write removes only the entries it persisted. */
  id: number;
  key: K;
  op: HiddenIdsOp;
}

export function applyHiddenOp(
  ids: readonly number[],
  op: HiddenIdsOp,
): number[] {
  if (op.kind === "restore") return [];
  return ids.includes(op.itemId) ? [...ids] : [...ids, op.itemId];
}

export function appendPendingOp<K>(
  queue: readonly PendingHiddenOp<K>[],
  key: K,
  op: HiddenIdsOp,
): PendingHiddenOp<K>[] {
  const nextId = queue.reduce(
    (max, entry) => (entry.id > max ? entry.id : max),
    0,
  );
  return [...queue, { id: nextId + 1, key, op }];
}

export function pendingOpsForKey<K>(
  queue: readonly PendingHiddenOp<K>[],
  key: K,
): PendingHiddenOp<K>[] {
  return queue.filter((entry) => entry.key === key);
}

export function pendingEntryIdsForKey<K>(
  queue: readonly PendingHiddenOp<K>[],
  key: K,
): number[] {
  return pendingOpsForKey(queue, key).map((entry) => entry.id);
}

export function applyPendingOps<K>(
  ids: readonly number[],
  queue: readonly PendingHiddenOp<K>[],
  key: K,
): number[] {
  let result = [...ids];
  for (const entry of queue) {
    if (entry.key === key) result = applyHiddenOp(result, entry.op);
  }
  return result;
}

export interface RebasedHiddenOps {
  ids: number[];
  /** Entry ids the rebased ids include; remove only these on success. */
  entryIds: number[];
}

export function rebasePendingOps<K>(
  queue: readonly PendingHiddenOp<K>[],
  key: K,
  liveIds: readonly number[],
): RebasedHiddenOps {
  const entryIds: number[] = [];
  let ids = [...liveIds];
  for (const entry of queue) {
    if (entry.key !== key) continue;
    ids = applyHiddenOp(ids, entry.op);
    entryIds.push(entry.id);
  }
  return { ids, entryIds };
}

export function removePendingOps<K>(
  queue: readonly PendingHiddenOp<K>[],
  entryIds: readonly number[],
): PendingHiddenOp<K>[] {
  if (entryIds.length === 0) return [...queue];
  const removed = new Set(entryIds);
  return queue.filter((entry) => !removed.has(entry.id));
}
