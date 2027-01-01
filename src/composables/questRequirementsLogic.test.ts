/**
 * Pins for quest requirement evaluation, aggregate eligibility classification,
 * sorting, labels, and status presentation.
 * Run: `node --test src/composables/questRequirementsLogic.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import type { QuestInfo, QuestRequirement } from "../types/gameData/quests.ts";
import type { GameStateFavor, GameStateSkill } from "../types/gameState.ts";
import {
  eligibilityClasses,
  eligibilityLabel,
  eligibilitySort,
  evaluateQuestEligibility,
  evaluateRequirement,
  requirementStatusColor,
  requirementStatusIcon,
} from "./questRequirementsLogic.ts";

function skill(over: Partial<GameStateSkill> = {}): GameStateSkill {
  return {
    skill_id: 1,
    skill_name: "Mining",
    level: 10,
    base_level: 8,
    bonus_levels: 2,
    xp: 0,
    tnl: 100,
    max_level: 100,
    last_confirmed_at: "",
    source: "snapshot",
    ...over,
  };
}

function favor(over: Partial<GameStateFavor> = {}): GameStateFavor {
  return {
    npc_key: "NPC_Joe",
    npc_name: "Joe",
    session_delta: 0,
    favor_tier: "Friends",
    last_confirmed_at: "",
    source: "snapshot",
    ...over,
  };
}

function quest(requirements: QuestRequirement[] | undefined): QuestInfo {
  return {
    internal_name: "Q1",
    raw: {
      Name: "Test Quest",
      ...(requirements ? { Requirements: requirements } : {}),
    },
  };
}

const noSkills: Record<string, GameStateSkill> = {};
const noFavor: Record<string, GameStateFavor> = {};

describe("evaluateRequirement", () => {
  it("evaluates MinSkillLevel against the skill's total level", () => {
    const skills = { Mining: skill({ level: 10 }) };
    const met = evaluateRequirement(
      { T: "MinSkillLevel", Skill: "Mining", MinSkillLevel: 10 },
      skills,
      noFavor,
    );
    assert.equal(met.status, "met");
    assert.equal(met.detail, "Mining 10/10");

    const unmet = evaluateRequirement(
      { T: "MinSkillLevel", Skill: "Mining", MinSkillLevel: 12 },
      skills,
      noFavor,
    );
    assert.equal(unmet.status, "unmet");
    assert.equal(unmet.detail, "Mining 10/12");

    const missing = evaluateRequirement(
      { T: "MinSkillLevel", Skill: "Fishing", MinSkillLevel: 1 },
      skills,
      noFavor,
    );
    assert.equal(missing.status, "unmet");
    assert.equal(missing.detail, "Fishing 0/1");
  });

  it("evaluates MinFavorLevel from a favor path, distinguishing unmet from unknown", () => {
    const req: QuestRequirement = {
      T: "MinFavorLevel",
      Npc: "Serbule/NPC_Joe",
      Level: "Friends",
    };
    const met = evaluateRequirement(req, noSkills, {
      NPC_Joe: favor({ favor_tier: "Friends" }),
    });
    assert.equal(met.status, "met");
    assert.equal(met.detail, "Joe: Friends (need Friends)");

    const unmet = evaluateRequirement(req, noSkills, {
      NPC_Joe: favor({ favor_tier: "Comfortable" }),
    });
    assert.equal(unmet.status, "unmet");
    assert.equal(unmet.detail, "Joe: Comfortable (need Friends)");

    const unknown = evaluateRequirement(req, noSkills, noFavor);
    assert.equal(unknown.status, "unknown");
    assert.equal(unknown.detail, "Joe: Unknown (need Friends)");
  });

  it("classifies ActiveCombatSkill presence and leaves other requirement types unknown", () => {
    const active = evaluateRequirement(
      { T: "ActiveCombatSkill", Skill: "Sword" },
      { Sword: skill({ skill_name: "Sword" }) },
      noFavor,
    );
    assert.equal(active.status, "met");
    assert.equal(active.detail, "Active skill: Sword");

    const inactive = evaluateRequirement(
      { T: "ActiveCombatSkill", Skill: "Sword" },
      noSkills,
      noFavor,
    );
    assert.equal(inactive.status, "unknown");
    assert.equal(inactive.detail, "Active skill: Sword");

    assert.deepEqual(
      evaluateRequirement(
        { T: "QuestCompleted", Quest: "Q2" },
        noSkills,
        noFavor,
      ),
      {
        requirement: { T: "QuestCompleted", Quest: "Q2" },
        status: "unknown",
        detail: "Complete quest: Q2",
      },
    );
    assert.equal(
      evaluateRequirement({ T: "MinLevel", Level: 20 }, noSkills, noFavor)
        .detail,
      "Character level 20",
    );
    assert.equal(
      evaluateRequirement({ T: "Race" }, noSkills, noFavor).detail,
      "Race requirement",
    );
    assert.equal(
      evaluateRequirement({ T: "Or" }, noSkills, noFavor).detail,
      "One of several requirements",
    );
    assert.equal(
      evaluateRequirement({ T: "MinSkillLevel" }, noSkills, noFavor).detail,
      "Min Skill Level",
    );
    assert.equal(
      evaluateRequirement({ T: "" }, noSkills, noFavor).detail,
      "Unknown requirement",
    );
  });
});

describe("evaluateQuestEligibility", () => {
  it("returns eligible with no requirements when Requirements is absent/empty", () => {
    assert.deepEqual(
      evaluateQuestEligibility(quest(undefined), noSkills, noFavor),
      {
        eligibility: "eligible",
        requirements: [],
      },
    );
    assert.deepEqual(evaluateQuestEligibility(quest([]), noSkills, noFavor), {
      eligibility: "eligible",
      requirements: [],
    });
  });

  it("classifies all-met, partial, ineligible, and unknown combinations", () => {
    const skills = { Mining: skill({ level: 10 }) };
    const metReq: QuestRequirement = {
      T: "MinSkillLevel",
      Skill: "Mining",
      MinSkillLevel: 5,
    };
    const unmetReq: QuestRequirement = {
      T: "MinSkillLevel",
      Skill: "Mining",
      MinSkillLevel: 20,
    };
    const unknownReq: QuestRequirement = { T: "Race" };

    const allMet = evaluateQuestEligibility(quest([metReq]), skills, noFavor);
    assert.equal(allMet.eligibility, "eligible");
    assert.equal(allMet.requirements.length, 1);

    const metAndUnmet = evaluateQuestEligibility(
      quest([metReq, unmetReq]),
      skills,
      noFavor,
    );
    assert.equal(metAndUnmet.eligibility, "partial");

    const onlyUnmet = evaluateQuestEligibility(
      quest([unmetReq]),
      skills,
      noFavor,
    );
    assert.equal(onlyUnmet.eligibility, "ineligible");

    const onlyUnknown = evaluateQuestEligibility(
      quest([unknownReq]),
      skills,
      noFavor,
    );
    assert.equal(onlyUnknown.eligibility, "unknown");

    const metAndUnknown = evaluateQuestEligibility(
      quest([metReq, unknownReq]),
      skills,
      noFavor,
    );
    assert.equal(metAndUnknown.eligibility, "partial");
  });
});

describe("eligibility presentation helpers", () => {
  it("sorts eligibility from eligible through ineligible", () => {
    const sorted = ["ineligible", "unknown", "partial", "eligible"].sort(
      eligibilitySort as (a: string, b: string) => number,
    );
    assert.deepEqual(sorted, ["eligible", "partial", "unknown", "ineligible"]);
  });

  it("maps eligibility labels and classes", () => {
    assert.equal(eligibilityLabel("eligible"), "Eligible");
    assert.equal(eligibilityLabel("partial"), "Partial");
    assert.equal(eligibilityLabel("unknown"), "Unknown");
    assert.equal(eligibilityLabel("ineligible"), "Not Met");
    assert.equal(
      eligibilityClasses("eligible"),
      "bg-green-400/20 border-green-400/40 text-green-300",
    );
    assert.equal(
      eligibilityClasses("ineligible"),
      "bg-red-400/20 border-red-400/40 text-red-300",
    );
  });

  it("maps requirement status icons and colors", () => {
    assert.equal(requirementStatusIcon("met"), "\u2714");
    assert.equal(requirementStatusIcon("unmet"), "\u2716");
    assert.equal(requirementStatusIcon("unknown"), "?");
    assert.equal(requirementStatusColor("met"), "text-green-400");
    assert.equal(requirementStatusColor("unmet"), "text-red-400");
    assert.equal(requirementStatusColor("unknown"), "text-text-dim");
  });
});
