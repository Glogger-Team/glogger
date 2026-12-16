/**
 * Pure intent builders for the build planner's single aggregate write.
 *
 * Every user action derives the complete desired state of a preset from the
 * current backend projection; no function here mutates its input or talks to
 * the IPC layer. The store sends the result to `save_preset_full` once and only
 * assigns children from the returned aggregate.
 */
import type {
  BuildPreset,
  BuildPresetAbility,
  BuildPresetAbilityInput,
  BuildPresetCpRecipe,
  BuildPresetCpRecipeInput,
  BuildPresetMod,
  BuildPresetModInput,
  BuildPresetSlotItem,
  EquippedSelection,
  SavePresetFullInput,
  SaveSlotItemInput,
  SlotTsysPower,
} from "../types/buildPlanner.ts";
import {
  EQUIPMENT_SLOTS,
  computeSlotConstraints,
} from "../types/buildPlanner.ts";

/** The backend projection an action starts from. */
export interface PresetAggregate {
  preset: BuildPreset;
  mods: BuildPresetMod[];
  slot_items: BuildPresetSlotItem[];
  abilities: BuildPresetAbility[];
  cp_recipes: BuildPresetCpRecipe[];
}

export interface FullIntentOverrides {
  preset?: Partial<
    Pick<
      BuildPreset,
      | "name"
      | "skill_primary"
      | "skill_secondary"
      | "target_level"
      | "target_rarity"
      | "notes"
    >
  >;
  mods?: BuildPresetModInput[];
  slot_items?: SaveSlotItemInput[];
  abilities?: BuildPresetAbilityInput[];
  cp_recipes?: BuildPresetCpRecipeInput[];
}

export const modInput = (m: BuildPresetMod): BuildPresetModInput => ({
  equip_slot: m.equip_slot,
  power_name: m.power_name,
  tier: m.tier,
  is_augment: m.is_augment,
  sort_order: m.sort_order,
});

export const slotItemInput = (s: BuildPresetSlotItem): SaveSlotItemInput => ({
  equip_slot: s.equip_slot,
  item_id: s.item_id,
  item_name: s.item_name,
  slot_level: s.slot_level,
  slot_rarity: s.slot_rarity,
  is_crafted: s.is_crafted,
  is_masterwork: s.is_masterwork,
  slot_skill_primary: s.slot_skill_primary,
  slot_skill_secondary: s.slot_skill_secondary,
});

export const abilityInput = (
  a: BuildPresetAbility,
): BuildPresetAbilityInput => ({
  bar: a.bar,
  slot_position: a.slot_position,
  ability_id: a.ability_id,
  ability_name: a.ability_name,
});

export const cpRecipeInput = (
  r: BuildPresetCpRecipe,
): BuildPresetCpRecipeInput => ({
  equip_slot: r.equip_slot,
  recipe_id: r.recipe_id,
  recipe_name: r.recipe_name,
  cp_cost: r.cp_cost,
  effect_type: r.effect_type,
  effect_key: r.effect_key,
  sort_order: r.sort_order,
});

/** Assemble the one payload sent to `save_preset_full`. */
export function fullIntent(
  state: PresetAggregate,
  characterId: string,
  overrides: FullIntentOverrides = {},
): SavePresetFullInput {
  const p = { ...state.preset, ...overrides.preset };
  return {
    character_id: characterId,
    name: p.name,
    skill_primary: p.skill_primary,
    skill_secondary: p.skill_secondary,
    target_level: p.target_level,
    target_rarity: p.target_rarity,
    notes: p.notes,
    mods: overrides.mods ?? state.mods.map(modInput),
    slot_items: overrides.slot_items ?? state.slot_items.map(slotItemInput),
    abilities: overrides.abilities ?? state.abilities.map(abilityInput),
    cp_recipes: overrides.cp_recipes ?? state.cp_recipes.map(cpRecipeInput),
  };
}

function nextOrder(mods: BuildPresetMod[], slotId: string): number {
  return (
    Math.max(
      0,
      ...mods.filter((m) => m.equip_slot === slotId).map((m) => m.sort_order),
    ) + 1
  );
}

