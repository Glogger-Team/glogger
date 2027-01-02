/**
 * Pins for display-timezone day bucketing and bounds math.
 * Run: `node --test src/utils/displayDay.test.ts`
 */
// @ts-ignore: no @types/node on purpose
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  displayDayBounds,
  displayDayOf,
  displayOffsetSeconds,
} from "./displayDay.ts";

describe("displayDayOf", () => {
  it("shifts stored UTC timestamps by the display offset", () => {
    assert.equal(displayDayOf("2026-01-15 12:00:00", 0), "2026-01-15");
    assert.equal(displayDayOf("2026-01-15 23:30:00", -3600), "2026-01-15");
    assert.equal(displayDayOf("2026-01-15 23:30:00", 3600), "2026-01-16");
    assert.equal(displayDayOf("2026-01-15 00:00:00", 3600), "2026-01-15");
    assert.equal(displayDayOf("2026-01-15 00:00:00", -1), "2026-01-14");
    assert.equal(displayDayOf("2026-01-15 19:00:00", 19800), "2026-01-16");
  });

  it("accepts ISO strings with a Z or numeric offset", () => {
    assert.equal(displayDayOf("2026-01-15T23:30:00Z", 3600), "2026-01-16");
    assert.equal(
      displayDayOf("2026-01-16T00:15:00+02:00", -25200),
      "2026-01-15",
    );
    assert.equal(displayDayOf("2026-01-16T00:15:00+02:00", 0), "2026-01-15");
  });

  it("handles month, year, and leap-day rollovers", () => {
    assert.equal(displayDayOf("2026-12-31 23:30:00", 3600), "2027-01-01");
    assert.equal(displayDayOf("2024-03-01 00:30:00", -3600), "2024-02-29");
    assert.equal(displayDayOf("2025-03-01 00:30:00", -3600), "2025-02-28");
  });

  it("buckets DST dates using the single supplied offset", () => {
    // 2026-03-08 is US spring-forward; 2026-11-01 is fall-back.
    assert.equal(displayDayOf("2026-03-08 04:30:00", -18000), "2026-03-07");
    assert.equal(displayDayOf("2026-03-08 04:30:00", -14400), "2026-03-08");
    assert.equal(displayDayOf("2026-11-01 04:30:00", -14400), "2026-11-01");
    assert.equal(displayDayOf("2026-11-01 04:30:00", -18000), "2026-10-31");
  });

  it("falls back to the timestamp prefix for unparseable input", () => {
    assert.equal(displayDayOf("not-a-timestamp", 3600), "not-a-time");
    assert.equal(displayDayOf("", 0), "");
  });
});

describe("displayDayBounds", () => {
  it("returns inclusive UTC bounds for UTC, positive, and negative offsets", () => {
    assert.deepEqual(displayDayBounds("2026-01-15", 0), {
      startTime: "2026-01-15 00:00:00",
      endTime: "2026-01-15 23:59:59",
    });
    assert.deepEqual(displayDayBounds("2026-01-15", 3600), {
      startTime: "2026-01-14 23:00:00",
      endTime: "2026-01-15 22:59:59",
    });
    assert.deepEqual(displayDayBounds("2026-01-15", -25200), {
      startTime: "2026-01-15 07:00:00",
      endTime: "2026-01-16 06:59:59",
    });
    assert.deepEqual(displayDayBounds("2026-01-15", 19800), {
      startTime: "2026-01-14 18:30:00",
      endTime: "2026-01-15 18:29:59",
    });
  });

  it("keeps the bounds adjacent to the next day", () => {
    const offset = 3600;
    const day = "2026-01-15";
    const { startTime, endTime } = displayDayBounds(day, offset);

    assert.equal(displayDayOf(startTime, offset), day);
    assert.equal(displayDayOf(endTime, offset), day);
    assert.equal(displayDayOf("2026-01-14 22:59:59", offset), "2026-01-14");
    assert.equal(displayDayOf("2026-01-15 23:00:00", offset), "2026-01-16");
  });

  it("uses one fixed offset on DST transition dates", () => {
    assert.deepEqual(displayDayBounds("2026-03-08", -14400), {
      startTime: "2026-03-08 04:00:00",
      endTime: "2026-03-09 03:59:59",
    });
    assert.deepEqual(displayDayBounds("2026-03-08", -18000), {
      startTime: "2026-03-08 05:00:00",
      endTime: "2026-03-09 04:59:59",
    });
  });

  it("handles year-end boundaries", () => {
    assert.deepEqual(displayDayBounds("2026-12-31", 3600), {
      startTime: "2026-12-30 23:00:00",
      endTime: "2026-12-31 22:59:59",
    });
  });
});

describe("displayOffsetSeconds", () => {
  it("returns 0 for UTC regardless of the server offset", () => {
    assert.equal(displayOffsetSeconds("utc", 7200), 0);
    assert.equal(displayOffsetSeconds("utc", null), 0);
  });

  it("returns the server offset when set and 0 when unset", () => {
    assert.equal(displayOffsetSeconds("server", 7200), 7200);
    assert.equal(displayOffsetSeconds("server", -25200), -25200);
    assert.equal(displayOffsetSeconds("server", null), 0);
  });

  it("returns the host local offset for local mode and ignores the server offset", () => {
    const original = Date.prototype.getTimezoneOffset;
    // Stub a non-UTC host offset (UTC-5) so the sign cannot be masked on UTC CI.
    Date.prototype.getTimezoneOffset = () => 300;
    try {
      assert.equal(displayOffsetSeconds("local", 7200), -18000);
      assert.equal(displayOffsetSeconds("local", 0), -18000);
      Date.prototype.getTimezoneOffset = () => -330;
      assert.equal(displayOffsetSeconds("local", 0), 19800);
    } finally {
      Date.prototype.getTimezoneOffset = original;
    }
  });
});
