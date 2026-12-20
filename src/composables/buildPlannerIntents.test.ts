/**
 * Pure intent-builder pins. Run via `mise run test:frontend-helpers`
 * (node --test, no runner dependency — Node strips types natively).
 */
// @ts-ignore: no @types/node on purpose (see src/composables/useZoneKeys.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
// @ts-ignore: no @types/node on purpose
import { readFileSync } from "node:fs";
import {
  addCpRecipeIntent,
  addModIntent,
  applyEquippedGearIntent,
  blockedWriteDetail,
  candidateSkillPairLabel,
  characterIdentityMatches,
  catalogModIntent,
  changeModTierIntent,
  clearAbilitySlotIntent,
  clearBarIntent,
  clearSlotItemIntent,
  defaultTierIdForLevel,
  describeWriteError,
  equippedGearApplyOutcome,
  fullIntent,
  gearFingerprint,
  intentRejectionMessage,
  isCommittedOutcome,
  newValidationErrors,
  nextWriteError,
  nextWriteErrorAfterSelection,
  noticeBelongsToConfirmedBuild,
  outstandingRememberedSkips,
  rememberedCandidateIndex,
  resolveIdentityOutcome,
  shouldLatchSyntheticSkip,
  supersedeFailedOutcome,
  removeAbilityIntent,
  removeCpRecipeIntent,
  removeModIntent,
  setAbilityIntent,
  setSlotItemIntent,
  updatePresetFieldsIntent,
  updateSlotPropsIntent,
  validatePresetInput,
  withAugmentChoice,
  writeErrorOwnsCall,
  writeFailureMessage,
  type PresetAggregate,
  type WriteErrorState,
  type WriteOutcome,
} from "./buildPlannerIntents.ts";
import {
  computeSlotConstraints,
  getSlotCraftingPoints,
  getSlotModCapacity,
  getSlotRecipeCpUsed,
  isGenericModDisplaySkill,
  isGenericModSkill,
  powerFitsSlot,
  type EquippedCandidate,
  type EquippedGearMod,
  type SavePresetFullInput,
  type SlotTsysPower,
} from "../types/buildPlanner.ts";

function aggregate(): PresetAggregate {
  return {
    preset: {
      id: 1,
      character_id: "Alice@Dreva",
      name: "Build",
      skill_primary: "Fire",
      skill_secondary: null,
      target_level: 90,
      target_rarity: "Epic",
      notes: null,
      created_at: "",
      updated_at: "",
    },
    mods: [
      {
        id: 10,
        preset_id: 1,
        equip_slot: "Chest",
        power_name: "KeepMe",
        tier: 3,
        is_augment: false,
        sort_order: 0,
      },
    ],
    slot_items: [
      {
        preset_id: 1,
        equip_slot: "Head",
        item_id: 7,
        item_name: "Existing",
        slot_level: 90,
        slot_rarity: "Epic",
        is_crafted: false,
        is_masterwork: false,
        slot_skill_primary: null,
        slot_skill_secondary: null,
      },
      {
        preset_id: 1,
        equip_slot: "Chest",
        item_id: 9,
        item_name: "Cuirass",
        slot_level: 90,
        slot_rarity: "Epic",
        is_crafted: false,
        is_masterwork: false,
        slot_skill_primary: null,
        slot_skill_secondary: null,
      },
    ],
    abilities: [
      {
        id: 20,
        preset_id: 1,
        bar: "primary",
        slot_position: 0,
        ability_id: 5,
        ability_name: "Old",
      },
    ],
    cp_recipes: [],
  };
}

describe("full intent assembly", () => {
  it("carries the whole aggregate and the owning character", () => {
    const intent = fullIntent(aggregate(), "Alice@Dreva");
    assert.equal(intent.character_id, "Alice@Dreva");
    assert.equal(intent.name, "Build");
    assert.equal(intent.mods.length, 1);
    assert.equal(intent.slot_items.length, 2);
    assert.equal(intent.abilities.length, 1);
    assert.equal(intent.cp_recipes.length, 0);
  });
});

describe("mod intents", () => {
  it("adds a mod with the next sort order and keeps other slots", () => {
    const state = aggregate();
    const intent = addModIntent(
      state,
      "Alice@Dreva",
      "Chest",
      { internal_name: "Blaze", key: "blaze" } as never,
      false,
      "id_4",
      4,
    );
    assert.ok(intent);
    const saved = intent!;
    assert.equal(saved.mods.length, 2);
    assert.deepEqual(saved.mods[1], {
      equip_slot: "Chest",
      power_name: "Blaze",
      tier: 4,
      is_augment: false,
      sort_order: 1,
    });
    assert.equal(state.mods.length, 1, "input is not mutated");
  });

  it("refuses a duplicate power or a full slot", () => {
    const state = aggregate();
    assert.equal(
      addModIntent(
        state,
        "Alice@Dreva",
        "Chest",
        { internal_name: "KeepMe", key: "keep" } as never,
        false,
        undefined,
        4,
      ),
      null,
    );
    assert.equal(
      addModIntent(
        state,
        "Alice@Dreva",
        "Chest",
        { internal_name: "Other", key: "other" } as never,
        false,
        undefined,
        1,
      ),
      null,
    );
  });

  it("re-derives skill constraints and augment replacement at run time", () => {
    const char = "Alice@Dreva";
    // Skill cap: three Fire regulars already claim the Epic per-skill cap;
    // a fourth Fire add (second rapid click queued behind the first) must
    // be refused at run time, not persisted past the cap.
    const capped = aggregate();
    capped.mods = [1, 2, 3].map((n) => ({
      id: 10 + n,
      preset_id: 1,
      equip_slot: "Chest",
      power_name: `Fire${n}`,
      tier: 3,
      is_augment: false,
      sort_order: n - 1,
    }));
    const powers = [
      ...[1, 2, 3].map(
        (n) =>
          ({ internal_name: `Fire${n}`, key: `f${n}`, skill: "Fire" }) as never,
      ),
      { internal_name: "Fire4", key: "f4", skill: "Fire" } as never,
    ];
    assert.equal(
      addModIntent(
        capped,
        char,
        "Chest",
        powers[3],
        false,
        undefined,
        4,
        "Epic",
        powers,
      ),
      null,
    );
    // Augment replace at run time: an augment queued behind another augment
    // replaces it (last click wins) instead of being silently dropped.
    const withAug = aggregate();
    withAug.mods.push({
      id: 11,
      preset_id: 1,
      equip_slot: "Chest",
      power_name: "OldAug",
      tier: 2,
      is_augment: true,
      sort_order: 1,
    });
    const replaced = addModIntent(
      withAug,
      char,
      "Chest",
      { internal_name: "NewAug", key: "na" } as never,
      true,
      undefined,
      4,
      "Epic",
      [],
    );
    assert.ok(replaced);
    assert.deepEqual(replaced!.mods.map((m) => m.power_name).sort(), [
      "KeepMe",
      "NewAug",
    ]);
  });

  it("caps the added power's own skill, not any-skill growability", () => {
    const char = "Alice@Dreva";
    // Legendary (5 slots): 3 Fire (at the per-skill cap) + 1 Ice. Ice can
    // still grow, so the aggregate canAddSkillMod is true — but a fourth
    // Fire mod has no valid config and must be refused by both builders.
    const state = aggregate();
    state.mods = [
      ...[1, 2, 3].map((n) => ({
        id: 10 + n,
        preset_id: 1,
        equip_slot: "Chest",
        power_name: `Fire${n}`,
        tier: 3,
        is_augment: false,
        sort_order: n - 1,
      })),
      {
        id: 14,
        preset_id: 1,
        equip_slot: "Chest",
        power_name: "Ice1",
        tier: 3,
        is_augment: false,
        sort_order: 3,
      },
    ];
    const powers = [
      ...[1, 2, 3].map(
        (n) =>
          ({ internal_name: `Fire${n}`, key: `f${n}`, skill: "Fire" }) as never,
      ),
      { internal_name: "Fire4", key: "f4", skill: "Fire" } as never,
      { internal_name: "Ice1", key: "i1", skill: "Ice" } as never,
      { internal_name: "Ice2", key: "i2", skill: "Ice" } as never,
    ];
    assert.equal(
      addModIntent(
        state,
        char,
        "Chest",
        powers[3],
        false,
        undefined,
        5,
        "Legendary",
        powers,
      ),
      null,
    );
    assert.deepEqual(
      catalogModIntent(state, char, "Chest", powers[3], powers, "Legendary", 5),
      { reason: "no-room" },
    );
    // The growable skill itself still adds fine through both builders.
    assert.ok(
      addModIntent(
        state,
        char,
        "Chest",
        powers[5],
        false,
        undefined,
        5,
        "Legendary",
        powers,
      ),
    );
    assert.ok(
      "input" in
        catalogModIntent(
          state,
          char,
          "Chest",
          powers[5],
          powers,
          "Legendary",
          5,
        ),
    );
  });

  it("removes only the targeted mod and changes a tier in place", () => {
    const state = aggregate();
    assert.equal(
      removeModIntent(state, "Alice@Dreva", state.mods[0])!.mods.length,
      0,
    );
    const changed = changeModTierIntent(
      state,
      "Alice@Dreva",
      state.mods[0],
      "id_5",
    );
    assert.ok(changed);
    assert.equal(changed!.mods[0].tier, 5);
    assert.equal(changed!.mods[0].power_name, "KeepMe");
  });
});

describe("slot item intents", () => {
  it("replaces one slot and clears it without touching the other", () => {
    const state = aggregate();
    const replaced = setSlotItemIntent(state, "Alice@Dreva", {
      equip_slot: "Head",
      item_id: 42,
      item_name: "Helm",
      slot_level: 95,
      slot_rarity: "Legendary",
      is_crafted: true,
      is_masterwork: false,
      slot_skill_primary: "Fire",
      slot_skill_secondary: null,
    });
    assert.equal(replaced.slot_items.length, 2);
    assert.equal(
      replaced.slot_items.find((s) => s.equip_slot === "Head")?.item_id,
      42,
    );
    const cleared = clearSlotItemIntent(state, "Alice@Dreva", "Head");
    assert.equal(cleared.slot_items.length, 1);
    assert.equal(cleared.slot_items[0].equip_slot, "Chest");
  });

  it("creates a placeholder when props are set on an empty slot", () => {
    const state = aggregate();
    const intent = updateSlotPropsIntent(state, "Alice@Dreva", "Ring", {
      slot_level: 80,
    });
    const ring = intent.slot_items.find((s) => s.equip_slot === "Ring");
    assert.equal(ring?.item_id, 0);
    assert.equal(ring?.slot_level, 80);
    assert.equal(ring?.slot_rarity, "Epic");
    assert.equal(intent.slot_items.length, 3);
  });

  it("preserves the item id when props change on an existing slot", () => {
    const state = aggregate();
    const intent = updateSlotPropsIntent(state, "Alice@Dreva", "Head", {
      is_masterwork: true,
    });
    const head = intent.slot_items.find((s) => s.equip_slot === "Head");
    assert.equal(head?.item_id, 7);
    assert.equal(head?.is_masterwork, true);
  });

  it("clears the base item with its augment and CP recipes while keeping regular mods and other slots", () => {
    const state = aggregate();
    state.mods = [
      {
        id: 10,
        preset_id: 1,
        equip_slot: "Chest",
        power_name: "KeepMe",
        tier: 3,
        is_augment: false,
        sort_order: 0,
      },
      {
        id: 11,
        preset_id: 1,
        equip_slot: "Head",
        power_name: "HeadRegular",
        tier: 3,
        is_augment: false,
        sort_order: 0,
      },
      {
        id: 12,
        preset_id: 1,
        equip_slot: "Head",
        power_name: "HeadAugment",
        tier: 3,
        is_augment: true,
        sort_order: 1,
      },
    ];
    state.cp_recipes = [
      {
        id: 1,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 5,
        recipe_name: "HeadFree",
        cp_cost: 0,
        effect_type: "crafting_enhancement",
        effect_key: "head_free",
        sort_order: 0,
      },
      {
        id: 2,
        preset_id: 1,
        equip_slot: "Chest",
        recipe_id: 6,
        recipe_name: "ChestPatch",
        cp_cost: 10,
        effect_type: "crafting_enhancement",
        effect_key: "chest_patch",
        sort_order: 0,
      },
    ];

    const cleared = clearSlotItemIntent(state, "Alice@Dreva", "Head");

    const issues = validatePresetInput(cleared, {});
    assert.deepEqual(
      issues.filter((i) => i.severity === "reject"),
      [],
    );
    assert.equal(
      issues.some((i) => i.code === "cp-over-budget" && i.amount === 100),
      false,
    );
    assert.deepEqual(
      cleared.slot_items.map((s) => s.equip_slot),
      ["Chest"],
    );
    assert.deepEqual(
      cleared.mods.map(
        (m) => `${m.equip_slot}:${m.power_name}:${m.is_augment}`,
      ),
      ["Chest:KeepMe:false", "Head:HeadRegular:false"],
    );
    assert.deepEqual(
      cleared.cp_recipes.map((r) => `${r.equip_slot}:${r.recipe_id}`),
      ["Chest:6"],
    );
  });

  it("clears a masterwork Head augment and positive-cost CP recipe without a rejection", () => {
    const state = aggregate();
    const head = state.slot_items.find((s) => s.equip_slot === "Head")!;
    head.is_masterwork = true;
    head.slot_rarity = "Legendary";
    state.mods = [
      {
        id: 10,
        preset_id: 1,
        equip_slot: "Chest",
        power_name: "KeepMe",
        tier: 3,
        is_augment: false,
        sort_order: 0,
      },
      {
        id: 12,
        preset_id: 1,
        equip_slot: "Head",
        power_name: "HeadAugment",
        tier: 3,
        is_augment: true,
        sort_order: 1,
      },
    ];
    state.cp_recipes = [
      {
        id: 1,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 5,
        recipe_name: "HeadInfusion",
        cp_cost: 50,
        effect_type: "shamanic_infusion",
        effect_key: "head_infusion",
        sort_order: 0,
      },
      {
        id: 2,
        preset_id: 1,
        equip_slot: "Chest",
        recipe_id: 6,
        recipe_name: "ChestPatch",
        cp_cost: 10,
        effect_type: "crafting_enhancement",
        effect_key: "chest_patch",
        sort_order: 0,
      },
    ];

    const before = validatePresetInput(fullIntent(state, "Alice@Dreva"), {});
    assert.deepEqual(
      before.filter((i) => i.severity === "reject"),
      [],
    );

    const cleared = clearSlotItemIntent(state, "Alice@Dreva", "Head");

    assert.deepEqual(
      cleared.mods.map((m) => `${m.equip_slot}:${m.power_name}`),
      ["Chest:KeepMe"],
    );
    assert.deepEqual(
      cleared.cp_recipes.map((r) => `${r.equip_slot}:${r.recipe_id}`),
      ["Chest:6"],
    );
    assert.deepEqual(
      validatePresetInput(cleared, {}).filter((i) => i.severity === "reject"),
      [],
    );
  });
});

