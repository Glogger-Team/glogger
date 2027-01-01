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

/** Downsample absolute points to at most `maxPoints` while keeping first and last. */
export function downsampleItemPoints<T extends ItemTrendPointLike>(
  points: readonly T[],
  maxPoints = 400,
): T[] {
  if (points.length === 0) return [];
  const limit = Math.max(2, Math.floor(maxPoints));
  if (points.length <= limit) return [...points];
  const n = points.length;
  const step = (n - 1) / (limit - 1);
  const out: T[] = [];
  let lastIndex = -1;
  for (let i = 0; i < limit; i++) {
    const index = Math.round(i * step);
    if (index !== lastIndex) {
      out.push(points[index]);
      lastIndex = index;
    }
  }
  return out;
}

export function summarizeItemHistory(
  points: readonly ItemTrendPointLike[],
  openingPoint: ItemTrendPointLike | null = null,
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
  const baseline = openingPoint ?? opening;
  return {
    opening,
    latest,
    minTotal,
    maxTotal,
    netTotal: latest.total_count - baseline.total_count,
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