/**
 * Add a mod to one slot; `null` means the run-time rules rejected it (no
 * write is attempted). All checks re-derive from `state` at execution time
 * (the store queues writes, so entry-time gates in the slot browser see a
 * pre-write projection): duplicate, capacity, and — for regular mods —
 * skill/generic rarity constraints mirroring catalogModIntent. An augment
 * add REPLACES any existing augment in the slot (last click wins, matching
 * the slot-browser replace flow) instead of being dropped.
 *
 * `rarity`/`powers` are the slot's at run time (powers captured at entry
 * from the slot browser's loaded list — predecessor clicks came from the
 * same list, so their skills resolve).
 */
export function addModIntent(
  state: PresetAggregate,
  characterId: string,
  slotId: string,
  power: SlotTsysPower,
  isAugment: boolean,
  tierId: string | undefined,
  maxMods: number,
  rarity: string = "Epic",
  powers: SlotTsysPower[] = [],
): SavePresetFullInput | null {
  const powerName = power.internal_name ?? power.key;
  if (
    state.mods.some(
      (m) => m.equip_slot === slotId && m.power_name === powerName,
    )
  )
    return null;
  const regular = state.mods.filter(
    (m) => m.equip_slot === slotId && !m.is_augment,
  );
  if (!isAugment && regular.length >= maxMods) return null;
  if (!isAugment) {
    const skillCounts = new Map<string, number>();
    let genCount = 0;
    for (const m of regular) {
      const p = powers.find(
        (sp) => (sp.internal_name ?? sp.key) === m.power_name,
      );
      const s = p?.skill;
      if (!s || s === "AnySkill" || s === "Endurance") genCount++;
      else skillCounts.set(s, (skillCounts.get(s) ?? 0) + 1);
    }
    const isGeneric =
      !power.skill || power.skill === "AnySkill" || power.skill === "Endurance";
    const constraints = computeSlotConstraints(rarity, skillCounts, genCount);
    if (
      (isGeneric && !constraints.canAddGeneric) ||
      (!isGeneric &&
        (skillCounts.has(power.skill!)
          ? !constraints.growableSkills.has(power.skill!)
          : !constraints.canAddNewSkill))
    )
      return null;
  }
  // Augment replace: drop any existing augment in this slot at run time.
  const baseMods = isAugment
    ? state.mods.filter((m) => !(m.equip_slot === slotId && m.is_augment))
    : state.mods;
  const mods: BuildPresetMod[] = [
    ...baseMods,
    {
      id: -Date.now(),
      preset_id: state.preset.id,
      equip_slot: slotId,
      power_name: powerName,
      tier: tierId ? parseInt(tierId.replace("id_", ""), 10) : null,
      is_augment: isAugment,
      sort_order: nextOrder(baseMods, slotId),
    },
  ];
  return fullIntent(state, characterId, { mods: mods.map(modInput) });
}

/** Catalog-search add: all duplicate/capacity/skill-rarity checks are pure so
 * the store only fetches eligible powers and commits the returned intent. */
export function catalogModIntent(
  state: PresetAggregate,
  characterId: string,
  slotId: string,
  power: SlotTsysPower,
  powers: SlotTsysPower[],
  rarity: string,
  maxMods: number,
): { input: SavePresetFullInput } | { reason: string } {
  const powerName = power.internal_name ?? power.key;
  if (
    state.mods.some(
      (m) => m.equip_slot === slotId && m.power_name === powerName,
    )
  )
    return { reason: "duplicate" };
  const regular = state.mods.filter(
    (m) => m.equip_slot === slotId && !m.is_augment,
  );
  if (regular.length >= maxMods) return { reason: "full" };

  const skillCounts = new Map<string, number>();
  let genCount = 0;
  for (const m of regular) {
    const p = powers.find(
      (sp) => (sp.internal_name ?? sp.key) === m.power_name,
    );
    const s = p?.skill;
    if (!s || s === "AnySkill" || s === "Endurance") genCount++;
    else skillCounts.set(s, (skillCounts.get(s) ?? 0) + 1);
  }
  const isGeneric =
    !power.skill || power.skill === "AnySkill" || power.skill === "Endurance";
  const constraints = computeSlotConstraints(rarity, skillCounts, genCount);
  if (
    (isGeneric && !constraints.canAddGeneric) ||
    (!isGeneric &&
      (skillCounts.has(power.skill!)
        ? !constraints.growableSkills.has(power.skill!)
        : !constraints.canAddNewSkill))
  )
    return { reason: "no-room" };

  const mods: BuildPresetMod[] = [
    ...state.mods,
    {
      id: -Date.now(),
      preset_id: state.preset.id,
      equip_slot: slotId,
      power_name: powerName,
      tier: power.tier_id
        ? parseInt(power.tier_id.replace("id_", ""), 10)
        : null,
      is_augment: false,
      sort_order: nextOrder(state.mods, slotId),
    },
  ];
  return {
    input: fullIntent(state, characterId, { mods: mods.map(modInput) }),
  };
}