describe("ability intents", () => {
  it("replaces a position and de-duplicates the same ability on one bar", () => {
    const state = aggregate();
    state.abilities.push({
      id: 21,
      preset_id: 1,
      bar: "primary",
      slot_position: 1,
      ability_id: 5,
      ability_name: "Old",
    });
    const intent = setAbilityIntent(
      state,
      "Alice@Dreva",
      "primary",
      0,
      5,
      "New",
    );
    assert.equal(intent.abilities.length, 1);
    assert.equal(intent.abilities[0].slot_position, 0);
    assert.equal(intent.abilities[0].ability_name, "New");
  });

  it("clears a whole bar without touching another", () => {
    const state = aggregate();
    state.abilities.push({
      id: 21,
      preset_id: 1,
      bar: "secondary",
      slot_position: 0,
      ability_id: 6,
      ability_name: "Other",
    });
    const intent = clearBarIntent(state, "Alice@Dreva", "primary");
    assert.equal(intent.abilities.length, 1);
    assert.equal(intent.abilities[0].bar, "secondary");
  });
});

describe("picker apply intent", () => {
  it("keeps untouched slots and their mods while replacing chosen ones", () => {
    const state = aggregate();
    const intent = applyEquippedGearIntent(state, "Alice@Dreva", [
      {
        equip_slot: "Head",
        item: {
          item_id: 42,
          item_name: "NewHelm",
          slot_level: 95,
          slot_rarity: "Epic",
          is_crafted: false,
          is_worn: false,
          is_attuned: false,
          mods: [{ power_name: "Blaze", tier: 4, is_augment: false }],
          augment_uncertain: false,
          augment_ambiguous: false,
        },
      },
    ]);
    assert.equal(intent.mods.length, 2);
    assert.equal(intent.mods[0].power_name, "KeepMe", "Chest mod preserved");
    assert.equal(intent.mods[1].power_name, "Blaze");
    assert.equal(intent.slot_items.length, 2);
    assert.equal(
      intent.slot_items.find((s) => s.equip_slot === "Chest")?.item_id,
      9,
      "Chest item preserved",
    );
    assert.equal(
      intent.slot_items.find((s) => s.equip_slot === "Head")?.item_id,
      42,
    );
  });
});

