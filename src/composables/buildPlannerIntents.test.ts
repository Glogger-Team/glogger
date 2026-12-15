/**
 * Pure intent-builder pins. Run via `mise run test:frontend-helpers`
 * (node --test, no runner dependency — Node strips types natively).
 */
// @ts-ignore: no @types/node on purpose (see src/composables/useZoneKeys.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  addModIntent,
  applyEquippedGearIntent,
  changeModTierIntent,
  clearBarIntent,
  clearSlotItemIntent,
  fullIntent,
  removeModIntent,
  setAbilityIntent,
  setSlotItemIntent,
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

  it("removes only the targeted mod and changes a tier in place", () => {
    const state = aggregate();
    assert.equal(
      removeModIntent(state, "Alice@Dreva", state.mods[0]).mods.length,
      0,
    );
    const changed = changeModTierIntent(
      state,
      "Alice@Dreva",
      state.mods[0],
      "id_5",
    );
    assert.equal(changed.mods[0].tier, 5);
    assert.equal(changed.mods[0].power_name, "KeepMe");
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