/**
 * Locate a mod by reference first, then by natural key (slot + power +
 * augment flag): a queued write runs after a predecessor save replaced
 * every child object with fresh backend rows, so reference identity alone
 * would drop it. Two passes matter: picker/import producers can store a
 * regular and an augment row with the same power in one slot, and the
 * caller's exact row must win over an earlier key sibling.
 */
function findMod(
  mods: BuildPresetMod[],
  mod: BuildPresetMod,
): BuildPresetMod | undefined {
  return (
    mods.find((m) => m === mod) ??
    mods.find(
      (m) =>
        m.equip_slot === mod.equip_slot &&
        m.power_name === mod.power_name &&
        m.is_augment === mod.is_augment,
    )
  );
}

export function removeModIntent(
  state: PresetAggregate,
  characterId: string,
  mod: BuildPresetMod,
): SavePresetFullInput | null {
  // An absent target must not commit an unchanged aggregate with an updated_at bump.
  const target = findMod(state.mods, mod);
  if (!target) return null;
  const mods = state.mods.filter((m) => m !== target);
  return fullIntent(state, characterId, { mods: mods.map(modInput) });
}

export function changeModTierIntent(
  state: PresetAggregate,
  characterId: string,
  mod: BuildPresetMod,
  tierId: string,
): SavePresetFullInput | null {
  // An absent target must not commit an unchanged aggregate with an updated_at bump.
  const target = findMod(state.mods, mod);
  if (!target) return null;
  const tier = parseInt(tierId.replace("id_", ""), 10);
  const mods = state.mods.map((m) => (m === target ? { ...m, tier } : m));
  return fullIntent(state, characterId, { mods: mods.map(modInput) });
}

export function setSlotItemIntent(
  state: PresetAggregate,
  characterId: string,
  slot: SaveSlotItemInput,
): SavePresetFullInput {
  const items = state.slot_items.filter(
    (s) => s.equip_slot !== slot.equip_slot,
  );
  const updated: BuildPresetSlotItem = {
    preset_id: state.preset.id,
    equip_slot: slot.equip_slot,
    item_id: slot.item_id,
    item_name: slot.item_name,
    slot_level: slot.slot_level,
    slot_rarity: slot.slot_rarity,
    is_crafted: slot.is_crafted,
    is_masterwork: slot.is_masterwork,
    slot_skill_primary: slot.slot_skill_primary,
    slot_skill_secondary: slot.slot_skill_secondary,
  };
  return fullIntent(state, characterId, {
    slot_items: [...items, updated].map(slotItemInput),
  });
}

export function clearSlotItemIntent(
  state: PresetAggregate,
  characterId: string,
  equipSlot: string,
): SavePresetFullInput {
  const items = state.slot_items.filter((s) => s.equip_slot !== equipSlot);
  return fullIntent(state, characterId, {
    slot_items: items.map(slotItemInput),
  });
}

export interface SlotPropsIntent {
  slot_level?: number;
  slot_rarity?: string;
  is_crafted?: boolean;
  is_masterwork?: boolean;
  slot_skill_primary?: string | null;
  slot_skill_secondary?: string | null;
}

function defaultRarity(state: PresetAggregate, slotId: string): string {
  return (
    EQUIPMENT_SLOTS.find((s) => s.id === slotId)?.defaultRarity ??
    state.preset.target_rarity ??
    "Epic"
  );
}

/** Update a slot's properties, creating the same `item_id = 0` placeholder the
 * old per-slot command created when no base item was set yet. */