describe("remaining pure builder coverage", () => {
  it("keeps Endurance out of the Generic display bucket while treating it as generic filler", () => {
    assert.equal(isGenericModSkill("Endurance"), true);
    assert.equal(isGenericModSkill("  any skill "), true);
    assert.equal(isGenericModSkill("anyskill"), true);
    assert.equal(isGenericModSkill(" unknown "), true);
    assert.equal(isGenericModDisplaySkill("  Endurance "), false);
    assert.equal(isGenericModDisplaySkill("Endurance"), false);
    assert.equal(isGenericModDisplaySkill(null), true);
    assert.equal(isGenericModDisplaySkill(""), true);
    assert.equal(isGenericModDisplaySkill("AnySkill"), true);
    assert.equal(isGenericModDisplaySkill("Unknown"), true);
    assert.equal(isGenericModDisplaySkill("Fire"), false);
  });

  it("catalog add enforces duplicate/capacity and keeps skill constraints", () => {
    const state = aggregate();
    const powers = [
      { internal_name: "KeepMe", key: "keep", skill: "Fire" } as never,
      { internal_name: "New", key: "new", skill: "Fire" } as never,
    ];
    assert.deepEqual(
      catalogModIntent(
        state,
        "Alice@Dreva",
        "Chest",
        powers[0],
        powers,
        "Epic",
        4,
      ),
      { reason: "duplicate" },
    );
    const ok = catalogModIntent(
      state,
      "Alice@Dreva",
      "Chest",
      powers[1],
      powers,
      "Epic",
      4,
    );
    assert.ok("input" in ok);
    assert.equal((ok as { input: { mods: unknown[] } }).input.mods.length, 2);
    // Full: the slot already holds maxMods regular mods.
    assert.deepEqual(
      catalogModIntent(
        state,
        "Alice@Dreva",
        "Chest",
        powers[1],
        powers,
        "Epic",
        1,
      ),
      { reason: "full" },
    );
    // No-room: three Fire mods already claim the per-skill cap (3) at Epic,
    // so a fourth Fire mod has no valid config even below maxMods.
    const capped = aggregate();
    capped.mods = [1, 2, 3].map((n) => ({
      id: 10 + n,
      preset_id: 1,
      equip_slot: "Chest",
      power_name: `Fire${n}`,
      tier: 3,
      is_augment: false,
      sort_order: n - 1,
    }));
    const cappedPowers = [
      ...[1, 2, 3].map(
        (n) =>
          ({ internal_name: `Fire${n}`, key: `f${n}`, skill: "Fire" }) as never,
      ),
      { internal_name: "Fire4", key: "f4", skill: "Fire" } as never,
    ];
    assert.deepEqual(
      catalogModIntent(
        capped,
        "Alice@Dreva",
        "Chest",
        cappedPowers[3],
        cappedPowers,
        "Epic",
        4,
      ),
      { reason: "no-room" },
    );
  });

  it("enforces Belt 1-slot capacity and Waist eligibility in mod intents", () => {
    const char = "Alice@Dreva";
    const beltSlotItem = {
      preset_id: 1,
      equip_slot: "Belt",
      item_id: 1,
      item_name: "Belt",
      slot_level: 90,
      slot_rarity: "Uncommon",
      is_crafted: false,
      is_masterwork: false,
      slot_skill_primary: null,
      slot_skill_secondary: null,
    };
    const state = aggregate();
    state.slot_items.push({ ...beltSlotItem });
    const waist = {
      internal_name: "WaistGenericBelt",
      key: "wg",
      skill: null,
      slots: ["Waist"],
    } as never;
    const waistSkill = {
      internal_name: "WaistFireBelt",
      key: "wf",
      skill: "Fire",
      slots: ["Belt"],
    } as never;
    const nonWaist = {
      internal_name: "HeadBelt",
      key: "hb",
      skill: "Fire",
      slots: ["Head"],
    } as never;
    const lookup = (name: string) =>
      name === "WaistFireBelt" || name === "HeadBelt"
        ? "Fire"
        : name.startsWith("Waist")
          ? null
          : undefined;

    // Belt capacity is 1 even when the caller passes the global rarity cap (3).
    const added = addModIntent(
      state,
      char,
      "Belt",
      waist,
      false,
      undefined,
      3,
      "Uncommon",
      [],
      { skillForPower: lookup },
    );
    assert.ok(added);
    assert.equal(added!.mods.filter((m) => m.equip_slot === "Belt").length, 1);
    assert.ok(
      addModIntent(
        state,
        char,
        "Belt",
        waistSkill,
        false,
        undefined,
        3,
        "Uncommon",
        [],
        { skillForPower: lookup },
      ),
    );
    assert.equal(
      addModIntent(
        state,
        char,
        "Belt",
        nonWaist,
        false,
        undefined,
        3,
        "Uncommon",
        [],
        { skillForPower: lookup },
      ),
      null,
    );
    assert.equal(
      addModIntent(
        state,
        char,
        "Belt",
        waist,
        true,
        undefined,
        3,
        "Uncommon",
        [],
        { skillForPower: lookup },
      ),
      null,
    );
    assert.deepEqual(
      catalogModIntent(state, char, "Belt", nonWaist, [], "Uncommon", 3, {
        skillForPower: lookup,
      }),
      { reason: "not-eligible" },
    );
    assert.ok(
      "input" in
        catalogModIntent(state, char, "Belt", waistSkill, [], "Uncommon", 3, {
          skillForPower: lookup,
        }),
    );

    // One Waist mod fills the Uncommon Belt.
    state.mods.push({
      id: 99,
      preset_id: 1,
      equip_slot: "Belt",
      power_name: "WaistGenericBelt",
      tier: null,
      is_augment: false,
      sort_order: 0,
    });
    assert.equal(
      addModIntent(
        state,
        char,
        "Belt",
        waistSkill,
        false,
        undefined,
        3,
        "Uncommon",
        [],
        { skillForPower: lookup },
      ),
      null,
    );
    assert.deepEqual(
      catalogModIntent(state, char, "Belt", waistSkill, [], "Uncommon", 3, {
        skillForPower: lookup,
      }),
      { reason: "full" },
    );

    // Common Belt has zero mod capacity.
    const common = aggregate();
    common.slot_items.push({ ...beltSlotItem, slot_rarity: "Common" });
    assert.equal(
      addModIntent(
        common,
        char,
        "Belt",
        waist,
        false,
        undefined,
        3,
        "Common",
        [],
        { skillForPower: lookup },
      ),
      null,
    );
    assert.deepEqual(
      catalogModIntent(common, char, "Belt", waist, [], "Common", 3, {
        skillForPower: lookup,
      }),
      { reason: "full" },
    );
  });

  it("rejects Belt CP recipes at every cost and tolerates legacy rows", () => {
    const char = "Alice@Dreva";
    const beltItem = {
      preset_id: 1,
      equip_slot: "Belt",
      item_id: 1,
      item_name: "Belt",
      slot_level: 90,
      slot_rarity: "Uncommon",
      is_crafted: false,
      is_masterwork: false,
      slot_skill_primary: null,
      slot_skill_secondary: null,
    };
    const beltRecipe = {
      id: 1,
      preset_id: 1,
      equip_slot: "Belt",
      recipe_id: 7,
      recipe_name: "R7",
      cp_cost: 0,
      effect_type: "crafting_enhancement",
      effect_key: "k7",
      sort_order: 0,
    };

    const belt = aggregate();
    assert.equal(
      addCpRecipeIntent(belt, char, "Belt", {
        recipe_id: 7,
        recipe_name: "R7",
        cp_cost: 0,
        effect_type: "crafting_enhancement",
        effect_key: "k7",
      }),
      null,
    );

    const legacy = aggregate();
    legacy.slot_items.push({ ...beltItem });
    legacy.cp_recipes = [{ ...beltRecipe }];
    const previous = validatePresetInput(fullIntent(legacy, char), {});
    assert.ok(
      previous.some(
        (i) =>
          i.code === "cp-recipe-on-belt" &&
          i.severity === "reject" &&
          i.slot === "Belt" &&
          i.subject === "7:0",
      ),
    );

    assert.equal(
      newValidationErrors(
        previous,
        validatePresetInput(fullIntent(legacy, char), {}),
      ).length,
      0,
    );

    const removed = aggregate();
    removed.slot_items.push({ ...beltItem });
    assert.equal(
      newValidationErrors(
        previous,
        validatePresetInput(fullIntent(removed, char), {}),
      ).length,
      0,
    );

    const worsened = aggregate();
    worsened.slot_items.push({ ...beltItem });
    worsened.cp_recipes = [
      { ...beltRecipe },
      { ...beltRecipe, id: 2, recipe_id: 8, sort_order: 1 },
    ];
    const newErrors = newValidationErrors(
      previous,
      validatePresetInput(fullIntent(worsened, char), {}),
    );
    assert.equal(newErrors.length, 1);
    assert.equal(newErrors[0].code, "cp-recipe-on-belt");
    assert.equal(newErrors[0].subject, "8:1");
  });

  it("derives slot-specific constraints for Belt and Head overrides", () => {
    const empty = new Map<string, number>();
    const baseUncommon = computeSlotConstraints("Uncommon", empty, 0);
    assert.equal(baseUncommon.emptySlots, 3);

    const beltUncommon = computeSlotConstraints("Uncommon", empty, 0, "Belt");
    assert.equal(beltUncommon.emptySlots, 1);
    assert.deepEqual(beltUncommon.validConfigs, [
      [1, 0, 0],
      [0, 0, 1],
    ]);
    assert.equal(beltUncommon.canAddGeneric, true);
    assert.equal(beltUncommon.canAddNewSkill, true);

    const beltGenericFilled = computeSlotConstraints(
      "Uncommon",
      empty,
      1,
      "Belt",
    );
    assert.equal(beltGenericFilled.emptySlots, 0);
    assert.deepEqual(beltGenericFilled.validConfigs, [[0, 0, 1]]);
    assert.equal(beltGenericFilled.canAddGeneric, false);

    const beltSkillFilled = computeSlotConstraints(
      "Uncommon",
      new Map([["Fire", 1]]),
      0,
      "Belt",
    );
    assert.deepEqual(beltSkillFilled.validConfigs, [[1, 0, 0]]);

    const beltCommon = computeSlotConstraints("Common", empty, 0, "Belt");
    assert.equal(beltCommon.emptySlots, 0);
    assert.deepEqual(beltCommon.validConfigs, []);
    assert.equal(beltCommon.canAddGeneric, false);
    assert.equal(beltCommon.canAddSkillMod, false);

    const headUncommon = computeSlotConstraints("Uncommon", empty, 0, "Head");
    assert.equal(headUncommon.emptySlots, 3);
    assert.deepEqual(headUncommon.validConfigs, baseUncommon.validConfigs);
  });

  it("clears one ability slot, removes an ability, and clears a whole bar", () => {
    const state = aggregate();
    state.abilities.push({
      id: 21,
      preset_id: 1,
      bar: "secondary",
      slot_position: 0,
      ability_id: 6,
      ability_name: "Other",
    });
    assert.equal(
      clearAbilitySlotIntent(state, "Alice@Dreva", "primary", 0).abilities
        .length,
      1,
    );
    assert.equal(
      removeAbilityIntent(state, "Alice@Dreva", state.abilities[0])!.abilities
        .length,
      1,
    );
    assert.equal(
      clearBarIntent(state, "Alice@Dreva", "primary").abilities.length,
      1,
    );
  });

  it("adds and removes CP recipes with collision-free sort order and budget/type gates", () => {
    const state = aggregate();
    state.cp_recipes = [
      {
        id: 3,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 10,
        recipe_name: "R1",
        cp_cost: 1,
        effect_type: "shamanic_infusion",
        effect_key: "a",
        sort_order: 2,
      },
    ];
    const added = addCpRecipeIntent(state, "Alice@Dreva", "Head", {
      recipe_id: 11,
      recipe_name: "R2",
      cp_cost: 2,
      effect_type: "crafting_enhancement",
      effect_key: "b",
    });
    assert.ok(added);
    assert.equal(added!.cp_recipes[1].sort_order, 3);
    // A second shamanic infusion on one slot is refused.
    assert.equal(
      addCpRecipeIntent(state, "Alice@Dreva", "Head", {
        recipe_id: 12,
        recipe_name: "R3",
        cp_cost: 2,
        effect_type: "shamanic_infusion",
        effect_key: "c",
      }),
      null,
    );
    // Over-budget CP adds are refused at run time (Head Epic dropped = 100 CP).
    assert.equal(
      addCpRecipeIntent(state, "Alice@Dreva", "Head", {
        recipe_id: 13,
        recipe_name: "R4",
        cp_cost: 100,
        effect_type: "crafting_enhancement",
        effect_key: "d",
      }),
      null,
    );
    const removed = removeCpRecipeIntent(
      state,
      "Alice@Dreva",
      state.cp_recipes[0],
    );
    assert.equal(removed!.cp_recipes.length, 0);
  });

  it("updates only the requested base fields", () => {
    const state = aggregate();
    const intent = updatePresetFieldsIntent(state, "Alice@Dreva", {
      target_level: 100,
    });
    assert.equal(intent.target_level, 100);
    assert.equal(intent.name, "Build");
    assert.equal(intent.skill_primary, "Fire");
  });

  it("changes a mod tier by value when the projection row was replaced", () => {
    const state = aggregate();
    // A queued tier change runs after a predecessor write replaced every
    // child object; the natural key (slot + power) must still match.
    const changed = changeModTierIntent(
      state,
      "Alice@Dreva",
      { ...state.mods[0] },
      "id_5",
    );
    assert.ok(changed);
    assert.equal(changed!.mods[0].tier, 5);
    // A target that no longer exists must not commit an unchanged aggregate.
    assert.equal(
      changeModTierIntent(
        state,
        "Alice@Dreva",
        { ...state.mods[0], power_name: "Gone" },
        "id_5",
      ),
      null,
    );
  });

  it("removes by value after replacement, and refuses absent targets", () => {
    const state = aggregate();
    state.cp_recipes = [
      {
        id: 3,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 10,
        recipe_name: "R1",
        cp_cost: 1,
        effect_type: "shamanic_infusion",
        effect_key: "a",
        sort_order: 0,
      },
    ];
    // Value-equal clones (the object identity a queued write sees after a
    // predecessor applyFull) must still remove their rows.
    assert.equal(
      removeModIntent(state, "Alice@Dreva", { ...state.mods[0] })!.mods.length,
      0,
    );
    assert.equal(
      removeAbilityIntent(state, "Alice@Dreva", { ...state.abilities[0] })!
        .abilities.length,
      0,
    );
    assert.equal(
      removeCpRecipeIntent(state, "Alice@Dreva", { ...state.cp_recipes[0] })!
        .cp_recipes.length,
      0,
    );
    // Absent natural keys refuse instead of committing an unchanged
    // aggregate with an updated_at bump.
    assert.equal(
      removeModIntent(state, "Alice@Dreva", {
        ...state.mods[0],
        power_name: "Gone",
      }),
      null,
    );
    assert.equal(
      removeAbilityIntent(state, "Alice@Dreva", {
        ...state.abilities[0],
        slot_position: 9,
      }),
      null,
    );
    assert.equal(
      removeCpRecipeIntent(state, "Alice@Dreva", {
        ...state.cp_recipes[0],
        recipe_id: 999,
      }),
      null,
    );
  });

  it("shared validator rejects invalid writes, warns on oddities, and tolerates repairs", () => {
    const generic = { skillForPower: () => null };
    const baseInput = () => fullIntent(aggregate(), "Alice@Dreva");

    const duplicate = baseInput();
    duplicate.mods.push({ ...duplicate.mods[0] });
    const duplicateIssues = validatePresetInput(duplicate, generic);
    assert.ok(
      duplicateIssues.some(
        (i) => i.code === "duplicate-mod" && i.severity === "reject",
      ),
    );

    const dupCp = baseInput();
    dupCp.cp_recipes = [
      {
        equip_slot: "Head",
        recipe_id: 1,
        recipe_name: "R",
        cp_cost: 1,
        effect_type: "crafting_enhancement",
        effect_key: "k",
        sort_order: 0,
      },
      {
        equip_slot: "Head",
        recipe_id: 1,
        recipe_name: "R",
        cp_cost: 1,
        effect_type: "crafting_enhancement",
        effect_key: "k",
        sort_order: 0,
      },
    ];
    assert.ok(
      validatePresetInput(dupCp, generic).some(
        (i) => i.code === "duplicate-cp-recipe",
      ),
    );

    const dupAbility = baseInput();
    dupAbility.abilities.push({ ...dupAbility.abilities[0] });
    assert.ok(
      validatePresetInput(dupAbility, generic).some(
        (i) => i.code === "duplicate-ability",
      ),
    );

    const overBudget = baseInput();
    overBudget.cp_recipes = [
      {
        equip_slot: "Head",
        recipe_id: 2,
        recipe_name: "Big",
        cp_cost: 150,
        effect_type: "crafting_enhancement",
        effect_key: "k",
        sort_order: 0,
      },
    ];
    assert.ok(
      validatePresetInput(overBudget, generic).some(
        (i) => i.code === "cp-over-budget" && i.amount === 50,
      ),
    );

    // Flagged-picker style over-capacity shape on Epic is a warning, not a reject.
    const overCapacity = baseInput();
    overCapacity.mods = [1, 2, 3, 4, 5].map((n) => ({
      equip_slot: "Chest",
      power_name: `G${n}`,
      tier: null,
      is_augment: false,
      sort_order: n,
    }));
    const overCapacityIssues = validatePresetInput(overCapacity, generic);
    assert.ok(
      overCapacityIssues.some(
        (i) => i.code === "mod-capacity-exceeded" && i.severity === "warn",
      ),
    );
    assert.equal(
      overCapacityIssues.filter((i) => i.severity === "reject").length,
      0,
    );

    // A pre-existing rejection can be repaired (amount decreases) but not worsened.
    const prevIssues = validatePresetInput(overBudget, generic);
    const repaired = baseInput();
    repaired.cp_recipes = [{ ...overBudget.cp_recipes[0], cp_cost: 140 }];
    assert.equal(
      newValidationErrors(prevIssues, validatePresetInput(repaired, generic))
        .length,
      0,
    );
    const worsened = baseInput();
    worsened.cp_recipes = [{ ...overBudget.cp_recipes[0], cp_cost: 160 }];
    assert.ok(
      newValidationErrors(
        prevIssues,
        validatePresetInput(worsened, generic),
      ).some((i) => i.code === "cp-over-budget"),
    );
  });

  it("uses the first duplicate slot row for budget and rarity precedence", () => {
    const input = fullIntent(aggregate(), "Alice@Dreva");
    input.slot_items = [
      {
        equip_slot: "Head",
        item_id: 1,
        item_name: "Head item",
        slot_level: 90,
        slot_rarity: "Common",
        is_crafted: false,
        is_masterwork: false,
        slot_skill_primary: null,
        slot_skill_secondary: null,
      },
      {
        equip_slot: "Head",
        item_id: 2,
        item_name: "Head item",
        slot_level: 90,
        slot_rarity: "Legendary",
        is_crafted: true,
        is_masterwork: false,
        slot_skill_primary: null,
        slot_skill_secondary: null,
      },
    ];
    input.mods = [
      {
        equip_slot: "Head",
        power_name: "Generic",
        tier: null,
        is_augment: false,
        sort_order: 0,
      },
    ];
    input.cp_recipes = [
      {
        equip_slot: "Head",
        recipe_id: 1,
        recipe_name: "R",
        cp_cost: 110,
        effect_type: "crafting_enhancement",
        effect_key: "k",
        sort_order: 0,
      },
    ];
    const issues = validatePresetInput(input, { skillForPower: () => null });
    assert.ok(
      issues.some(
        (i) =>
          i.code === "duplicate-slot-item" &&
          i.severity === "reject" &&
          i.amount === 2,
      ),
    );
    const capacity = issues.find((i) => i.code === "mod-capacity-exceeded");
    assert.equal(capacity?.severity, "warn");
    assert.equal(capacity?.amount, 1);
    const overBudget = issues.find((i) => i.code === "cp-over-budget");
    assert.equal(overBudget?.severity, "reject");
    assert.equal(overBudget?.amount, 10);
  });

  it("treats a placeholder slot item as a 0 CP budget", () => {
    const placeholder = aggregate();
    const head = placeholder.slot_items.find((s) => s.equip_slot === "Head")!;
    head.item_id = 0;
    assert.equal(getSlotCraftingPoints(head), 0);

    const input = fullIntent(placeholder, "Alice@Dreva");
    input.cp_recipes = [
      {
        equip_slot: "Head",
        recipe_id: 1,
        recipe_name: "R",
        cp_cost: 1,
        effect_type: "crafting_enhancement",
        effect_key: "k",
        sort_order: 0,
      },
    ];
    const cpIssues = validatePresetInput(input, {}).filter(
      (i) => i.code === "cp-over-budget",
    );
    assert.equal(cpIssues.length, 1);
    assert.equal(cpIssues[0].amount, 1);

    assert.equal(
      addCpRecipeIntent(placeholder, "Alice@Dreva", "Head", {
        recipe_id: 2,
        recipe_name: "R2",
        cp_cost: 1,
        effect_type: "crafting_enhancement",
        effect_key: "k2",
      }),
      null,
    );
    const augment = { internal_name: "Aug", key: "aug", skill: null } as never;
    assert.equal(
      addModIntent(
        placeholder,
        "Alice@Dreva",
        "Head",
        augment,
        true,
        undefined,
        4,
        "Epic",
        [],
        { skillForPower: () => null },
      ),
      null,
    );
  });

  it("compares CP over-budget by overage so lowering the budget rejects", () => {
    const legacy = aggregate();
    legacy.slot_items.find((s) => s.equip_slot === "Head")!.is_crafted = true;
    legacy.cp_recipes = [
      {
        id: 1,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 1,
        recipe_name: "R1",
        cp_cost: 130,
        effect_type: "crafting_enhancement",
        effect_key: "k",
        sort_order: 0,
      },
    ];
    const previous = validatePresetInput(fullIntent(legacy, "Alice@Dreva"), {});
    const previousOver = previous.find((i) => i.code === "cp-over-budget");
    assert.equal(previousOver?.amount, 10);

    const lowered = aggregate();
    lowered.cp_recipes = [{ ...legacy.cp_recipes[0] }];
    assert.ok(
      newValidationErrors(
        previous,
        validatePresetInput(fullIntent(lowered, "Alice@Dreva"), {}),
      ).some((i) => i.code === "cp-over-budget"),
    );

    const cleared = aggregate();
    cleared.slot_items.find((s) => s.equip_slot === "Head")!.item_id = 0;
    cleared.cp_recipes = [{ ...legacy.cp_recipes[0] }];
    assert.ok(
      newValidationErrors(
        previous,
        validatePresetInput(fullIntent(cleared, "Alice@Dreva"), {}),
      ).some((i) => i.code === "cp-over-budget"),
    );
  });

  it("identifies negative CP rows and magnitude in legacy tolerance", () => {
    const legacy = aggregate();
    legacy.cp_recipes = [
      {
        id: 1,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 1,
        recipe_name: "Neg",
        cp_cost: -1,
        effect_type: "crafting_enhancement",
        effect_key: "k",
        sort_order: 0,
      },
    ];
    const previous = validatePresetInput(fullIntent(legacy, "Alice@Dreva"), {});
    const previousNeg = previous.find((i) => i.code === "negative-cp-cost");
    assert.equal(previousNeg?.subject, "1:0");
    assert.equal(previousNeg?.amount, 1);

    const worsened = aggregate();
    worsened.cp_recipes = [
      {
        id: 1,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 1,
        recipe_name: "Neg",
        cp_cost: -1000,
        effect_type: "crafting_enhancement",
        effect_key: "k",
        sort_order: 0,
      },
      {
        id: 2,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 2,
        recipe_name: "Pos",
        cp_cost: 1000,
        effect_type: "crafting_enhancement",
        effect_key: "k2",
        sort_order: 1,
      },
    ];
    assert.ok(
      newValidationErrors(
        previous,
        validatePresetInput(fullIntent(worsened, "Alice@Dreva"), {}),
      ).some((i) => i.code === "negative-cp-cost" && i.amount === 1000),
    );

    const newRow = aggregate();
    newRow.cp_recipes = [
      { ...legacy.cp_recipes[0] },
      {
        id: 2,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 1,
        recipe_name: "Neg2",
        cp_cost: -1000,
        effect_type: "crafting_enhancement",
        effect_key: "k2",
        sort_order: 1,
      },
      {
        id: 3,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 2,
        recipe_name: "Pos",
        cp_cost: 1000,
        effect_type: "crafting_enhancement",
        effect_key: "k3",
        sort_order: 2,
      },
    ];
    assert.ok(
      newValidationErrors(
        previous,
        validatePresetInput(fullIntent(newRow, "Alice@Dreva"), {}),
      ).some((i) => i.code === "negative-cp-cost" && i.subject === "1:1"),
    );
  });

  it("does not credit negative CP rows toward slot budget", () => {
    const legacy = aggregate();
    legacy.cp_recipes = [
      {
        id: 1,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 1,
        recipe_name: "Neg",
        cp_cost: -50,
        effect_type: "crafting_enhancement",
        effect_key: "k",
        sort_order: 0,
      },
    ];
    const previous = validatePresetInput(fullIntent(legacy, "Alice@Dreva"), {});
    assert.equal(getSlotRecipeCpUsed(legacy.cp_recipes, "Head"), 0);

    assert.equal(
      addCpRecipeIntent(legacy, "Alice@Dreva", "Head", {
        recipe_id: 2,
        recipe_name: "Big",
        cp_cost: 150,
        effect_type: "crafting_enhancement",
        effect_key: "k2",
      }),
      null,
    );

    const overspent = aggregate();
    overspent.cp_recipes = [
      { ...legacy.cp_recipes[0] },
      {
        id: 2,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 2,
        recipe_name: "A",
        cp_cost: 100,
        effect_type: "crafting_enhancement",
        effect_key: "a",
        sort_order: 1,
      },
      {
        id: 3,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 3,
        recipe_name: "B",
        cp_cost: 50,
        effect_type: "crafting_enhancement",
        effect_key: "b",
        sort_order: 2,
      },
    ];
    const errors = newValidationErrors(
      previous,
      validatePresetInput(fullIntent(overspent, "Alice@Dreva"), {}),
    );
    assert.ok(
      errors.some((i) => i.code === "cp-over-budget" && i.amount === 50),
    );

    const withSpend = aggregate();
    withSpend.cp_recipes = [
      { ...legacy.cp_recipes[0] },
      {
        id: 2,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 2,
        recipe_name: "A",
        cp_cost: 40,
        effect_type: "crafting_enhancement",
        effect_key: "a",
        sort_order: 1,
      },
    ];
    assert.equal(
      addModIntent(
        withSpend,
        "Alice@Dreva",
        "Head",
        { internal_name: "Aug", key: "aug", skill: null } as never,
        true,
        undefined,
        4,
        "Epic",
        [],
        { skillForPower: () => null },
      ),
      null,
    );
  });

  it("identifies ability rows in out-of-range legacy tolerance", () => {
    const legacy = aggregate();
    legacy.abilities = [
      {
        id: 1,
        preset_id: 1,
        bar: "primary",
        slot_position: 9,
        ability_id: 1,
        ability_name: "Legacy",
      },
    ];
    const previous = validatePresetInput(fullIntent(legacy, "Alice@Dreva"), {});
    const previousRange = previous.find((i) => i.code === "ability-slot-range");
    assert.equal(previousRange?.subject, "primary\u00009\u00001");

    const preserved = validatePresetInput(
      fullIntent(legacy, "Alice@Dreva"),
      {},
    );
    assert.equal(newValidationErrors(previous, preserved).length, 0);

    const moved = aggregate();
    moved.abilities = [
      {
        id: 1,
        preset_id: 1,
        bar: "primary",
        slot_position: 10,
        ability_id: 1,
        ability_name: "Legacy",
      },
    ];
    assert.ok(
      newValidationErrors(
        previous,
        validatePresetInput(fullIntent(moved, "Alice@Dreva"), {}),
      ).some((i) => i.code === "ability-slot-range"),
    );

    const changedId = aggregate();
    changedId.abilities = [
      {
        id: 1,
        preset_id: 1,
        bar: "primary",
        slot_position: 9,
        ability_id: 2,
        ability_name: "Other",
      },
    ];
    assert.ok(
      newValidationErrors(
        previous,
        validatePresetInput(fullIntent(changedId, "Alice@Dreva"), {}),
      ).some((i) => i.code === "ability-slot-range"),
    );
  });

  it("consumes one previous reject per current occurrence", () => {
    const legacy = aggregate();
    legacy.abilities = [
      {
        id: 1,
        preset_id: 1,
        bar: "bogus",
        slot_position: 0,
        ability_id: 1,
        ability_name: "Legacy",
      } as never,
    ];
    const previous = validatePresetInput(fullIntent(legacy, "Alice@Dreva"), {});
    assert.equal(previous.filter((i) => i.code === "unknown-bar").length, 1);
    assert.equal(
      newValidationErrors(
        previous,
        validatePresetInput(fullIntent(legacy, "Alice@Dreva"), {}),
      ).length,
      0,
    );

    const twoRows = aggregate();
    twoRows.abilities = [
      { ...legacy.abilities[0] },
      {
        id: 2,
        preset_id: 1,
        bar: "bogus",
        slot_position: 1,
        ability_id: 2,
        ability_name: "Extra",
      } as never,
    ];
    const errors = newValidationErrors(
      previous,
      validatePresetInput(fullIntent(twoRows, "Alice@Dreva"), {}),
    );
    assert.equal(errors.length, 1);
    assert.equal(errors[0].code, "unknown-bar");
  });

  it("resolves skills from the CDN lookup and enforces Belt/CP gates", () => {
    const state = aggregate();
    state.mods = [1, 2, 3].map((n) => ({
      id: 10 + n,
      preset_id: 1,
      equip_slot: "Chest",
      power_name: `Fire${n}`,
      tier: 3,
      is_augment: false,
      sort_order: n - 1,
    }));
    const lookup = (name: string) =>
      name.startsWith("Fire") ? "Fire" : undefined;
    const fire4 = {
      internal_name: "Fire4",
      key: "fire4",
      skill: "Fire",
    } as never;
    assert.equal(
      addModIntent(
        state,
        "Alice@Dreva",
        "Chest",
        fire4,
        false,
        undefined,
        4,
        "Epic",
        [],
        { skillForPower: lookup },
      ),
      null,
    );
    assert.deepEqual(
      catalogModIntent(state, "Alice@Dreva", "Chest", fire4, [], "Epic", 4, {
        skillForPower: lookup,
      }),
      { reason: "no-room" },
    );
    state.mods.push({
      id: 19,
      preset_id: 1,
      equip_slot: "Chest",
      power_name: "Fire4",
      tier: 3,
      is_augment: false,
      sort_order: 3,
    });
    const issues = validatePresetInput(fullIntent(state, "Alice@Dreva"), {
      skillForPower: lookup,
    });
    assert.ok(
      issues.some(
        (i) => i.code === "skill-cap-exceeded" && i.subject === "Fire",
      ),
    );
    assert.ok(
      validatePresetInput(fullIntent(aggregate(), "Alice@Dreva"), {}).some(
        (i) => i.code === "unknown-power-skill" && i.severity === "warn",
      ),
    );

    // Slot-specific capacity helper: Belt Common 0 / Uncommon 1, while other
    // slots keep the global rarity distribution (Uncommon stays 3).
    assert.equal(getSlotModCapacity("Belt", "Common"), 0);
    assert.equal(getSlotModCapacity("Belt", "Uncommon"), 1);
    assert.equal(getSlotModCapacity("Head", "Uncommon"), 3);
    assert.equal(powerFitsSlot("Belt", ["Waist"]), true);
    assert.equal(powerFitsSlot("Belt", ["Belt"]), true);
    assert.equal(powerFitsSlot("Belt", ["Head"]), false);
    assert.equal(powerFitsSlot("Head", ["Head"]), true);

    const beltSlotItem = {
      preset_id: 1,
      equip_slot: "Belt",
      item_id: 1,
      item_name: "Belt",
      slot_level: 90,
      slot_rarity: "Uncommon",
      is_crafted: false,
      is_masterwork: false,
      slot_skill_primary: null,
      slot_skill_secondary: null,
    };
    const beltSlots = (name: string) =>
      name.startsWith("Waist") ? ["Waist"] : ["Head"];
    const beltSkills = (name: string) =>
      name === "WaistFireBelt" || name === "HeadBelt"
        ? "Fire"
        : name.startsWith("WaistUnknown")
          ? "Unknown"
          : null;
    const beltContext = {
      skillForPower: beltSkills,
      slotsForPower: beltSlots,
    };

    // Multiple Unknown-skill Waist powers stay generic (no skill-cap reject).
    const unknownBelt = aggregate();
    unknownBelt.slot_items.push({ ...beltSlotItem });
    unknownBelt.mods = [1, 2, 3, 4].map((n) => ({
      id: 50 + n,
      preset_id: 1,
      equip_slot: "Belt",
      power_name: n === 1 ? "WaistUnknownBelt" : `WaistUnknown${n}Belt`,
      tier: null,
      is_augment: false,
      sort_order: n - 1,
    }));
    const unknownIssues = validatePresetInput(
      fullIntent(unknownBelt, "Alice@Dreva"),
      beltContext,
    );
    assert.ok(
      unknownIssues.some(
        (i) =>
          i.code === "mod-capacity-exceeded" &&
          i.severity === "warn" &&
          i.amount === 4,
      ),
    );
    assert.equal(
      unknownIssues.filter((i) => i.severity === "reject").length,
      0,
    );

    // Unresolved legacy Belt powers warn instead of rejecting.
    const unresolvedBelt = aggregate();
    unresolvedBelt.slot_items.push({ ...beltSlotItem });
    unresolvedBelt.mods = [
      {
        id: 60,
        preset_id: 1,
        equip_slot: "Belt",
        power_name: "MysteryLegacyBelt",
        tier: null,
        is_augment: false,
        sort_order: 0,
      },
    ];
    const unresolvedIssues = validatePresetInput(
      fullIntent(unresolvedBelt, "Alice@Dreva"),
      { skillForPower: () => undefined },
    );
    assert.ok(
      unresolvedIssues.some(
        (i) =>
          i.code === "unknown-power-skill" &&
          i.severity === "warn" &&
          i.slot === "Belt" &&
          i.subject === "MysteryLegacyBelt",
      ),
    );
    assert.equal(
      unresolvedIssues.filter((i) => i.severity === "reject").length,
      0,
    );
    const belt = aggregate();
    belt.slot_items.push({ ...beltSlotItem });
    assert.equal(
      validatePresetInput(fullIntent(belt, "Alice@Dreva"), beltContext).filter(
        (i) => i.severity === "reject",
      ).length,
      0,
    );
    belt.mods.push({
      id: 21,
      preset_id: 1,
      equip_slot: "Belt",
      power_name: "WaistGenericBelt",
      tier: null,
      is_augment: false,
      sort_order: 0,
    });
    assert.equal(
      validatePresetInput(fullIntent(belt, "Alice@Dreva"), beltContext).filter(
        (i) => i.severity !== "warn",
      ).length,
      0,
    );
    belt.mods.push({
      id: 22,
      preset_id: 1,
      equip_slot: "Belt",
      power_name: "WaistGeneric2Belt",
      tier: null,
      is_augment: false,
      sort_order: 1,
    });
    const twoMods = validatePresetInput(
      fullIntent(belt, "Alice@Dreva"),
      beltContext,
    );
    assert.ok(
      twoMods.some(
        (i) =>
          i.code === "mod-capacity-exceeded" &&
          i.severity === "warn" &&
          i.slot === "Belt" &&
          i.amount === 2,
      ),
    );
    assert.ok(twoMods.every((i) => i.code === "mod-capacity-exceeded"));
    assert.equal(twoMods.filter((i) => i.severity === "reject").length, 0);

    // Waist slot membership is the authority: Waist skill-specific and
    // Unknown-skill powers pass; non-Waist powers reject by slot, not skill.
    for (const [power, expectedReject] of [
      ["WaistFireBelt", false],
      ["WaistUnknownBelt", false],
      ["HeadBelt", true],
    ] as const) {
      const state = aggregate();
      state.slot_items.push({ ...beltSlotItem });
      state.mods = [
        {
          id: 23,
          preset_id: 1,
          equip_slot: "Belt",
          power_name: power,
          tier: null,
          is_augment: false,
          sort_order: 0,
        },
      ];
      const issues = validatePresetInput(
        fullIntent(state, "Alice@Dreva"),
        beltContext,
      );
      assert.equal(
        issues.some((i) => i.code === "belt-non-waist-mod"),
        expectedReject,
        power,
      );
      assert.equal(
        issues.filter((i) => i.severity === "reject").length,
        expectedReject ? 1 : 0,
      );
    }

    // Common Belt has zero mod capacity.
    const commonBelt = aggregate();
    commonBelt.slot_items.push({ ...beltSlotItem, slot_rarity: "Common" });
    commonBelt.mods = [
      {
        id: 24,
        preset_id: 1,
        equip_slot: "Belt",
        power_name: "WaistGenericBelt",
        tier: null,
        is_augment: false,
        sort_order: 0,
      },
    ];
    const commonIssues = validatePresetInput(
      fullIntent(commonBelt, "Alice@Dreva"),
      beltContext,
    );
    assert.ok(
      commonIssues.some(
        (i) =>
          i.code === "mod-capacity-exceeded" &&
          i.severity === "warn" &&
          i.amount === 1,
      ),
    );

    belt.mods.push({
      id: 30,
      preset_id: 1,
      equip_slot: "Belt",
      power_name: "Aug",
      tier: null,
      is_augment: true,
      sort_order: 4,
    });
    assert.ok(
      validatePresetInput(fullIntent(belt, "Alice@Dreva"), beltContext).some(
        (i) => i.code === "augment-on-belt",
      ),
    );

    const augmentState = aggregate();
    augmentState.cp_recipes = [
      {
        id: 1,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 10,
        recipe_name: "R",
        cp_cost: 10,
        effect_type: "crafting_enhancement",
        effect_key: "k",
        sort_order: 0,
      },
    ];
    const aug = { internal_name: "Aug", key: "aug", skill: null } as never;
    assert.equal(
      addModIntent(
        augmentState,
        "Alice@Dreva",
        "Head",
        aug,
        true,
        undefined,
        4,
        "Epic",
        [],
        { skillForPower: () => null },
      ),
      null,
    );
    assert.ok(
      addModIntent(
        aggregate(),
        "Alice@Dreva",
        "Head",
        aug,
        true,
        undefined,
        4,
        "Epic",
        [],
        { skillForPower: () => null },
      ),
    );
  });

  it("re-derives catalog tiers at run time and clears picker CP recipes", () => {
    const tiers = [
      {
        tier_id: "id_1",
        min_level: 1,
        max_level: 10,
        min_rarity: null,
        skill_level_prereq: null,
        effects: [],
        icon_id: null,
      },
      {
        tier_id: "id_2",
        min_level: 20,
        max_level: 30,
        min_rarity: null,
        skill_level_prereq: null,
        effects: [],
        icon_id: null,
      },
    ];
    assert.equal(defaultTierIdForLevel(tiers as never, 5), "id_1");
    assert.equal(defaultTierIdForLevel(tiers as never, 25), "id_2");
    assert.equal(defaultTierIdForLevel(tiers as never, 0), "id_1");
    const power = {
      internal_name: "T",
      key: "t",
      skill: null,
      tier_id: "id_1",
      available_tiers: tiers,
    } as never;
    const high = catalogModIntent(
      aggregate(),
      "Alice@Dreva",
      "Head",
      power,
      [],
      "Epic",
      4,
      { slotLevel: 25, skillForPower: () => null },
    );
    if ("reason" in high) throw new Error(high.reason);
    assert.equal(high.input.mods.find((m) => m.equip_slot === "Head")?.tier, 2);
    const low = catalogModIntent(
      aggregate(),
      "Alice@Dreva",
      "Head",
      power,
      [],
      "Epic",
      4,
      { slotLevel: 5, skillForPower: () => null },
    );
    if ("reason" in low) throw new Error(low.reason);
    assert.equal(low.input.mods.find((m) => m.equip_slot === "Head")?.tier, 1);

    const state = aggregate();
    state.cp_recipes = [
      {
        id: 1,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 10,
        recipe_name: "HeadR",
        cp_cost: 10,
        effect_type: "crafting_enhancement",
        effect_key: "h",
        sort_order: 0,
      },
      {
        id: 2,
        preset_id: 1,
        equip_slot: "Chest",
        recipe_id: 11,
        recipe_name: "ChestR",
        cp_cost: 10,
        effect_type: "crafting_enhancement",
        effect_key: "c",
        sort_order: 0,
      },
    ];
    const applied = applyEquippedGearIntent(state, "Alice@Dreva", [
      {
        equip_slot: "Head",
        item: {
          item_id: 42,
          item_name: "NewHelm",
          slot_level: 60,
          slot_rarity: "Rare",
          is_crafted: false,
          is_worn: false,
          is_attuned: false,
          mods: [{ power_name: "Blaze", tier: 4, is_augment: false }],
          augment_uncertain: true,
          augment_ambiguous: false,
        },
      },
    ]);
    assert.deepEqual(
      applied.cp_recipes.map((r) => r.equip_slot),
      ["Chest"],
    );
  });

  it("targets the exact row when natural-key siblings collide", () => {
    const state = aggregate();
    // Regular + augment rows with the same power (picker/import producers
    // insert verbatim, no dedupe): the reference must win over key order,
    // and the value key must include is_augment.
    state.mods.push({
      id: 11,
      preset_id: 1,
      equip_slot: "Chest",
      power_name: "KeepMe",
      tier: 2,
      is_augment: true,
      sort_order: 1,
    });
    const augment = state.mods[1];
    const removedAug = removeModIntent(state, "Alice@Dreva", augment)!;
    assert.equal(removedAug.mods.length, 1);
    assert.equal(removedAug.mods[0].is_augment, false);
    const removedAugClone = removeModIntent(state, "Alice@Dreva", {
      ...augment,
      id: 999,
    })!;
    assert.equal(removedAugClone.mods.length, 1);
    assert.equal(removedAugClone.mods[0].is_augment, false);
    const tiered = changeModTierIntent(state, "Alice@Dreva", augment, "id_7")!;
    assert.equal(tiered.mods.find((m) => m.is_augment)?.tier, 7);
    assert.equal(
      tiered.mods.find((m) => !m.is_augment)?.tier,
      3,
      "regular row untouched",
    );
    // Ability collision: same bar+position, different ability — the
    // reference (and the ability_id-bearing clone) must target its own row.
    state.abilities.push({
      id: 22,
      preset_id: 1,
      bar: "primary",
      slot_position: 0,
      ability_id: 9,
      ability_name: "Twin",
    });
    const removedTwin = removeAbilityIntent(
      state,
      "Alice@Dreva",
      state.abilities[1],
    )!;
    assert.equal(removedTwin.abilities.length, 1);
    assert.equal(removedTwin.abilities[0].ability_name, "Old");
    const removedTwinClone = removeAbilityIntent(state, "Alice@Dreva", {
      ...state.abilities[1],
      id: 999,
    })!;
    assert.equal(removedTwinClone.abilities[0].ability_name, "Old");
    // CP-recipe collision: two rows sharing slot+recipe+sort_order (only
    // reachable via a crafted import). The reference must target its own
    // row; a value clone falls back to the first key match.
    state.cp_recipes = [
      {
        id: 31,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 77,
        recipe_name: "Dup",
        cp_cost: 1,
        effect_type: "first",
        effect_key: "a",
        sort_order: 0,
      },
      {
        id: 32,
        preset_id: 1,
        equip_slot: "Head",
        recipe_id: 77,
        recipe_name: "Dup",
        cp_cost: 2,
        effect_type: "second",
        effect_key: "b",
        sort_order: 0,
      },
    ];
    const removedSecond = removeCpRecipeIntent(
      state,
      "Alice@Dreva",
      state.cp_recipes[1],
    )!;
    assert.equal(removedSecond.cp_recipes.length, 1);
    assert.equal(removedSecond.cp_recipes[0].effect_type, "first");
    const removedClone = removeCpRecipeIntent(state, "Alice@Dreva", {
      ...state.cp_recipes[1],
      id: 999,
    })!;
    assert.equal(removedClone.cp_recipes.length, 1);
    assert.equal(
      removedClone.cp_recipes[0].effect_type,
      "second",
      "value clone takes the first natural-key match",
    );
  });
});

