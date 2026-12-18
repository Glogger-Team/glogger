// @ts-ignore: no @types/node on purpose (see src/composables/useZoneKeys.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose (see src/composables/useZoneKeys.test.ts)
import assert from "node:assert/strict";
import {
  buildCombatSessionWindow,
  formatUtcContractTimestamp,
} from "./combatSessionWindow.ts";

describe("combat session window helper", () => {
  it("formats the current instant as space-format UTC seconds", () => {
    assert.equal(
      formatUtcContractTimestamp(new Date("2026-11-17T12:34:56.789Z")),
      "2026-11-17 12:34:56",
    );
    assert.equal(formatUtcContractTimestamp(new Date(Number.NaN)), "");
  });

  it("pairs the backend startedAt stamp with the current UTC end bound", () => {
    assert.deepEqual(
      buildCombatSessionWindow(
        "2026-11-17 12:00:00",
        new Date("2026-11-17T12:34:56.789Z"),
      ),
      { startTs: "2026-11-17 12:00:00", endTs: "2026-11-17 12:34:56" },
    );
  });

  it("returns null until a live session has started", () => {
    const now = new Date("2026-11-17T12:34:56Z");
    assert.equal(buildCombatSessionWindow(null, now), null);
    assert.equal(buildCombatSessionWindow(undefined, now), null);
    assert.equal(buildCombatSessionWindow("", now), null);
    assert.equal(buildCombatSessionWindow("   ", now), null);
  });

  it("rejects non-contract start stamps instead of shifting them", () => {
    const now = new Date("2026-11-17T12:34:56Z");
    assert.equal(
      buildCombatSessionWindow("2026-11-17T12:00:00Z", now),
      null,
      "ISO T-family stamps are not the backend contract",
    );
    assert.equal(
      buildCombatSessionWindow("2026-11-17 12:00:00.123", now),
      null,
    );
    assert.equal(buildCombatSessionWindow("not-a-timestamp", now), null);
  });

  it("returns null for an invalid clock", () => {
    assert.equal(
      buildCombatSessionWindow("2026-11-17 12:00:00", new Date(Number.NaN)),
      null,
    );
  });

  it("passes an inverted window through for the backend's empty summary", () => {
    assert.deepEqual(
      buildCombatSessionWindow(
        "2026-11-17 12:10:00",
        new Date("2026-11-17T12:00:00Z"),
      ),
      { startTs: "2026-11-17 12:10:00", endTs: "2026-11-17 12:00:00" },
    );
  });
});