export function updateSlotPropsIntent(
  state: PresetAggregate,
  characterId: string,
  slotId: string,
  props: SlotPropsIntent,
): SavePresetFullInput {
  const existing = state.slot_items.find((s) => s.equip_slot === slotId);
  const base: SaveSlotItemInput = existing
    ? slotItemInput(existing)
    : {
        equip_slot: slotId,
        item_id: 0,
        item_name: null,
        slot_level: state.preset.target_level ?? 90,
        slot_rarity: defaultRarity(state, slotId),
        is_crafted: false,
        is_masterwork: false,
        slot_skill_primary: null,
        slot_skill_secondary: null,
      };
  const updated: SaveSlotItemInput = {
    ...base,
    slot_level: props.slot_level ?? base.slot_level,
    slot_rarity: props.slot_rarity ?? base.slot_rarity,
    is_crafted: props.is_crafted ?? base.is_crafted,
    is_masterwork: props.is_masterwork ?? base.is_masterwork,
    slot_skill_primary:
      props.slot_skill_primary !== undefined
        ? props.slot_skill_primary
        : base.slot_skill_primary,
    slot_skill_secondary:
      props.slot_skill_secondary !== undefined
        ? props.slot_skill_secondary
        : base.slot_skill_secondary,
  };
  const items = state.slot_items.filter((s) => s.equip_slot !== slotId);
  const rebuilt: BuildPresetSlotItem = {
    preset_id: state.preset.id,
    equip_slot: updated.equip_slot,
    item_id: updated.item_id,
    item_name: updated.item_name,
    slot_level: updated.slot_level,
    slot_rarity: updated.slot_rarity,
    is_crafted: updated.is_crafted,
    is_masterwork: updated.is_masterwork,
    slot_skill_primary: updated.slot_skill_primary,
    slot_skill_secondary: updated.slot_skill_secondary,
  };
  return fullIntent(state, characterId, {
    slot_items: [...items, rebuilt].map(slotItemInput),
  });
}

export type AbilityBar = "primary" | "secondary" | "sidebar";

export function setAbilityIntent(
  state: PresetAggregate,
  characterId: string,
  bar: AbilityBar,
  slotPosition: number,
  abilityId: number,
  abilityName: string | null,
): SavePresetFullInput {
  const abilities = state.abilities
    .filter(
      (a) =>
        !(a.bar === bar && a.slot_position === slotPosition) &&
        !(a.bar === bar && a.ability_id === abilityId),
    )
    .concat([
      {
        id: -Date.now(),
        preset_id: state.preset.id,
        bar,
        slot_position: slotPosition,
        ability_id: abilityId,
        ability_name: abilityName,
      },
    ]);
  return fullIntent(state, characterId, {
    abilities: abilities.map(abilityInput),
  });
}

export function clearAbilitySlotIntent(
  state: PresetAggregate,
  characterId: string,
  bar: AbilityBar,
  slotPosition: number,
): SavePresetFullInput {
  const abilities = state.abilities.filter(
    (a) => !(a.bar === bar && a.slot_position === slotPosition),
  );
  return fullIntent(state, characterId, {
    abilities: abilities.map(abilityInput),
  });
}

export function clearBarIntent(
  state: PresetAggregate,
  characterId: string,
  bar: AbilityBar,
): SavePresetFullInput {
  const abilities = state.abilities.filter((a) => a.bar !== bar);
  return fullIntent(state, characterId, {
    abilities: abilities.map(abilityInput),
  });
}

export function removeAbilityIntent(
  state: PresetAggregate,
  characterId: string,
  ability: BuildPresetAbility,
): SavePresetFullInput | null {
  // Match by reference first, then natural key (bar + position +
  // ability id): a queued write runs after a predecessor save replaced
  // the row objects. An absent target must not commit an unchanged aggregate.
  const target =
    state.abilities.find((a) => a === ability) ??
    state.abilities.find(
      (a) =>
        a.bar === ability.bar &&
        a.slot_position === ability.slot_position &&
        a.ability_id === ability.ability_id,
    );
  if (!target) return null;
  const abilities = state.abilities.filter((a) => a !== target);
  return fullIntent(state, characterId, {
    abilities: abilities.map(abilityInput),
  });
}