describe("write outcome/error surface helpers", () => {
  const context = (
    outcome: WriteOutcome,
    overrides: Partial<Parameters<typeof nextWriteError>[1]> = {},
  ) => ({
    outcome,
    presetId: 1,
    characterId: "Alice@Dreva",
    seq: 2,
    activePresetId: 1,
    activeCharacterId: "Alice@Dreva",
    ...overrides,
  });

  it("formats failure and rejection messages", () => {
    assert.equal(writeFailureMessage("add mod"), "Could not add mod.");
    assert.equal(
      writeFailureMessage("add mod", " slot is full "),
      "Could not add mod: slot is full",
    );
    assert.equal(
      intentRejectionMessage("add mod", "duplicate"),
      "Could not add mod: it is already applied there",
    );
    assert.equal(
      intentRejectionMessage("add mod", "full"),
      "Could not add mod: that slot is full",
    );
    assert.equal(
      intentRejectionMessage("add mod", "no-room"),
      "Could not add mod: there is no room for that skill or type at this rarity",
    );
    assert.equal(
      intentRejectionMessage("add mod"),
      "Could not add mod: the change is not allowed in the current build state",
    );
    assert.equal(describeWriteError(new Error("backend down")), "backend down");
    assert.equal(describeWriteError("raw failure"), "raw failure");
    assert.equal(describeWriteError(42), "42");
  });

  it("sets current-preset failures and clears on a committed write", () => {
    const failure = nextWriteError(
      null,
      context({ status: "failed", message: "Could not add mod: full" }),
    );
    assert.deepEqual(failure, {
      message: "Could not add mod: full",
      presetId: 1,
      characterId: "Alice@Dreva",
      seq: 2,
    });
    assert.equal(
      nextWriteError(failure, context({ status: "committed" })),
      null,
    );
  });

  it("records character-scoped preset-list failures without hiding build write errors", () => {
    const listFailure = nextWriteError(
      null,
      context(
        {
          status: "failed",
          message: "Could not refresh preset list: backend down",
        },
        { presetId: null, activePresetId: null },
      ),
    );
    assert.deepEqual(listFailure, {
      message: "Could not refresh preset list: backend down",
      presetId: null,
      characterId: "Alice@Dreva",
      seq: 2,
    });
    // A stale character cannot record a list failure.
    assert.equal(
      nextWriteError(
        null,
        context(
          { status: "failed", message: "stale list failure" },
          {
            presetId: null,
            activePresetId: null,
            activeCharacterId: "Bob@Dreva",
          },
        ),
      ),
      null,
    );
    // A successful list refresh clears only its own null-preset banner.
    assert.equal(
      nextWriteError(
        listFailure,
        context(
          { status: "committed" },
          { presetId: null, activePresetId: null, seq: 3 },
        ),
      ),
      null,
    );
    // A build write failure supersedes the list banner and keeps its preset id.
    const writeFailure = nextWriteError(
      listFailure,
      context(
        { status: "failed", message: "Could not add mod: full" },
        { seq: 3 },
      ),
    );
    assert.deepEqual(writeFailure, {
      message: "Could not add mod: full",
      presetId: 1,
      characterId: "Alice@Dreva",
      seq: 3,
    });
    // A stale build write cannot overwrite the list failure.
    assert.equal(
      nextWriteError(
        listFailure,
        context(
          { status: "failed", message: "stale write" },
          { presetId: 2, activePresetId: 3, seq: 3 },
        ),
      ),
      listFailure,
    );
  });

  it("preserves a null-preset list failure across preset selection", () => {
    const listFailure: WriteErrorState = {
      message: "Could not refresh preset list: backend down",
      presetId: null,
      characterId: "Alice@Dreva",
      seq: 2,
    };
    const writeFailure: WriteErrorState = {
      message: "Could not add mod: full",
      presetId: 1,
      characterId: "Alice@Dreva",
      seq: 2,
    };
    // Auto-select after a failed list reload must not silence the list error.
    assert.equal(nextWriteErrorAfterSelection(listFailure), listFailure);
    // A preset switch still clears a build write error from the old view.
    assert.equal(nextWriteErrorAfterSelection(writeFailure), null);
    assert.equal(nextWriteErrorAfterSelection(null), null);
  });

  it("only treats a banner matching this call's recorded failure as owning it", () => {
    const failure: WriteErrorState = {
      message: "Could not refresh preset list: backend down",
      presetId: null,
      characterId: "Alice@Dreva",
      seq: 4,
    };
    // A call that never recorded a banner does not own an unrelated or
    // preserved banner, even if that banner existed before the click.
    assert.equal(writeErrorOwnsCall(null, failure), false);
    assert.equal(writeErrorOwnsCall(null, null), false);
    // A newer unrelated banner (e.g. list refresh during an in-flight save)
    // hides this call's older failure, so inline feedback must remain.
    assert.equal(writeErrorOwnsCall(4, { ...failure, seq: 5 }), false);
    assert.equal(writeErrorOwnsCall(4, null), false);
    // Exact seq match means this call's failure is the banner's message.
    assert.equal(writeErrorOwnsCall(4, failure), true);
  });

  it("keeps stale/discarded outcomes from overwriting or clearing errors", () => {
    const current: WriteErrorState = {
      message: "newer failure",
      presetId: 1,
      characterId: "Alice@Dreva",
      seq: 5,
    };
    // Switch/character supersession: failure belongs to another identity.
    assert.equal(
      nextWriteError(
        current,
        context(
          { status: "failed", message: "stale failure" },
          { activePresetId: 2, seq: 9 },
        ),
      ),
      current,
    );
    // Queued reload drop: non-error discard leaves the message alone.
    assert.equal(
      nextWriteError(
        current,
        context({ status: "discarded", reason: "reloading" }, { seq: 9 }),
      ),
      current,
    );
    // Superseded discard: mutant-killing pin — narrowing the discard guard to
    // "reloading" would let this older superseded outcome clear the message.
    assert.equal(
      nextWriteError(
        current,
        context({ status: "discarded", reason: "superseded" }, { seq: 9 }),
      ),
      current,
    );
    // Landed-but-discarded response belongs to a superseded identity: never
    // overwrite or clear the active build's error surface.
    assert.equal(
      nextWriteError(
        current,
        context({ status: "landed-discarded" }, { seq: 9 }),
      ),
      current,
    );
    // An older write finishing later must not overwrite a newer message.
    assert.equal(
      nextWriteError(
        current,
        context({ status: "failed", message: "older failure" }, { seq: 4 }),
      ),
      current,
    );
    // Nor may an older commit clear a newer failure.
    assert.equal(
      nextWriteError(current, context({ status: "committed" }, { seq: 4 })),
      current,
    );
  });

  it("replaces an older failure with a newer one and guards character identity", () => {
    const current: WriteErrorState = {
      message: "older failure",
      presetId: 1,
      characterId: "Alice@Dreva",
      seq: 5,
    };
    // mutant-killing: removing the seq guard direction lets stale errors win.
    assert.deepEqual(
      nextWriteError(
        current,
        context({ status: "failed", message: "newer failure" }, { seq: 6 }),
      ),
      {
        message: "newer failure",
        presetId: 1,
        characterId: "Alice@Dreva",
        seq: 6,
      },
    );
    // mutant-killing: the character guard must fire when the target character
    // differs from the currently active one, even for the same preset id.
    assert.equal(
      nextWriteError(
        current,
        context(
          { status: "failed", message: "other character failure" },
          { activeCharacterId: "Bob@Dreva", seq: 9 },
        ),
      ),
      current,
    );
    assert.equal(
      nextWriteError(
        null,
        context(
          { status: "failed", message: "other character failure" },
          { activeCharacterId: "Bob@Dreva" },
        ),
      ),
      null,
    );
  });

  it("classifies committed/superseded/discarded outcomes", () => {
    // mutant-killing: only committed may unlock dependent bar clearing.
    assert.equal(isCommittedOutcome({ status: "committed" }), true);
    assert.equal(
      isCommittedOutcome({ status: "failed", message: "nope" }),
      false,
    );
    assert.equal(
      isCommittedOutcome({ status: "discarded", reason: "superseded" }),
      false,
    );
    assert.equal(
      isCommittedOutcome({ status: "discarded", reason: "reloading" }),
      false,
    );
    // mutant-killing: a landed write whose response was discarded must not be
    // treated as committed for dependent UI actions.
    assert.equal(isCommittedOutcome({ status: "landed-discarded" }), false);
    // mutant-killing: stale failures normalize to discarded; others pass through.
    assert.deepEqual(
      supersedeFailedOutcome({ status: "failed", message: "stale" }),
      { status: "discarded", reason: "superseded" },
    );
    assert.deepEqual(supersedeFailedOutcome({ status: "committed" }), {
      status: "committed",
    });
    assert.deepEqual(
      supersedeFailedOutcome({ status: "discarded", reason: "reloading" }),
      { status: "discarded", reason: "reloading" },
    );
    assert.deepEqual(supersedeFailedOutcome({ status: "landed-discarded" }), {
      status: "landed-discarded",
    });
    // mutant-killing: character identity drift must return a superseded
    // outcome (not the original failed outcome) so dependent callers stop.
    assert.deepEqual(
      resolveIdentityOutcome(
        { status: "failed", message: "other character" },
        false,
      ),
      { status: "discarded", reason: "superseded" },
    );
    assert.deepEqual(
      resolveIdentityOutcome(
        { status: "failed", message: "same character" },
        true,
      ),
      { status: "failed", message: "same character" },
    );
    assert.deepEqual(resolveIdentityOutcome({ status: "committed" }, false), {
      status: "committed",
    });
  });

  it("builds blocked-write details and gear-apply remember outcomes", () => {
    // mutant-killing: each blocked entry arm must produce its distinct message.
    assert.equal(
      blockedWriteDetail(true, true),
      "the build failed to load — retry the load",
    );
    assert.equal(
      blockedWriteDetail(false, true),
      "the build is still loading — try again",
    );
    assert.equal(
      blockedWriteDetail(false, false),
      "the build is not editable right now",
    );
    // mutant-killing: applied count survives remember failures; branch maps error.
    assert.deepEqual(equippedGearApplyOutcome(0), {
      applied: 0,
      rememberError: null,
      supersededAfterCommit: false,
    });
    assert.deepEqual(equippedGearApplyOutcome(2), {
      applied: 2,
      rememberError: null,
      supersededAfterCommit: false,
    });
    assert.deepEqual(equippedGearApplyOutcome(2, new Error("remember down")), {
      applied: 2,
      rememberError: "remember down",
      supersededAfterCommit: false,
    });
    assert.deepEqual(equippedGearApplyOutcome(1, "remember rejected"), {
      applied: 1,
      rememberError: "remember rejected",
      supersededAfterCommit: false,
    });
    // mutant-killing: landed-but-discarded must remain distinguishable after
    // the remember step succeeds or fails.
    assert.deepEqual(equippedGearApplyOutcome(3, null, true), {
      applied: 3,
      rememberError: null,
      supersededAfterCommit: true,
    });
    assert.deepEqual(equippedGearApplyOutcome(2, "remember down", true), {
      applied: 2,
      rememberError: "remember down",
      supersededAfterCommit: true,
    });
  });

  it("matches remembered gear by exact fingerprint", () => {
    const candidate = (
      overrides: Partial<EquippedCandidate> = {},
    ): EquippedCandidate => ({
      item_id: 42,
      item_name: "Item 42",
      slot_level: 90,
      slot_rarity: "Epic",
      is_crafted: false,
      is_worn: false,
      is_attuned: false,
      mods: [],
      augment_uncertain: false,
      augment_ambiguous: false,
      ...overrides,
    });
    const plain = candidate();
    const modded = candidate({
      mods: [{ power_name: "FirePower", tier: 4, is_augment: false }],
    });
    // mutant-killing: exact backend format, sorted mod signature, null tier
    // and augment flag formatting.
    assert.equal(gearFingerprint(plain), "42|Item 42|Epic|");
    assert.equal(gearFingerprint(modded), "42|Item 42|Epic|FirePower:4:0");
    assert.equal(
      gearFingerprint(
        candidate({
          item_name: null,
          slot_rarity: "Rare",
          mods: [
            { power_name: "Zeta", tier: null, is_augment: true },
            { power_name: "Alpha", tier: 2, is_augment: false },
          ],
        }),
      ),
      "42||Rare|Alpha:2:0,Zeta::1",
    );
    const candidates = [plain, modded];
    // mutant-killing: fingerprint disambiguates copies sharing an item_id.
    assert.equal(
      rememberedCandidateIndex(candidates, {
        item_id: 42,
        fingerprint: gearFingerprint(modded),
      }),
      1,
    );
    // mutant-killing: a mismatched fingerprint must NOT fall back to item_id
    // matching.
    assert.equal(
      rememberedCandidateIndex(candidates, {
        item_id: 42,
        fingerprint: "42|Item 42|Epic|Other:1:0",
      }),
      -1,
    );
    // An empty fingerprint is incompatible with current identity and never
    // falls back to item_id, even for an unambiguous copy.
    assert.equal(
      rememberedCandidateIndex(candidates, { item_id: 42, fingerprint: "" }),
      -1,
    );
    assert.equal(
      rememberedCandidateIndex([plain], { item_id: 42, fingerprint: "" }),
      -1,
    );
    // Duplicate identical copies collide by fingerprint and stay ambiguous.
    assert.equal(
      rememberedCandidateIndex([plain, candidate()], {
        item_id: 42,
        fingerprint: gearFingerprint(plain),
      }),
      -1,
    );
    assert.equal(rememberedCandidateIndex(candidates, undefined), -1);
  });

  it("switches the chosen augment and clears ambiguity", () => {
    const item: EquippedCandidate = {
      item_id: 42,
      item_name: "Champron",
      slot_level: 100,
      slot_rarity: "Legendary",
      is_crafted: true,
      is_worn: true,
      is_attuned: true,
      mods: [
        { power_name: "WerewolfBoost", tier: 18, is_augment: false },
        { power_name: "PackAttackDmgMod", tier: 18, is_augment: true },
        { power_name: "MambaStrikeEvasion", tier: 18, is_augment: false },
      ],
      augment_uncertain: false,
      augment_ambiguous: true,
    };
    const chosen = withAugmentChoice(item, 0);
    assert.equal(chosen.mods[0].is_augment, true);
    assert.equal(chosen.mods[1].is_augment, false);
    assert.equal(chosen.mods[2].is_augment, false);
    assert.equal(chosen.augment_ambiguous, false);
    assert.equal(item.mods[1].is_augment, true, "input is not mutated");
    assert.equal(withAugmentChoice(item, 99), item);
    assert.equal(withAugmentChoice(item, -1), item);
    assert.equal(withAugmentChoice(item, undefined), item);
  });

  it("preserves a same-power regular+augment shape when confirming an augment", () => {
    const samePower: EquippedCandidate = {
      item_id: 42,
      item_name: "Champron",
      slot_level: 100,
      slot_rarity: "Legendary",
      is_crafted: false,
      is_worn: true,
      is_attuned: true,
      mods: [
        { power_name: "PackAttackDmgMod", tier: 18, is_augment: false },
        { power_name: "PackAttackDmgMod", tier: 12, is_augment: true },
        { power_name: "MambaStrikeEvasion", tier: 18, is_augment: false },
      ],
      augment_uncertain: false,
      augment_ambiguous: true,
    };
    // Confirming the already-marked same-power augment keeps one regular and
    // one augment row instead of turning both into duplicates.
    const confirmed = withAugmentChoice(samePower, 1);
    assert.equal(confirmed.mods.length, 3);
    assert.equal(confirmed.mods.filter((m) => m.is_augment).length, 1);
    assert.equal(confirmed.mods[0].is_augment, false);
    assert.equal(confirmed.mods[1].is_augment, true);
    assert.equal(confirmed.mods[0].power_name, "PackAttackDmgMod");
    assert.equal(confirmed.mods[1].power_name, "PackAttackDmgMod");
    assert.equal(confirmed.augment_ambiguous, false);
    // Selecting the other same-power row as augment flips only that index and
    // keeps both rows distinct (no collapse into duplicate/multiple augments).
    const flipped = withAugmentChoice(samePower, 0);
    assert.equal(flipped.mods.length, 3);
    assert.equal(flipped.mods.filter((m) => m.is_augment).length, 1);
    assert.equal(flipped.mods[0].is_augment, true);
    assert.equal(flipped.mods[1].is_augment, false);
    assert.equal(flipped.mods[2].is_augment, false);
    // The imported aggregate validates without duplicate-mod or multiple-augments.
    const intent = applyEquippedGearIntent(aggregate(), "Alice@Dreva", [
      { equip_slot: "Head", item: confirmed },
    ]);
    const rejects = validatePresetInput(intent, {}).filter(
      (issue) =>
        issue.severity === "reject" &&
        (issue.code === "duplicate-mod" || issue.code === "multiple-augments"),
    );
    assert.deepEqual(rejects, []);
  });

  it("recomputes the skill-pair label from the effective augment choice", () => {
    const skills: Record<string, string | null> = {
      WerewolfBoost: "Lycanthropy",
      SeeRedCheaper: "Lycanthropy",
      PackAttackDmgMod: "Lycanthropy",
      UnarmedMeleeEvasion: "Unarmed",
      MambaStrikeEvasion: "Unarmed",
    };
    const lookup = (m: EquippedGearMod) => skills[m.power_name];
    const candidate: EquippedCandidate = {
      item_id: 42,
      item_name: "Champron",
      slot_level: 100,
      slot_rarity: "Legendary",
      is_crafted: false,
      is_worn: true,
      is_attuned: true,
      mods: [
        { power_name: "WerewolfBoost", tier: 18, is_augment: false },
        { power_name: "UnarmedMeleeEvasion", tier: 18, is_augment: false },
        { power_name: "MambaStrikeEvasion", tier: 18, is_augment: false },
        { power_name: "SeeRedCheaper", tier: 18, is_augment: false },
        { power_name: "PackAttackDmgMod", tier: 18, is_augment: true },
      ],
      augment_uncertain: false,
      augment_ambiguous: false,
    };
    // The item dropdown label derives its skill pair from the effective mods:
    // choosing WerewolfBoost as augment leaves Unarmed appearing first.
    assert.equal(
      candidateSkillPairLabel(candidate.mods, lookup),
      "Lycanthropy/Unarmed",
    );
    const effective = withAugmentChoice(candidate, 0);
    assert.equal(
      candidateSkillPairLabel(effective.mods, lookup),
      "Unarmed/Lycanthropy",
    );
  });

  it("shows candidate skill pairs from regular mods only", () => {
    const mods = (powers: Array<[string, boolean?]>): EquippedGearMod[] =>
      powers.map(([power_name, is_augment = false]) => ({
        power_name,
        tier: 10,
        is_augment,
      }));
    const skills: Record<string, string | null> = {
      WerewolfBoost: "Lycanthropy",
      SeeRedCheaper: "Lycanthropy",
      PackAttackDmgMod: "Lycanthropy",
      UnarmedMeleeEvasion: "Unarmed",
      MambaStrikeEvasion: "Unarmed",
      AccuracyBoost: "AnySkill",
      UnknownPower: null,
      UnknownSkill: "Unknown",
    };
    const lookup = (m: EquippedGearMod) => skills[m.power_name];
    // Dominant skill first; ties follow first mod appearance.
    assert.equal(
      candidateSkillPairLabel(
        mods([
          ["WerewolfBoost"],
          ["UnarmedMeleeEvasion"],
          ["SeeRedCheaper"],
          ["MambaStrikeEvasion"],
          ["PackAttackDmgMod"],
        ]),
        lookup,
      ),
      "Lycanthropy/Unarmed",
    );
    assert.equal(
      candidateSkillPairLabel(
        mods([
          ["UnarmedMeleeEvasion"],
          ["UnarmedMeleeEvasion"],
          ["WerewolfBoost"],
          ["WerewolfBoost"],
        ]),
        lookup,
      ),
      "Unarmed/Lycanthropy",
    );
    // Later skill with more regular mods wins dominance even when it appears
    // second (a sort-by-first-appearance mutant would keep Unarmed first).
    assert.equal(
      candidateSkillPairLabel(
        mods([
          ["UnarmedMeleeEvasion"],
          ["WerewolfBoost"],
          ["SeeRedCheaper"],
          ["MambaStrikeEvasion"],
          ["PackAttackDmgMod"],
        ]),
        lookup,
      ),
      "Lycanthropy/Unarmed",
    );
    // A combat-skill augment is excluded; counting it would add Lycanthropy.
    assert.equal(
      candidateSkillPairLabel(
        mods([
          ["PackAttackDmgMod", true],
          ["UnarmedMeleeEvasion"],
          ["MambaStrikeEvasion"],
        ]),
        lookup,
      ),
      "Unarmed",
    );
    // Single-skill item stays a single skill; augments are excluded.
    assert.equal(
      candidateSkillPairLabel(
        mods([["UnarmedMeleeEvasion"], ["AccuracyBoost", true]]),
        lookup,
      ),
      "Unarmed",
    );
    // Generic filler does not create a fake second skill.
    assert.equal(
      candidateSkillPairLabel(
        mods([["UnarmedMeleeEvasion"], ["AccuracyBoost"]]),
        lookup,
      ),
      "Unarmed",
    );
    // Generic-only item falls back to its generic skill.
    assert.equal(
      candidateSkillPairLabel(mods([["AccuracyBoost"]]), lookup),
      "AnySkill",
    );
    // Non-canonical generic metadata uses the same trim/case-fold rules as the
    // backend augment pool and never renders as a combat skill pair.
    const normalizedSkills: Record<string, string> = {
      SpacedAnySkill: "  any skill  ",
      SpacedUnknown: " unknown ",
      SpacedEndurance: "  Endurance ",
    };
    const normalizedLookup = (m: EquippedGearMod) =>
      normalizedSkills[m.power_name];
    assert.equal(
      candidateSkillPairLabel(
        mods([["UnarmedMeleeEvasion"], ["SpacedAnySkill"]]),
        (m) =>
          m.power_name === "UnarmedMeleeEvasion"
            ? "Unarmed"
            : normalizedLookup(m),
      ),
      "Unarmed",
    );
    assert.equal(
      candidateSkillPairLabel(mods([["SpacedAnySkill"]]), normalizedLookup),
      "any skill",
    );
    assert.equal(
      candidateSkillPairLabel(mods([["SpacedUnknown"]]), normalizedLookup),
      "",
    );
    assert.equal(
      candidateSkillPairLabel(
        mods([["UnarmedMeleeEvasion"], ["SpacedUnknown"]]),
        (m) =>
          m.power_name === "UnarmedMeleeEvasion"
            ? "Unarmed"
            : normalizedLookup(m),
      ),
      "Unarmed",
    );
    assert.equal(
      candidateSkillPairLabel(mods([["SpacedEndurance"]]), normalizedLookup),
      "Endurance",
    );
    // Missing/unknown skill metadata never invents a skill.
    assert.equal(
      candidateSkillPairLabel(
        mods([["UnknownPower"], ["UnknownSkill"]]),
        lookup,
      ),
      "",
    );
  });

  it("sorts fingerprint mods by Unicode code point to mirror Rust", () => {
    const candidate: EquippedCandidate = {
      item_id: 42,
      item_name: "Item 42",
      slot_level: 90,
      slot_rarity: "Epic",
      is_crafted: false,
      is_worn: false,
      is_attuned: false,
      mods: [
        { power_name: "\u{1F600}Astral", tier: 2, is_augment: true },
        { power_name: "\u{FF01}Bmp", tier: null, is_augment: false },
        { power_name: "\u{E000}Private", tier: 1, is_augment: false },
        { power_name: "Alpha", tier: 3, is_augment: false },
      ],
      augment_uncertain: false,
      augment_ambiguous: false,
    };
    // mutant-killing: default UTF-16 Array.sort() places Alpha before the
    // astral surrogate pair (astral mod second, ahead of U+E000/U+FF01);
    // Rust sorts by UTF-8 bytes / Unicode code point (astral mod last).
    assert.equal(
      gearFingerprint(candidate),
      "42|Item 42|Epic|Alpha:3:0,\u{E000}Private:1:0,\u{FF01}Bmp::0,\u{1F600}Astral:2:1",
    );
  });

  it("requires a notice to belong to the confirmed build before clearing", () => {
    // mutant-killing: confirming a write on build 2 while build 1's notice
    // is merely suppressed, then switching back to build 1 before the save
    // lands, must not clear build 1's notice.
    assert.equal(noticeBelongsToConfirmedBuild(1, 1, 2, 1), false);
    // Same build confirmed, notice active for it: clear allowed.
    assert.equal(noticeBelongsToConfirmedBuild(2, 2, 2, 2), true);
    // Notice changed during the write: never clear the newer notice.
    assert.equal(noticeBelongsToConfirmedBuild(3, 2, 2, 2), false);
    // No notice / no confirmed preset / inactive build: never clear.
    assert.equal(noticeBelongsToConfirmedBuild(null, null, 2, 2), false);
    assert.equal(noticeBelongsToConfirmedBuild(2, 2, undefined, 2), false);
    assert.equal(noticeBelongsToConfirmedBuild(2, 2, 2, null), false);
    assert.equal(noticeBelongsToConfirmedBuild(2, 2, 2, 3), false);
  });

  it("resolves concrete slot skips and the synthetic apply-failed skip", () => {
    const skipped = [
      { slotId: "Head", reason: "no-candidate" },
      { slotId: "", reason: "apply-failed" },
      { slotId: "Chest", reason: "ambiguous-type" },
    ];
    assert.deepEqual(outstandingRememberedSkips(skipped, [], false), skipped);
    // mutant-killing: filling a concrete slot removes only that slot's skip;
    // zero-item placeholders do not satisfy it.
    assert.deepEqual(
      outstandingRememberedSkips(
        skipped,
        [{ equip_slot: "Head", item_id: 7 }],
        false,
      ),
      [skipped[1], skipped[2]],
    );
    assert.equal(
      outstandingRememberedSkips(
        [{ slotId: "Head", reason: "no-candidate" }],
        [{ equip_slot: "Head", item_id: 0 }],
        false,
      ).length,
      1,
    );
    // mutant-killing: a slot edit satisfies the synthetic skip and latches it.
    assert.deepEqual(
      outstandingRememberedSkips(
        skipped,
        [{ equip_slot: "Head", item_id: 7 }],
        true,
      ),
      [skipped[2]],
    );
    assert.deepEqual(outstandingRememberedSkips([skipped[1]], [], true), []);
  });

  it("latches a slot edit applied during a same-preset loadingFull reload", () => {
    const base = {
      noticeSignature: '[{"equip_slot":"Head","item_id":7}]',
      activePresetId: 1,
      noticePresetId: 1,
      presetLoadError: false,
    };
    const edited = '[{"equip_slot":"Head","item_id":9}]';
    // mutant-killing: while loadingFull is true the observation is ignored...
    assert.equal(
      shouldLatchSyntheticSkip({
        ...base,
        signature: edited,
        loadingFull: true,
      }),
      false,
    );
    // ...and the load-completion re-evaluation must latch the edit.
    assert.equal(
      shouldLatchSyntheticSkip({
        ...base,
        signature: edited,
        loadingFull: false,
      }),
      true,
    );
    // A reload completing with the original items must not latch.
    assert.equal(
      shouldLatchSyntheticSkip({
        ...base,
        signature: base.noticeSignature,
        loadingFull: false,
      }),
      false,
    );
    // Other builds, failed loads, or no notice never latch.
    assert.equal(
      shouldLatchSyntheticSkip({
        ...base,
        signature: edited,
        activePresetId: 2,
        loadingFull: false,
      }),
      false,
    );
    assert.equal(
      shouldLatchSyntheticSkip({
        ...base,
        signature: edited,
        presetLoadError: true,
        loadingFull: false,
      }),
      false,
    );
    assert.equal(
      shouldLatchSyntheticSkip({
        ...base,
        signature: edited,
        noticePresetId: null,
        loadingFull: false,
      }),
      false,
    );
  });
});

