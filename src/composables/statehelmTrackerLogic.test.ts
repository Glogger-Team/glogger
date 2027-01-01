/**
 * Pins for Statehelm gift tracker math: Eastern week boundaries (incl. DST
 * transitions), DB timestamp normalization, live/export gift merging, skill
 * ranking, and representative/target selection.
 * Run: `node --test src/composables/statehelmTrackerLogic.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import type { NpcInfo } from "../types/gameData/npcs.ts";
import {
  buildGiftBaseline,
  countGiftRowsThisWeek,
  currentWeekStart,
  easternOffsetMinutes,
  followingWeekStart,
  hasGiftTastes,
  isExcludedByFavorTier,
  isStatehelmGiftArea,
  mergeWeeklyGiftCounts,
  npcCombatByKey,
  pickRepresentative,
  rankSkillInternals,
  selectGiftTargets,
  statusesBySkillInternal,
  summarizeGiftedThisWeek,
  toDbStamp,
  weekStartDbStamp,
  type GiftLogEntry,
  type StatehelmNpcStatus,
} from "./statehelmTrackerLogic.ts";

function status(
  opts: {
    key?: string;
    name?: string;
    trains?: string[];
    giftsThisWeek?: number;
    maxGifts?: number;
    giftTracking?: boolean;
    favorTier?: string | null;
  } = {},
): StatehelmNpcStatus {
  return {
    npc: {
      key: opts.key ?? "NPC_A",
      name: opts.name ?? "A",
      trains_skills: opts.trains ?? [],
    } as unknown as NpcInfo,
    giftsThisWeek: opts.giftsThisWeek ?? 0,
    maxGifts: opts.maxGifts ?? 5,
    giftLog: [],
    favorTier: opts.favorTier === undefined ? "Neutral" : opts.favorTier,
    giftTracking: opts.giftTracking ?? true,
  };
}

function gift(npcKey: string, giftedAt: string, favorDelta = 1): GiftLogEntry {
  return {
    npc_key: npcKey,
    npc_name: npcKey,
    gifted_at: giftedAt,
    favor_delta: favorDelta,
  };
}

describe("Eastern week boundaries", () => {
  it("reports EST (-300) in winter and EDT (-240) in summer", () => {
    assert.equal(easternOffsetMinutes(new Date("2026-01-15T12:00:00Z")), -300);
    assert.equal(easternOffsetMinutes(new Date("2026-07-15T12:00:00Z")), -240);
  });

  it("anchors the week to Monday 00:00 Eastern and re-resolves the offset", () => {
    const winter = currentWeekStart(new Date("2026-01-14T15:00:00Z"));
    assert.equal(winter.toISOString(), "2026-01-12T05:00:00.000Z");
    assert.equal(
      followingWeekStart(winter).toISOString(),
      "2026-01-19T05:00:00.000Z",
    );

    // Week containing the spring-forward transition (Sun 2026-03-08): starts
    // Monday EST, ends Monday EDT (167 h).
    const preSpring = currentWeekStart(new Date("2026-03-04T15:00:00Z"));
    assert.equal(preSpring.toISOString(), "2026-03-02T05:00:00.000Z");
    assert.equal(
      followingWeekStart(preSpring).toISOString(),
      "2026-03-09T04:00:00.000Z",
    );
    assert.equal(
      (followingWeekStart(preSpring).getTime() - preSpring.getTime()) / 3600000,
      167,
    );

    // Week containing the fall-back transition (Sun 2026-11-01): starts Monday
    // EDT, ends Monday EST (169 h).
    const preFall = currentWeekStart(new Date("2026-10-28T15:00:00Z"));
    assert.equal(preFall.toISOString(), "2026-10-26T04:00:00.000Z");
    assert.equal(
      followingWeekStart(preFall).toISOString(),
      "2026-11-02T05:00:00.000Z",
    );
    assert.equal(
      (followingWeekStart(preFall).getTime() - preFall.getTime()) / 3600000,
      169,
    );
  });

  it("formats the DB cutoff and normalizes ISO/DB timestamps to the same shape", () => {
    assert.equal(
      weekStartDbStamp(new Date(Date.UTC(2026, 0, 12, 5, 4, 9))),
      "2026-01-12 05:04:09",
    );
    assert.equal(toDbStamp("2026-01-12T05:00:00.000Z"), "2026-01-12 05:00:00");
    assert.equal(toDbStamp("2026-01-12 05:00:00"), "2026-01-12 05:00:00");
    // A same-day ISO row sorts after a DB cutoff once normalized.
    assert.ok(toDbStamp("2026-01-12T04:00:00.000Z") >= "2026-01-12 04:00:00");
    assert.ok(toDbStamp("2026-01-12T03:59:59.000Z") < "2026-01-12 04:00:00");
  });
});

describe("gift aggregation", () => {
  it("groups live rows at/after the cutoff, accepting both stamp shapes", () => {
    const rows = [
      gift("NPC_A", "2026-01-12 05:00:00", 1),
      gift("NPC_A", "2026-01-12T06:30:00.000Z", 2),
      gift("NPC_A", "2026-01-12 04:59:59", 3),
      gift("NPC_B", "2026-01-13T00:00:00Z", 4),
    ];
    const grouped = countGiftRowsThisWeek(rows, "2026-01-12 05:00:00");
    assert.deepEqual(Object.keys(grouped).sort(), ["NPC_A", "NPC_B"]);
    assert.deepEqual(
      grouped.NPC_A.map((r) => r.favor_delta),
      [1, 2],
    );
    assert.deepEqual(
      grouped.NPC_B.map((r) => r.favor_delta),
      [4],
    );
  });

  it("adds post-export live rows to an in-week baseline without double counting the anchor", () => {
    const live = {
      NPC_A: [
        gift("NPC_A", "2026-01-12 04:00:00"), // before anchor (inside baseline)
        gift("NPC_A", "2026-01-13 05:00:00"), // exactly at anchor: strict > excludes it
        gift("NPC_A", "2026-01-13T06:00:00Z"), // after anchor
      ],
      NPC_C: [gift("NPC_C", "2026-01-14 05:00:00")],
    };
    const baseline = {
      anchorDb: "2026-01-13 05:00:00",
      counts: { NPC_A: 2, NPC_B: 3 },
    };
    const merged = mergeWeeklyGiftCounts(live, baseline, "2026-01-12 05:00:00");
    assert.deepEqual(merged, { NPC_A: 3, NPC_B: 3, NPC_C: 1 });
  });

  it("ignores a stale baseline and counts every live row", () => {
    const live = {
      NPC_A: [gift("NPC_A", "2026-01-12 05:00:00")],
    };
    const merged = mergeWeeklyGiftCounts(
      live,
      { anchorDb: "2026-01-05 05:00:00", counts: { NPC_A: 4, NPC_B: 2 } },
      "2026-01-12 05:00:00",
    );
    assert.deepEqual(merged, { NPC_A: 1 });
  });

  it("counts live rows with no baseline", () => {
    const merged = mergeWeeklyGiftCounts(
      { NPC_A: [gift("A", "x"), gift("A", "y")], NPC_Z: [] },
      null,
      "2026-01-12 05:00:00",
    );
    assert.deepEqual(merged, { NPC_A: 2, NPC_Z: 0 });
  });

  it("builds the export baseline from snapshot rows, omitting non-positive counts", () => {
    const baseline = buildGiftBaseline("2026-01-13T05:00:00.000Z", [
      { npc_key: "NPC_A", gifts_this_week: 2 },
      { npc_key: "NPC_B", gifts_this_week: 0 },
      { npc_key: "NPC_C", gifts_this_week: null },
      { npc_key: "NPC_D" },
    ]);
    assert.deepEqual(baseline, {
      anchorDb: "2026-01-13 05:00:00",
      counts: { NPC_A: 2 },
    });
  });
});

describe("Statehelm NPC classification", () => {
  it("matches only the Statehelm city and sewer areas", () => {
    assert.equal(isStatehelmGiftArea("AreaStatehelm"), true);
    assert.equal(isStatehelmGiftArea("AreaStatehelmCaves"), true);
    assert.equal(isStatehelmGiftArea("areaStatehelm"), true);
    assert.equal(isStatehelmGiftArea("AreaSerbule"), false);
    assert.equal(isStatehelmGiftArea("AreaStatehelm "), false);
    assert.equal(isStatehelmGiftArea(null), false);
    assert.equal(isStatehelmGiftArea(undefined), false);
  });

  it("detects gift tastes from either preferences or gift tiers", () => {
    assert.equal(
      hasGiftTastes({ preferences: [1], gift_favor_tiers: [] }),
      true,
    );
    assert.equal(
      hasGiftTastes({ preferences: [], gift_favor_tiers: [1] }),
      true,
    );
    assert.equal(
      hasGiftTastes({ preferences: [], gift_favor_tiers: [] }),
      false,
    );
  });

  it("excludes SoulMates always and LikeFamily unless storage is offered", () => {
    assert.equal(isExcludedByFavorTier("SoulMates", true), true);
    assert.equal(isExcludedByFavorTier("SoulMates", false), true);
    assert.equal(isExcludedByFavorTier("LikeFamily", true), false);
    assert.equal(isExcludedByFavorTier("LikeFamily", false), true);
    assert.equal(isExcludedByFavorTier("Friends", false), false);
    assert.equal(isExcludedByFavorTier(null, false), false);
  });
});

describe("skill-driven target selection", () => {
  it("ranks skills of the requested category by base level and drops unknown IDs", () => {
    const skills = [
      { skill_id: 1, base_level: 10 },
      { skill_id: 2, base_level: 0 },
      { skill_id: 3, base_level: 30 },
      { skill_id: 4, base_level: 20 },
      { skill_id: 99, base_level: 50 },
    ];
    const lookups = {
      combatById: new Map([
        [1, true],
        [2, true],
        [3, true],
        [4, false],
      ]),
      internalById: new Map([
        [1, "Sword"],
        [2, "Shield"],
        [3, "Axe"],
        [4, "Mining"],
      ]),
    };
    assert.deepEqual(rankSkillInternals(skills, true, lookups), [
      "Axe",
      "Sword",
    ]);
    assert.deepEqual(rankSkillInternals(skills, false, lookups), ["Mining"]);
  });

  it("classifies NPCs as combat when any trained skill is combat", () => {
    const statuses = [
      status({ key: "NPC_MIX", trains: ["Sword", "Mining"] }),
      status({ key: "NPC_CIV", trains: ["Mining"] }),
    ];
    const combat = npcCombatByKey(
      statuses,
      new Map([
        ["Sword", { combat: true }],
        ["Mining", { combat: false }],
      ]),
    );
    assert.equal(combat.get("NPC_MIX"), true);
    assert.equal(combat.get("NPC_CIV"), false);
  });

  it("groups statuses by trained skill internal name", () => {
    const a = status({ key: "NPC_A", trains: ["Sword", "Mining"] });
    const b = status({ key: "NPC_B", trains: ["Mining"] });
    const bySkill = statusesBySkillInternal([a, b]);
    assert.deepEqual(
      bySkill.get("Sword")!.map((s) => s.npc.key),
      ["NPC_A"],
    );
    assert.deepEqual(
      bySkill.get("Mining")!.map((s) => s.npc.key),
      ["NPC_A", "NPC_B"],
    );
  });

  it("picks the highest-favor eligible representative, tie-breaking by name", () => {
    const mix = status({ key: "NPC_MIX", trains: ["Sword"] });
    const maxed = status({
      key: "NPC_MAX",
      name: "Maxed",
      giftTracking: true,
      giftsThisWeek: 5,
      favorTier: "SoulMates",
    });
    const excluded = status({
      key: "NPC_EXCL",
      name: "Excluded",
      favorTier: "SoulMates",
    });
    const noData = status({
      key: "NPC_NODATA",
      name: "NoData",
      giftTracking: false,
      favorTier: "SoulMates",
    });
    const b = status({
      key: "NPC_B",
      name: "Zed",
      favorTier: "Friends",
      trains: ["Sword"],
    });
    const a = status({
      key: "NPC_A",
      name: "Ann",
      favorTier: "Friends",
      trains: ["Sword"],
    });
    const npcIsCombat = new Map([
      ["NPC_MIX", true],
      ["NPC_MAX", true],
      ["NPC_EXCL", true],
      ["NPC_NODATA", true],
      ["NPC_A", true],
      ["NPC_B", true],
    ]);
    const candidates = [mix, maxed, excluded, noData, b, a];
    const picked = pickRepresentative(
      candidates,
      true,
      npcIsCombat,
      (s) => s.favorTier === "SoulMates",
    );
    assert.equal(picked?.npc.key, "NPC_A");

    // Category mismatch yields null.
    assert.equal(
      pickRepresentative(candidates, false, npcIsCombat, () => false),
      null,
    );
    // Missing status list yields null.
    assert.equal(
      pickRepresentative(undefined, true, npcIsCombat, () => false),
      null,
    );
  });

  it("builds combat targets equipped-first, dedupes skill/NPC, and backfills maxed NPCs", () => {
    const swordNpc = status({
      key: "NPC_SWORD",
      name: "Sword Teacher",
      trains: ["Sword"],
      favorTier: "Friends",
      giftsThisWeek: 5, // maxed: should fall off
    });
    const axeNpc = status({
      key: "NPC_AXE",
      name: "Axe Teacher",
      trains: ["Axe"],
      favorTier: "Friends",
    });
    const sharedNpc = status({
      key: "NPC_SHARED",
      name: "Magic Teacher",
      trains: ["Magic", "Arcane"],
      favorTier: "CloseFriends",
    });
    const lightningNpc = status({
      key: "NPC_LIGHTNING",
      name: "Lightning Teacher",
      trains: ["Lightning"],
      favorTier: "Friends",
    });
    const fireNpc = status({
      key: "NPC_FIRE",
      name: "Fire Teacher",
      trains: ["Fire"],
      favorTier: "Friends",
    });
    const bySkill = statusesBySkillInternal([
      swordNpc,
      axeNpc,
      sharedNpc,
      lightningNpc,
      fireNpc,
    ]);
    const npcIsCombat = new Map([
      ["NPC_SWORD", true],
      ["NPC_AXE", true],
      ["NPC_SHARED", true],
      ["NPC_LIGHTNING", true],
      ["NPC_FIRE", true],
    ]);
    const targets = selectGiftTargets({
      equipped: ["Sword", "Axe", "Sword"],
      // Magic outranks the equipped skills here; equipped-first ordering must
      // still process Sword/Axe before it. Arcane shares NPC_SHARED with Magic
      // (NPC dedupe), and Fire is eligible but truncated by the slot cap.
      ranked: ["Magic", "Sword", "Axe", "Arcane", "Lightning", "Fire"],
      cap: 3,
      wantCombat: true,
      statusesBySkill: bySkill,
      npcIsCombat,
      isExcluded: () => false,
      displaySkillByInternal: new Map([
        ["Sword", "Sword Skill"],
        ["Axe", "Axe Skill"],
        ["Magic", "Magic Skill"],
        ["Arcane", "Arcane Skill"],
        ["Lightning", "Lightning Skill"],
        ["Fire", "Fire Skill"],
      ]),
    });

    assert.deepEqual(
      targets.map((t) => ({
        key: t.npc.key,
        skill: t.drivingSkill,
        equipped: t.equipped,
      })),
      [
        { key: "NPC_AXE", skill: "Axe Skill", equipped: true },
        { key: "NPC_SHARED", skill: "Magic Skill", equipped: false },
        { key: "NPC_LIGHTNING", skill: "Lightning Skill", equipped: false },
      ],
    );
  });

  it("marks non-combat targets unequipped and falls back to the internal skill name", () => {
    const miner = status({
      key: "NPC_MINER",
      name: "Miner",
      trains: ["Mining"],
    });
    const targets = selectGiftTargets({
      equipped: [],
      ranked: ["Mining"],
      cap: 2,
      wantCombat: false,
      statusesBySkill: statusesBySkillInternal([miner]),
      npcIsCombat: new Map([["NPC_MINER", false]]),
      isExcluded: () => false,
      displaySkillByInternal: new Map(),
    });
    assert.equal(targets.length, 1);
    assert.equal(targets[0].drivingSkill, "Mining");
    assert.equal(targets[0].equipped, false);
  });
});

describe("summarizeGiftedThisWeek", () => {
  it("sorts gift recipients by count descending then name and drops zero-gift NPCs", () => {
    const rows = summarizeGiftedThisWeek([
      status({ key: "NPC_A", name: "Zed", giftsThisWeek: 2 }),
      status({ key: "NPC_B", name: "Ann", giftsThisWeek: 2 }),
      status({ key: "NPC_C", name: "Bob", giftsThisWeek: 4 }),
      status({ key: "NPC_D", name: "Zero", giftsThisWeek: 0 }),
    ]);
    assert.deepEqual(rows, [
      { name: "Bob", gifts: 4, max: 5 },
      { name: "Ann", gifts: 2, max: 5 },
      { name: "Zed", gifts: 2, max: 5 },
    ]);
  });
});
