/** Pure item-quantity trend helpers shared by ItemTrendsView and the widget. */

export interface ItemTrendPointLike {
  timestamp: string;
  inventory_count: number;
  storage_count: number;
  total_count: number;
}

export interface ItemTrendSummary {
  opening: ItemTrendPointLike | null;
  latest: ItemTrendPointLike | null;
  minTotal: number | null;
  maxTotal: number | null;
  netTotal: number;
}

/** Downsample absolute points to <= maxPoints while keeping first and last. */
export function downsampleItemPoints<T extends ItemTrendPointLike>(
  points: readonly T[],
  maxPoints = 400,
): T[] {
  if (points.length === 0) return [];
  const limit = Math.max(2, Math.floor(maxPoints));
  if (points.length <= limit) return [...points];
  const step = Math.ceil(points.length / limit);
  const out: T[] = [];
  for (let i = 0; i < points.length; i += step) {
    out.push(points[i]);
  }
  const last = points[points.length - 1];
  if (out[out.length - 1] !== last) out.push(last);
  return out;
}

export function summarizeItemHistory(
  points: readonly ItemTrendPointLike[],
): ItemTrendSummary {
  if (points.length === 0) {
    return {
      opening: null,
      latest: null,
      minTotal: null,
      maxTotal: null,
      netTotal: 0,
    };
  }
  let minTotal = Number.POSITIVE_INFINITY;
  let maxTotal = Number.NEGATIVE_INFINITY;
  for (const point of points) {
    if (point.total_count < minTotal) minTotal = point.total_count;
    if (point.total_count > maxTotal) maxTotal = point.total_count;
  }
  const opening = points[0];
  const latest = points[points.length - 1];
  return {
    opening,
    latest,
    minTotal,
    maxTotal,
    netTotal: latest.total_count - opening.total_count,
  };
}

export function shortItemTimestamp(ts: string): string {
  return ts.length >= 16 ? ts.slice(5, 16) : ts;
}

export function itemTrendRangeDays(
  days = 30,
  now: Date = new Date(),
): { start: string; end: string } {
  const toSpaceUTC = (d: Date) =>
    d.toISOString().slice(0, 19).replace("T", " ");
  const start = new Date(now.getTime() - days * 24 * 60 * 60 * 1000);
  return { start: toSpaceUTC(start), end: toSpaceUTC(now) };
}