interface ParitySlotItem {
  equip_slot: string;
  item_id?: number;
  slot_rarity?: string;
  is_crafted?: boolean;
  is_masterwork?: boolean;
}

interface ParityMod {
  equip_slot: string;
  power_name: string;
  tier?: number | null;
  is_augment?: boolean;
  sort_order?: number;
}

interface ParityCpRecipe {
  equip_slot: string;
  recipe_id: number;
  cp_cost?: number;
  effect_type?: string;
  sort_order?: number;
}

interface ParityAbility {
  bar: string;
  slot_position: number;
  ability_id: number;
}

interface ParityInput {
  target_rarity?: string;
  slot_items?: ParitySlotItem[];
  mods?: ParityMod[];
  cp_recipes?: ParityCpRecipe[];
  abilities?: ParityAbility[];
}

interface ParityExpectedIssue {
  severity: string;
  code: string;
  slot?: string;
  subject?: string;
  amount?: number;
}

interface ParityCase {
  name: string;
  input: ParityInput;
  previous?: ParityInput;
  expected: ParityExpectedIssue[];
  expected_new?: ParityExpectedIssue[];
}

interface ParityFixture {
  powers: Record<string, string | null>;
  power_slots?: Record<string, string[]>;
  power_tiers?: Record<string, string[]>;
  cases: ParityCase[];
}

