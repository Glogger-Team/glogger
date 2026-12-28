/**
 * Pins for quest cooldown classification.
 * Run: `node --test src/utils/questDisplay.test.ts`
 */
// @ts-ignore: no @types/node on purpose
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { getQuestCooldownState, questCooldownEndsAt } from "./questDisplay.ts";
import type { QuestInfo } from "../types/gameData/quests.ts";

function quest(raw: QuestInfo["raw"]): QuestInfo {
  return { internal_name: "Q1", raw };
}

describe("getQuestCooldownState", () => {
  it("returns no_record when there is no completion timestamp", () => {
    const s = getQuestCooldownState(
      quest({ ReuseTime_Hours: 22 }),
      null,
      Date.UTC(2026, 0, 10),
    );
    assert.deepEqual(s, { kind: "no_record" });
  });

  it("returns ready when completion is older than reuse duration", () => {
    const s = getQuestCooldownState(
      quest({ ReuseTime_Hours: 22 }),
      "2026-01-01 00:00:00",
      Date.UTC(2026, 0, 2, 0, 0, 0),
    );
    assert.equal(s.kind, "ready");
  });

  it("returns on_cooldown when completion is within reuse duration", () => {
    const s = getQuestCooldownState(
      quest({ ReuseTime_Hours: 22 }),
      "2026-01-01 00:00:00",
      Date.UTC(2026, 0, 1, 10, 0, 0),
    );
    assert.equal(s.kind, "on_cooldown");
  });

  it("returns unreadable for malformed timestamp (never ready)", () => {
    const s = getQuestCooldownState(
      quest({ ReuseTime_Hours: 22 }),
      "not-a-timestamp",
      Date.UTC(2026, 0, 10),
    );
    assert.deepEqual(s, { kind: "unreadable", raw: "not-a-timestamp" });
    assert.notEqual(s.kind, "ready");
    assert.equal(
      questCooldownEndsAt(quest({ ReuseTime_Hours: 22 }), "not-a-timestamp"),
      null,
    );
  });
});
