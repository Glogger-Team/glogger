// Pure item-trend helper pins: downsampling keeps endpoints, summary computes
// opening/latest/net/min/max, date window is space-format UTC. Run:
// `node --test src/composables/itemTrends.test.ts`
// @ts-ignore: no @types/node on purpose
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  downsampleItemPoints,
  itemTrendRangeDays,
  shortItemTimestamp,
  summarizeItemHistory,
  type ItemTrendPointLike,
} from "./itemTrends.ts";

const point = (
  timestamp: string,
  inventory: number,
  storage: number,
): ItemTrendPointLike => ({
  timestamp,
  inventory_count: inventory,
  storage_count: storage,
  total_count: inventory + storage,
});

describe("itemTrends helpers", () => {
  it("downsamples without mutating and keeps first and last points", () => {
    const points = Array.from({ length: 10 }, (_, i) =>
      point(`2026-10-26 12:0${i}:00`, i, 1),
    );
    const small = downsampleItemPoints(points, 100);
    assert.deepEqual(small, points);
    assert.notEqual(small, points, "returns a copy");
    const reduced = downsampleItemPoints(points, 3);
    assert.ok(reduced.length <= 3, "strictly bounded");
    assert.equal(reduced[0], points[0]);
    assert.equal(reduced[reduced.length - 1], points[9]);
    const exactMultiple = Array.from({ length: 800 }, (_, i) =>
      point(`2026-10-26 12:00:${String(i % 60).padStart(2, "0")}`, i, 0),
    );
    assert.equal(downsampleItemPoints(exactMultiple, 400).length, 400);
    assert.deepEqual(downsampleItemPoints([], 4), []);
  });

  it("summarizes opening, latest, net and bounds", () => {
    const empty = summarizeItemHistory([]);
    assert.equal(empty.opening, null);
    assert.equal(empty.latest, null);
    assert.equal(empty.minTotal, null);
    assert.equal(empty.maxTotal, null);
    assert.equal(empty.netTotal, 0);
    const points = [
      point("2026-10-26 12:00:00", 2, 3),
      point("2026-10-26 13:00:00", 1, 8),
      point("2026-10-26 14:00:00", 4, 2),
    ];
    const summary = summarizeItemHistory(points);
    assert.equal(summary.opening?.total_count, 5);
    assert.equal(summary.latest?.total_count, 6);
    assert.equal(summary.netTotal, 1);
    assert.equal(summary.minTotal, 5);
    assert.equal(summary.maxTotal, 9);
    const anchored = summarizeItemHistory(
      [point("2026-10-26 12:00:00", 4, 0)],
      point("2026-10-20 12:00:00", 10, 0),
    );
    assert.equal(anchored.opening?.total_count, 4);
    assert.equal(anchored.latest?.total_count, 4);
    assert.equal(
      anchored.netTotal,
      -6,
      "net uses the opening point at/before window start",
    );
  });

  it("formats timestamps and day ranges as space-format UTC", () => {
    assert.equal(shortItemTimestamp("2026-10-26 13:45:00"), "10-26 13:45");
    assert.equal(shortItemTimestamp("short"), "short");
    const range = itemTrendRangeDays(7, new Date("2026-10-26T13:45:00.000Z"));
    assert.deepEqual(range, {
      start: "2026-10-19 13:45:00",
      end: "2026-10-26 13:45:00",
    });
  });
});