function parityInput(raw: ParityInput): SavePresetFullInput {
  return {
    character_id: "Alice@Dreva",
    name: "Build",
    skill_primary: "Fire",
    skill_secondary: null,
    target_level: 90,
    target_rarity: raw.target_rarity ?? "Epic",
    notes: null,
    slot_items: (raw.slot_items ?? []).map((item) => ({
      equip_slot: item.equip_slot,
      item_id: item.item_id ?? 1,
      item_name: `${item.equip_slot} item`,
      slot_level: 90,
      slot_rarity: item.slot_rarity ?? "Epic",
      is_crafted: item.is_crafted ?? false,
      is_masterwork: item.is_masterwork ?? false,
      slot_skill_primary: null,
      slot_skill_secondary: null,
    })),
    mods: (raw.mods ?? []).map((row) => ({
      equip_slot: row.equip_slot,
      power_name: row.power_name,
      tier: row.tier ?? null,
      is_augment: row.is_augment ?? false,
      sort_order: row.sort_order ?? 0,
    })),
    cp_recipes: (raw.cp_recipes ?? []).map((recipe) => ({
      equip_slot: recipe.equip_slot,
      recipe_id: recipe.recipe_id,
      recipe_name: `R${recipe.recipe_id}`,
      cp_cost: recipe.cp_cost ?? 0,
      effect_type: recipe.effect_type ?? "crafting_enhancement",
      effect_key: `key${recipe.recipe_id}`,
      sort_order: recipe.sort_order ?? 0,
    })),
    abilities: (raw.abilities ?? []).map((ability) => ({
      bar: ability.bar,
      slot_position: ability.slot_position,
      ability_id: ability.ability_id,
      ability_name: `Ability ${ability.ability_id}`,
    })),
  };
}

