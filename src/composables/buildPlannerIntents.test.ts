/**
 * Pure intent-builder pins. Run via `mise run test:frontend-helpers`
 * (node --test, no runner dependency — Node strips types natively).
 */
// @ts-ignore: no @types/node on purpose (see src/composables/useZoneKeys.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  addCpRecipeIntent,
  addModIntent,
  applyEquippedGearIntent,
  catalogModIntent,
  changeModTierIntent,
  clearAbilitySlotIntent,
  clearBarIntent,
  clearSlotItemIntent,
  fullIntent,
  removeAbilityIntent,
  removeCpRecipeIntent,
  removeModIntent,
  setAbilityIntent,
  setSlotItemIntent,
  updatePresetFieldsIntent,
  updateSlotPropsIntent,
  type PresetAggregate,
} from "./buildPlannerIntents.ts";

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

  it("adds and removes CP recipes with collision-free sort order", () => {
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
      effect_type: "shamanic_infusion",
      effect_key: "b",
    });
    assert.equal(added.cp_recipes[1].sort_order, 3);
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