export function addCpRecipeIntent(
  state: PresetAggregate,
  characterId: string,
  equipSlot: string,
  recipe: {
    recipe_id: number;
    recipe_name: string;
    cp_cost: number;
    effect_type: string;
    effect_key: string;
  },
): SavePresetFullInput {
  const slotRecipes = state.cp_recipes.filter(
    (r) => r.equip_slot === equipSlot,
  );
  const recipes: BuildPresetCpRecipe[] = [
    ...state.cp_recipes,
    {
      id: 0,
      preset_id: state.preset.id,
      equip_slot: equipSlot,
      recipe_id: recipe.recipe_id,
      recipe_name: recipe.recipe_name,
      cp_cost: recipe.cp_cost,
      effect_type: recipe.effect_type,
      effect_key: recipe.effect_key,
      // max+1 over the slot's current recipes (not slot count). Note a queued
      // remove-max-then-add reuses the removed order — natural-key matching
      // includes sort_order, so exact-duplicate recipes would collide there.
      sort_order: Math.max(0, ...slotRecipes.map((r) => r.sort_order)) + 1,
    },
  ];
  return fullIntent(state, characterId, {
    cp_recipes: recipes.map(cpRecipeInput),
  });
}

export function removeCpRecipeIntent(
  state: PresetAggregate,
  characterId: string,
  recipe: BuildPresetCpRecipe,
): SavePresetFullInput | null {
  // Match by reference or natural key (slot + recipe + sort order, which
  // survives the row-object replacement of a predecessor save). An absent
  // target must not commit an unchanged aggregate with an updated_at bump.
  const target =
    state.cp_recipes.find((r) => r === recipe) ??
    state.cp_recipes.find(
      (r) =>
        r.equip_slot === recipe.equip_slot &&
        r.recipe_id === recipe.recipe_id &&
        r.sort_order === recipe.sort_order,
    );
  if (!target) return null;
  const recipes = state.cp_recipes.filter((r) => r !== target);
  return fullIntent(state, characterId, {
    cp_recipes: recipes.map(cpRecipeInput),
  });
}

/** Rebuild chosen slots' items and mods from the picker, leaving untouched
 * slots exactly as stored (including their masterwork flag). */
export function applyEquippedGearIntent(
  state: PresetAggregate,
  characterId: string,
  selections: EquippedSelection[],
): SavePresetFullInput {
  const targetSlots = new Set(selections.map((s) => s.equip_slot));
  const prior = new Map(
    state.slot_items.map((s) => [s.equip_slot, s] as const),
  );
  const keptItems = state.slot_items
    .filter((s) => !targetSlots.has(s.equip_slot))
    .map(slotItemInput);
  const newItems = selections.map(
    ({ equip_slot, item }): SaveSlotItemInput => ({
      equip_slot,
      item_id: item.item_id,
      item_name: item.item_name,
      slot_level: item.slot_level,
      slot_rarity: item.slot_rarity,
      is_crafted: item.is_crafted,
      is_masterwork:
        prior.get(equip_slot)?.item_id === item.item_id &&
        item.slot_rarity === "Legendary"
          ? (prior.get(equip_slot)?.is_masterwork ?? false)
          : false,
      slot_skill_primary: prior.get(equip_slot)?.slot_skill_primary ?? null,
      slot_skill_secondary: prior.get(equip_slot)?.slot_skill_secondary ?? null,
    }),
  );
  const keptMods = state.mods
    .filter((m) => !targetSlots.has(m.equip_slot))
    .map(modInput);
  const newMods: BuildPresetModInput[] = [];
  for (const { equip_slot, item } of selections) {
    item.mods.forEach((mod, i) => {
      newMods.push({
        equip_slot,
        power_name: mod.power_name,
        tier: mod.tier,
        is_augment: mod.is_augment,
        sort_order: i,
      });
    });
  }
  return fullIntent(state, characterId, {
    slot_items: [...keptItems, ...newItems],
    mods: [...keptMods, ...newMods],
  });
}

export function updatePresetFieldsIntent(
  state: PresetAggregate,
  characterId: string,
  updates: Partial<
    Pick<
      BuildPreset,
      | "name"
      | "skill_primary"
      | "skill_secondary"
      | "target_level"
      | "target_rarity"
      | "notes"
    >
  >,
): SavePresetFullInput {
  return fullIntent(state, characterId, { preset: updates });
}