type NormalizedIssue = [
  string,
  string,
  string | null,
  string | null,
  number | null,
];

function canonicalIssues(
  issues: readonly {
    severity: string;
    code: string;
    slot?: string;
    subject?: string;
    amount?: number;
  }[],
): NormalizedIssue[] {
  return issues
    .map((issue): NormalizedIssue => [
      issue.severity,
      issue.code,
      issue.slot ?? null,
      issue.subject ?? null,
      issue.amount ?? null,
    ])
    .sort((a, b) => {
      const left = JSON.stringify(a);
      const right = JSON.stringify(b);
      return left < right ? -1 : left > right ? 1 : 0;
    });
}

describe("canonical character identity matching", () => {
  it("matches fallback aliases and trimmed servers but keeps real servers distinct", () => {
    assert.equal(
      characterIdentityMatches("Alice@Unknown", "Alice@Dreva"),
      true,
    );
    assert.equal(
      characterIdentityMatches("Alice@ Dreva ", "Alice@Dreva"),
      true,
    );
    assert.equal(
      characterIdentityMatches("Alice@Dreva", "Alice@Zoltan"),
      false,
    );
    assert.equal(characterIdentityMatches("Alice@Dreva", "Bob@Dreva"), false);
    assert.equal(characterIdentityMatches("", ""), true);
    assert.equal(characterIdentityMatches("", "Alice@Dreva"), false);
  });

  it("clears uncertainty when the user confirms an augment", () => {
    const candidate = {
      item_id: 1,
      item_name: "Item",
      slot: "Head",
      slot_rarity: "Epic",
      slot_level: 90,
      mods: [
        { power_name: "A", tier_id: 1, is_augment: false },
        { power_name: "B", tier_id: 1, is_augment: false },
      ],
      augment_uncertain: true,
      augment_ambiguous: true,
    } as unknown as EquippedCandidate;
    const confirmed = withAugmentChoice(candidate, 1);
    assert.equal(confirmed.augment_uncertain, false);
    assert.equal(confirmed.augment_ambiguous, false);
  });
});

