/**
 * Pins for quest cooldown classification and completion-row mapping.
 * Run: `node --test src/composables/questDisplay.test.ts`
 */
// @ts-ignore: no @types/node on purpose
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  formatCooldownRemaining,
  formatReuseTime,
  getQuestCooldownState,
  isRepeatableQuest,
  mapQuestCompletionsByInternalName,
  questCooldownEndsAt,
} from "../utils/questDisplay.ts";
import type { QuestInfo } from "../types/gameData/quests.ts";
import type { QuestLastCompletion } from "../types/database.ts";

function quest(raw: QuestInfo["raw"]): QuestInfo {
  return { internal_name: "Q1", raw };
}

function row(over: Partial<QuestLastCompletion> = {}): QuestLastCompletion {
  return {
    quest_id: 1,
    quest_internal_name: null,
    quest_name: null,
    last_completed_at: "2026-01-01 00:00:00",
    ...over,
  };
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

describe("mapQuestCompletionsByInternalName", () => {
  const quests: QuestInfo[] = [
    { internal_name: "UniqueQuest", raw: { Name: "Unique Quest" } },
    { internal_name: "TackA", raw: { Name: "Tack Hammers" } },
    { internal_name: "TackB", raw: { Name: "Tack Hammers" } },
  ];

  it("prefers the backend-resolved internal_name", () => {
    const rows = [
      row({
        quest_internal_name: "UniqueQuest",
        quest_name: "Tack Hammers",
        last_completed_at: "2026-02-01 00:00:00",
      }),
    ];
    const m = mapQuestCompletionsByInternalName(rows, quests);
    assert.equal(m.get("UniqueQuest")?.quest_id, 1);
  });

  it("falls back to a CDN display Name only when that Name is unique", () => {
    const rows = [
      row({
        quest_name: "Unique Quest",
        last_completed_at: "2026-02-01 00:00:00",
      }),
    ];
    const m = mapQuestCompletionsByInternalName(rows, quests);
    assert.equal(m.size, 1);
    assert.equal(m.get("UniqueQuest")?.quest_name, "Unique Quest");
  });

  it("leaves an ambiguous duplicate CDN Name unmatched", () => {
    const rows = [
      row({
        quest_name: "Tack Hammers",
        last_completed_at: "2026-02-01 00:00:00",
      }),
    ];
    const m = mapQuestCompletionsByInternalName(rows, quests);
    assert.equal(m.size, 0);
  });

  it("keeps the newest row on key collision (rows newest-first)", () => {
    const rows = [
      row({
        quest_id: 10,
        quest_internal_name: "UniqueQuest",
        last_completed_at: "2026-02-01 00:00:00",
      }),
      row({
        quest_id: 10,
        quest_internal_name: "UniqueQuest",
        last_completed_at: "2026-01-01 00:00:00",
      }),
    ];
    const m = mapQuestCompletionsByInternalName(rows, quests);
    assert.equal(
      m.get("UniqueQuest")?.last_completed_at,
      "2026-02-01 00:00:00",
    );
  });

  it("does not let an older name-fallback row overwrite a newer resolved row", () => {
    const rows = [
      row({
        quest_id: 10,
        quest_internal_name: "UniqueQuest",
        last_completed_at: "2026-02-01 00:00:00",
      }),
      row({
        quest_id: 10,
        quest_internal_name: null,
        quest_name: "Unique Quest",
        last_completed_at: "2026-01-01 00:00:00",
      }),
    ];
    const m = mapQuestCompletionsByInternalName(rows, quests);
    assert.equal(
      m.get("UniqueQuest")?.last_completed_at,
      "2026-02-01 00:00:00",
    );
  });
});

describe("isRepeatableQuest / formatReuseTime", () => {
  it("treats hour-only reuse times as repeatable", () => {
    const q = quest({ ReuseTime_Hours: 22 });
    assert.equal(isRepeatableQuest(q), true);
    assert.equal(formatReuseTime(q), "22h");
  });

  it("combines hours and minutes and preserves whole-day labels", () => {
    assert.equal(
      formatReuseTime(quest({ ReuseTime_Hours: 2, ReuseTime_Minutes: 30 })),
      "2h 30m",
    );
    assert.equal(formatReuseTime(quest({ ReuseTime_Days: 1 })), "1 days");
  });

  it("treats zero reuse fields as non-repeatable", () => {
    const q = quest({
      ReuseTime_Days: 0,
      ReuseTime_Hours: 0,
      ReuseTime_Minutes: 0,
    });
    assert.equal(isRepeatableQuest(q), false);
    assert.equal(formatReuseTime(q), null);
  });
});

describe("formatCooldownRemaining", () => {
  const base = Date.UTC(2026, 0, 1, 0, 0, 0);

  it("returns Ready now once the cooldown has elapsed", () => {
    assert.equal(formatCooldownRemaining(new Date(base), base), "Ready now");
    assert.equal(
      formatCooldownRemaining(new Date(base - 1000), base),
      "Ready now",
    );
  });

  it("keeps minutes when days are present", () => {
    const endsAt = new Date(base + (24 * 60 + 2 * 60 + 5) * 60_000);
    assert.equal(formatCooldownRemaining(endsAt, base), "1d 2h 5m");
  });

  it("rounds any positive remainder up to at least one minute", () => {
    assert.equal(formatCooldownRemaining(new Date(base + 1000), base), "1m");
    assert.equal(
      formatCooldownRemaining(new Date(base + 2 * 60 * 60_000), base),
      "2h",
    );
  });
});
