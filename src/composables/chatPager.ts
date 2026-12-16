/**
 * Pure scroll-position arithmetic for the chat message list.
 *
 * No Vue, DOM or Tauri imports: the component measures rows and applies the
 * returned scrollTop; every decision (anchor selection, snap policy, prepend
 * vs replacement, predecessor fallback, deferred replay) lives here so it can
 * be pinned with `node --test` without mounting a component.
 */

export interface RowBox {
  id: string;
  top: number;
}

export interface PagerSnapshot {
  scrollTop: number;
  anchorId?: string;
  anchorTop: number;
  rowTops: Map<string, number>;
  prevIds: Set<string>;
  /** A page-0 replacement snaps a top-parked reader; a prepend shifts. */
  topSnap: boolean;
}

export type ChangeKind = "prepend" | "replace" | "append" | "fresh";

/** The row currently at the viewport top (or the last row when scrolled past). */
export function selectAnchorRow(
  rows: RowBox[],
  scrollTop: number,
): RowBox | undefined {
  return rows.find((r) => r.top >= scrollTop) ?? rows[rows.length - 1];
}

/** Snapshot the visible window from DOM measurements supplied by the adapter. */
export function capturePagerSnapshot(
  scrollTop: number,
  rows: RowBox[],
  topSnap: boolean,
): PagerSnapshot {
  const anchor = selectAnchorRow(rows, scrollTop);
  return {
    scrollTop,
    anchorId: anchor?.id,
    anchorTop: anchor?.top ?? scrollTop,
    rowTops: new Map(rows.map((r) => [r.id, r.top])),
    prevIds: new Set(rows.map((r) => r.id)),
    topSnap,
  };
}

/**
 * One restore policy for clear-then-load, hidden reveal and visible replace:
 * top-follower snap -> exact row -> preserved predecessor -> wholesale reset.
 * Returns the new scrollTop; the adapter applies it to the container.
 */
export function restoreScrollTop(
  snapshot: PagerSnapshot,
  after: RowBox[],
  topSnap = snapshot.topSnap,
): number {
  if (topSnap && snapshot.scrollTop < 200) return 0;
  if (snapshot.anchorId) {
    const anchor = after.find((r) => r.id === snapshot.anchorId);
    if (anchor) return snapshot.scrollTop + (anchor.top - snapshot.anchorTop);
  }
  const candidates = after.filter((r) => snapshot.prevIds.has(r.id));
  const atOrAbove = candidates.filter(
    (r) => (snapshot.rowTops.get(r.id) ?? 0) <= snapshot.scrollTop,
  );
  const nearestBelow = candidates.reduce<RowBox | undefined>(
    (best, row) =>
      !best ||
      (snapshot.rowTops.get(row.id) ?? 0) < (snapshot.rowTops.get(best.id) ?? 0)
        ? row
        : best,
    undefined,
  );
  const preserved = atOrAbove[atOrAbove.length - 1] ?? nearestBelow;
  return preserved
    ? snapshot.scrollTop +
        (preserved.top - (snapshot.rowTops.get(preserved.id) ?? preserved.top))
    : 0;
}

/** Prepend keeps the last row and grows the list; a plain-tab (non-windowed)
 *  keep-rows replacement changes its first row; anything keeping its first
 *  row is an append; anything else is a fresh window. Only a caller tracking
 *  a window start (`canPrepend`) can prepend, and only a plain tab can land
 *  on the replacement restore — a windowed caller's wholesale change arrives
 *  clear-then-load, never as a mounted keep-rows replacement. */
export function classifyChange(
  prevIds: string[],
  nextIds: string[],
  canPrepend: boolean,
): ChangeKind {
  if (prevIds.length === 0 || nextIds.length === 0) return "fresh";
  if (
    canPrepend &&
    nextIds.length > prevIds.length &&
    nextIds[0] !== prevIds[0] &&
    nextIds[nextIds.length - 1] === prevIds[prevIds.length - 1]
  )
    return "prepend";
  if (!canPrepend && nextIds[0] !== prevIds[0]) return "replace";
  return "append";
}

/** Inputs to the prepend height correction; the sticky affordance is excluded
 *  by measuring preserved rows rather than total scrollHeight when possible. */
export function computeHeightDelta(before: number, after: number): number {
  return after - before;
}

/** A deferred snapshot is replayed only once the container has layout. */
export function shouldReplayDeferred(
  snapshot: PagerSnapshot | null,
  hasLayout: boolean,
): boolean {
  return snapshot !== null && hasLayout;
}

/** Reveal uses the same policy; a page-0 replacement snaps, a prepend shifts. */
export function deferredReplayScrollTop(
  snapshot: PagerSnapshot,
  after: RowBox[],
): number {
  return restoreScrollTop(snapshot, after);
}