describe("shared Rust/TS validator parity", () => {
  it("matches the shared parity fixture for every case", () => {
    const fixture = JSON.parse(
      readFileSync(
        new URL(
          "../../test_data/build_planner_validator_parity.json",
          import.meta.url,
        ),
        "utf8",
      ),
    ) as ParityFixture;
    assert.ok(fixture.cases.length > 0);
    const powers: SlotTsysPower[] = Object.entries(fixture.powers).map(
      ([name, skill]) => ({
        key: name,
        internal_name: name,
        skill,
        prefix: null,
        suffix: null,
        tier_id: null,
        effects: [],
        raw_effects: [],
        min_rarity: null,
        skill_level_prereq: null,
        icon_id: null,
        available_tiers: (fixture.power_tiers?.[name] ?? []).map((tier_id) => ({
          tier_id,
          min_level: 1,
          max_level: 90,
          min_rarity: null,
          skill_level_prereq: null,
          effects: [],
          icon_id: null,
        })),
        slots: fixture.power_slots?.[name] ?? [],
      }),
    );
    const context = {
      skillForPower: (name: string): string | null | undefined =>
        Object.prototype.hasOwnProperty.call(fixture.powers, name)
          ? fixture.powers[name]
          : undefined,
      powers,
    };

    for (const testCase of fixture.cases) {
      const issues = validatePresetInput(parityInput(testCase.input), context);
      assert.deepEqual(
        canonicalIssues(issues),
        canonicalIssues(testCase.expected),
        `${testCase.name}: full issue set`,
      );
      if (testCase.previous) {
        const expectedNew = testCase.expected_new;
        if (expectedNew === undefined) {
          throw new Error(
            `${testCase.name}: tolerance case needs expected_new`,
          );
        }
        const previous = validatePresetInput(
          parityInput(testCase.previous),
          context,
        );
        assert.deepEqual(
          canonicalIssues(newValidationErrors(previous, issues)),
          canonicalIssues(expectedNew),
          `${testCase.name}: new-reject set after legacy tolerance`,
        );
      }
    }
  });
});
