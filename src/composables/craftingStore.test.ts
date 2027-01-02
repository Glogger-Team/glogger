/**
 * Store-level pins for crafting: slot pinning, ingredient flattening/tree
 * collection, resolver math (crafts, chance buffer, cache), tracking
 * adjustments, project CRUD state, leveling-plan projects, history/stats,
 * and dynamic-item view-preference mutations.
 * Run: `node --test src/composables/craftingStore.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { createPinia, setActivePinia } from "pinia";
import {
  installBackend,
  makeBackendSettings,
  setupSettings,
} from "./storeTestHarness.ts";
import type { RecipeInfo } from "../types/gameData/recipes.ts";
import type { ItemInfo } from "../types/gameData/items.ts";
import type { SkillInfo } from "../types/gameData/skills.ts";
import type {
  CraftingProject,
  CraftingProjectSummary,
  FeeConfig,
  LevelingPlanEntry,
  MaterialAvailability,
  ResolvedIngredient,
} from "../types/crafting.ts";
import type { GameStateRecipe } from "../types/gameState.ts";

const { useCraftingStore } = await import("../stores/craftingStore.ts");
const { useMarketStore } = await import("../stores/marketStore.ts");
const { useGameStateStore } = await import("../stores/gameStateStore.ts");

function recipe(
  over: Partial<RecipeInfo> & { id: number; name: string },
): RecipeInfo {
  return {
    description: null,
    internal_name: null,
    icon_id: null,
    skill: "Crafting",
    skill_level_req: 1,
    ingredients: [],
    costs: [],
    result_items: [],
    reward_skill: null,
    reward_skill_xp: null,
    reward_skill_xp_first_time: null,
    prereq_recipe: null,
    keywords: [],
    ingredient_item_ids: [],
    result_item_ids: [],
    result_effects: [],
    usage_delay: null,
    reward_skill_xp_drop_off_level: null,
    sort_skill: null,
    action_label: null,
    shares_name_with_item_id: null,
    raw_json: {},
    ...over,
  };
}

function itemInfo(
  over: Partial<ItemInfo> & { id: number; name: string },
): ItemInfo {
  return {
    description: null,
    icon_id: null,
    value: null,
    max_stack_size: null,
    keywords: [],
    effect_descs: [],
    internal_name: null,
    food_desc: null,
    equip_slot: null,
    num_uses: null,
    skill_reqs: null,
    behaviors: null,
    bestow_recipes: null,
    bestow_ability: null,
    bestow_quest: null,
    bestow_title: null,
    craft_points: null,
    crafting_target_level: null,
    tsys_profile: null,
    raw_json: {},
    ...over,
  };
}

function skillInfo(
  id: number,
  name: string,
  internalName: string,
  xpTable: string | null,
): SkillInfo {
  return {
    id,
    name,
    internal_name: internalName,
    description: null,
    icon_id: null,
    xp_table: xpTable,
    keywords: [],
    combat: null,
    max_bonus_levels: null,
    parents: [],
    advancement_table: null,
    guest_level_cap: null,
    hide_when_zero: null,
    advancement_hints: null,
    rewards: null,
    reports: null,
    raw_json: {},
  };
}

function gameStateRecipe(
  recipe_id: number,
  completion_count: number,
): GameStateRecipe {
  return {
    recipe_id,
    completion_count,
    last_confirmed_at: "",
    source: "snapshot",
  };
}

function project(over: Partial<CraftingProject> = {}): CraftingProject {
  return {
    id: 1,
    name: "Project",
    notes: "",
    group_name: null,
    fee_config: {
      per_craft_fee: 0,
      material_pct: 0,
      material_pct_basis: "total",
      flat_fee: 0,
    },
    customer_provides: {},
    created_at: "",
    updated_at: "",
    entries: [],
    ...over,
  };
}

function summary(
  id: number,
  name: string,
  groupName: string | null = null,
  entryCount = 1,
): CraftingProjectSummary {
  return {
    id,
    name,
    notes: "",
    group_name: groupName,
    created_at: "",
    updated_at: "",
    entry_count: entryCount,
  };
}

function resolved(over: Partial<ResolvedIngredient> = {}): ResolvedIngredient {
  return {
    item_id: 1,
    item_name: "Item",
    per_craft: 1,
    quantity_needed: 1,
    chance_to_consume: 1,
    expected_quantity: 1,
    is_craftable: false,
    source_recipe_id: null,
    source_recipe_name: null,
    children: [],
    crafts_needed: 0,
    item_keys: [],
    is_dynamic: false,
    ...over,
  };
}

function levelingEntry(
  recipe_id: number,
  recipe_name: string,
  craft_count: number,
): LevelingPlanEntry {
  return {
    recipe_id,
    recipe_name,
    craft_count,
    xp_per_craft: 10,
    xp_first_time: 30,
    total_xp: 30,
    estimated_cost: 0,
  };
}

function freshStore() {
  setActivePinia(createPinia());
  return useCraftingStore();
}

function marketValue(
  item_type_id: number,
  item_name: string,
  market_value: number,
) {
  return {
    server_name: "*",
    item_type_id,
    item_name,
    market_value,
    notes: null,
    updated_at: "",
  };
}

describe("craftingStore pure tree helpers", () => {
  it("pinRecipeSlots replaces keyword slots in order and leaves concrete slots alone", () => {
    installBackend({});
    const store = freshStore();
    const base = recipe({
      id: 1,
      name: "Pinned",
      ingredients: [
        {
          item_id: 100,
          item_keys: [],
          description: "Concrete",
          stack_size: 1,
          chance_to_consume: 1,
        },
        {
          item_id: null,
          item_keys: ["Crystal"],
          description: "Any Crystal",
          stack_size: 2,
          chance_to_consume: 0.5,
        },
        {
          item_id: null,
          item_keys: ["Fish"],
          description: "Any Fish",
          stack_size: 1,
          chance_to_consume: null,
        },
        {
          item_id: null,
          item_keys: ["Herb"],
          description: null,
          stack_size: 1,
          chance_to_consume: null,
        },
      ],
    });

    assert.equal(store.pinRecipeSlots(base, []), base);

    const pinned = store.pinRecipeSlots(base, [111, 222, 333]);
    assert.notEqual(pinned, base);
    assert.equal(pinned.id, 1);
    assert.deepEqual(
      pinned.ingredients.map((ing) => ({
        item_id: ing.item_id,
        item_keys: ing.item_keys,
      })),
      [
        { item_id: 100, item_keys: [] },
        { item_id: 111, item_keys: [] },
        { item_id: 222, item_keys: [] },
        { item_id: 333, item_keys: [] },
      ],
    );
    // Original recipe is untouched.
    assert.deepEqual(base.ingredients[1].item_keys, ["Crystal"]);

    // Fewer pinned ids than keyword slots: trailing slots stay generic.
    const partial = store.pinRecipeSlots(base, [111]);
    assert.deepEqual(
      partial.ingredients.map((ing) => ing.item_id),
      [100, 111, null, null],
    );
    assert.deepEqual(partial.ingredients[2].item_keys, ["Fish"]);
  });

  it("flattenIngredients merges leaf duplicates, recurses intermediates, and keeps dynamic keys", () => {
    installBackend({});
    const store = freshStore();
    const flat = store.flattenIngredients([
      resolved({
        item_id: 1,
        item_name: "Ore",
        quantity_needed: 2,
        expected_quantity: 2,
        chance_to_consume: 1,
      }),
      resolved({
        item_id: 1,
        item_name: "Ore",
        quantity_needed: 3,
        expected_quantity: 4,
        chance_to_consume: 0.5,
      }),
      resolved({
        item_id: null,
        item_name: "Any Crystal",
        quantity_needed: 1,
        expected_quantity: 1,
        is_dynamic: true,
        item_keys: ["Crystal"],
      }),
      resolved({
        item_id: null,
        item_name: "Unkeyed",
        item_keys: [],
        is_dynamic: false,
      }),
      resolved({
        item_id: 2,
        item_name: "Bar",
        source_recipe_id: 5,
        children: [
          resolved({
            item_id: 3,
            item_name: "Ingot",
            quantity_needed: 4,
            expected_quantity: 4,
          }),
        ],
      }),
      resolved({
        item_id: 4,
        item_name: "Stock Covered",
        source_recipe_id: 6,
        children: [],
      }),
      resolved({
        item_id: 5,
        item_name: "Parent",
        source_recipe_id: 7,
        children: [
          resolved({
            item_id: 6,
            item_name: "Child",
            source_recipe_id: 8,
            children: [
              resolved({
                item_id: 3,
                item_name: "Ingot",
                quantity_needed: 1,
                expected_quantity: 1,
              }),
            ],
          }),
        ],
      }),
    ]);

    assert.deepEqual([...flat.keys()].sort(), ["1", "3", "kw:Crystal"]);
    assert.deepEqual(flat.get("1"), {
      key: "1",
      item_id: 1,
      item_name: "Ore",
      quantity: 5,
      chance_to_consume: 1,
      expected_quantity: 6,
      is_dynamic: false,
      item_keys: [],
      is_craftable: false,
    });
    assert.deepEqual(flat.get("3"), {
      key: "3",
      item_id: 3,
      item_name: "Ingot",
      quantity: 5,
      chance_to_consume: 1,
      expected_quantity: 5,
      is_dynamic: false,
      item_keys: [],
      is_craftable: false,
    });
    assert.equal(flat.get("kw:Crystal")?.item_id, null);
    assert.equal(flat.get("kw:Crystal")?.is_dynamic, true);
    assert.deepEqual(flat.get("kw:Crystal")?.item_keys, ["Crystal"]);
  });

  it("collectIntermediates includes stock-satisfied and nested intermediates", () => {
    installBackend({});
    const store = freshStore();
    const intermediates = store.collectIntermediates([
      resolved({
        item_id: 10,
        item_name: "Ingot",
        source_recipe_id: 2,
        source_recipe_name: "Smelt Ingot",
        crafts_needed: 3,
        expected_quantity: 6,
        children: [
          resolved({
            item_id: 11,
            item_name: "Nested",
            source_recipe_id: 3,
            source_recipe_name: null,
            crafts_needed: 1,
            expected_quantity: 2,
            children: [],
          }),
        ],
      }),
      resolved({
        item_id: 12,
        item_name: "Stock Covered",
        source_recipe_id: 4,
        source_recipe_name: "Stock Recipe",
        crafts_needed: 0,
        expected_quantity: 5,
        children: [],
      }),
      resolved({ item_id: null, is_dynamic: true, source_recipe_id: 9 }),
      resolved({ item_id: 13, source_recipe_id: null }),
    ]);
    assert.deepEqual(intermediates, [
      {
        recipe_name: "Smelt Ingot",
        recipe_id: 2,
        item_name: "Ingot",
        item_id: 10,
        crafts_needed: 3,
        quantity_produced: 6,
      },
      {
        recipe_name: "Nested",
        recipe_id: 3,
        item_name: "Nested",
        item_id: 11,
        crafts_needed: 1,
        quantity_produced: 2,
      },
      {
        recipe_name: "Stock Recipe",
        recipe_id: 4,
        item_name: "Stock Covered",
        item_id: 12,
        crafts_needed: 0,
        quantity_produced: 5,
      },
    ]);
  });
});

describe("craftingStore recipe resolver", () => {
  it("computes craft counts, chance buffer, prices, currency, XP, and caches until cleared or keyed differently", async () => {
    installBackend({
      resolve_item: (args) => {
        const id = Number(args.reference);
        return id === 10
          ? itemInfo({ id: 10, name: "Coal", value: 4 })
          : itemInfo({ id: 11, name: "Spark", value: 3 });
      },
      get_recipes_for_item: () => [],
    });
    const store = freshStore();
    const market = useMarketStore();
    market.values = [marketValue(10, "Coal", 5)];

    const steel = recipe({
      id: 1,
      name: "Steel Bar",
      result_items: [{ item_id: 200, stack_size: 2, percent_chance: 100 }],
      ingredients: [
        {
          item_id: 10,
          item_keys: [],
          description: null,
          stack_size: 3,
          chance_to_consume: 1,
        },
        {
          item_id: 11,
          item_keys: [],
          description: null,
          stack_size: 2,
          chance_to_consume: 0.5,
        },
      ],
      costs: [{ currency: "CombatWisdom", price: 5 }],
      reward_skill: "Crafting",
      reward_skill_xp: 10,
    });

    const resolvedRecipe = await store.resolveRecipeIngredients(steel, 5);
    assert.equal(resolvedRecipe.recipe_id, 1);
    assert.equal(resolvedRecipe.recipe_name, "Steel Bar");
    assert.equal(resolvedRecipe.craft_count, 3);
    assert.equal(resolvedRecipe.desired_quantity, 5);
    assert.equal(resolvedRecipe.output_per_craft, 2);
    assert.equal(resolvedRecipe.xp_per_craft, 10);
    assert.equal(resolvedRecipe.xp_first_time, 30);
    assert.equal(resolvedRecipe.total_xp, 30);

    assert.equal(resolvedRecipe.ingredients.length, 2);
    const coal = resolvedRecipe.ingredients[0];
    assert.equal(coal.item_id, 10);
    assert.equal(coal.item_name, "Coal");
    assert.equal(coal.per_craft, 3);
    assert.equal(coal.quantity_needed, 9);
    assert.equal(coal.chance_to_consume, 1);
    assert.equal(coal.expected_quantity, 9);
    const spark = resolvedRecipe.ingredients[1];
    assert.equal(spark.item_name, "Spark");
    assert.equal(spark.quantity_needed, 6);
    assert.equal(spark.expected_quantity, 4); // ceil(6 * 0.5 * 1.1)
    assert.equal(resolvedRecipe.estimated_cost, 69); // 9*5 + 4*6
    assert.deepEqual(resolvedRecipe.currency_costs, [
      { currency: "CombatWisdom", per_craft: 5, total: 15 },
    ]);

    // Cache hit: same inputs return the exact same result object, so market
    // changes are not seen until the cache is invalidated.
    market.values = [marketValue(10, "Coal", 99)];
    const cached = await store.resolveRecipeIngredients(steel, 5);
    assert.equal(cached, resolvedRecipe);
    assert.equal(cached.estimated_cost, 69);

    // Buffer change invalidates the key and re-buffers chance-consumed lines.
    store.consumeBufferPct = 0;
    const unbuffered = await store.resolveRecipeIngredients(steel, 5);
    assert.notEqual(unbuffered, resolvedRecipe);
    assert.equal(unbuffered.ingredients[1].expected_quantity, 3); // 6 * .5
    assert.equal(unbuffered.estimated_cost, 909); // 9*99 + 3*6

    // Explicit cache clear forces a fresh resolution with the new prices.
    store.clearCaches();
    const fresh = await store.resolveRecipeIngredients(steel, 5);
    assert.notEqual(fresh, unbuffered);
    assert.equal(fresh.ingredients[1].expected_quantity, 3);
    assert.equal(fresh.estimated_cost, 909);

    // Item-count quantity 2 and craft-count quantity 2 share the same number
    // but must not collide in the cache: item-count 2 is 1 craft.
    const itemCountTwo = await store.resolveRecipeIngredients(steel, 2);
    assert.equal(itemCountTwo.craft_count, 1);
    assert.equal(itemCountTwo.desired_quantity, 2);
    assert.equal(itemCountTwo.ingredients[0].quantity_needed, 3);

    // Craft-count requests round-trip desired_quantity as crafts * output.
    const byCrafts = await store.resolveRecipeIngredients(
      steel,
      2,
      false,
      new Set(),
      undefined,
      undefined,
      true,
    );
    assert.notEqual(byCrafts, itemCountTwo);
    assert.equal(byCrafts.craft_count, 2);
    assert.equal(byCrafts.desired_quantity, 4);
    assert.equal(byCrafts.ingredients[0].quantity_needed, 6);
    assert.deepEqual(byCrafts.currency_costs, [
      { currency: "CombatWisdom", per_craft: 5, total: 10 },
    ]);
  });

  it("treats null consume chance as exact and scales output by primary drop chance", async () => {
    installBackend({
      resolve_item: () => itemInfo({ id: 10, name: "Coal", value: 4 }),
      get_recipes_for_item: () => [],
    });
    const store = freshStore();
    store.consumeBufferPct = 25;

    const recipeWithChance = recipe({
      id: 2,
      name: "Lucky Mix",
      result_items: [{ item_id: 300, stack_size: 4, percent_chance: 50 }],
      ingredients: [
        {
          item_id: 10,
          item_keys: [],
          description: null,
          stack_size: 1,
          chance_to_consume: null,
        },
      ],
    });
    const out = await store.resolveRecipeIngredients(recipeWithChance, 5);
    // effectiveOutput = 4 * 0.5 = 2 -> ceil(5/2) = 3 crafts; chance null = 1, no buffer.
    assert.equal(out.craft_count, 3);
    assert.equal(out.ingredients[0].quantity_needed, 3);
    assert.equal(out.ingredients[0].expected_quantity, 3);
    assert.equal(out.ingredients[0].chance_to_consume, 1);
    // No market price -> vendor fallback is value * 2 = 8.
    assert.equal(out.estimated_cost, 24);
  });

  it("expands intermediates, consumes intermediate stock, and rolls up child currency costs", async () => {
    installBackend({
      resolve_item: (args) => {
        const id = Number(args.reference);
        return id === 20
          ? itemInfo({ id: 20, name: "Bar", value: 2 })
          : itemInfo({ id: 30, name: "Ore", value: 1 });
      },
      get_recipes_for_item: (args) =>
        Number(args.itemId) === 20
          ? [
              recipe({
                id: 5,
                name: "Smelt",
                result_items: [
                  { item_id: 20, stack_size: 1, percent_chance: 100 },
                ],
                ingredients: [
                  {
                    item_id: 30,
                    item_keys: [],
                    description: null,
                    stack_size: 1,
                    chance_to_consume: 1,
                  },
                ],
                costs: [{ currency: "Mana", price: 2 }],
              }),
            ]
          : [],
    });
    const store = freshStore();
    const parent = recipe({
      id: 4,
      name: "Parent",
      result_items: [{ item_id: 40, stack_size: 1, percent_chance: 100 }],
      ingredients: [
        {
          item_id: 20,
          item_keys: [],
          description: null,
          stack_size: 4,
          chance_to_consume: 1,
        },
      ],
    });

    const expanded = await store.resolveRecipeIngredients(parent, 1, true);
    const bar = expanded.ingredients[0];
    assert.equal(bar.is_craftable, true);
    assert.equal(bar.source_recipe_id, 5);
    assert.equal(bar.source_recipe_name, "Smelt");
    assert.equal(bar.crafts_needed, 4);
    assert.equal(bar.children.length, 1);
    assert.equal(bar.children[0].item_id, 30);
    assert.equal(bar.children[0].quantity_needed, 4);
    assert.deepEqual(expanded.currency_costs, [
      { currency: "Mana", per_craft: 0, total: 8 },
    ]);
    assert.deepEqual(store.collectIntermediates(expanded.ingredients), [
      {
        recipe_name: "Smelt",
        recipe_id: 5,
        item_name: "Bar",
        item_id: 20,
        crafts_needed: 4,
        quantity_produced: 4,
      },
    ]);

    const stock = new Map<number, number>([[20, 1]]);
    const withStock = await store.resolveRecipeIngredients(
      parent,
      1,
      true,
      new Set(),
      undefined,
      stock,
    );
    assert.equal(stock.get(20), 0);
    assert.equal(withStock.ingredients[0].crafts_needed, 3);
    assert.equal(withStock.ingredients[0].children[0].quantity_needed, 3);
    assert.deepEqual(withStock.currency_costs, [
      { currency: "Mana", per_craft: 0, total: 6 },
    ]);
  });
});

describe("craftingStore tracked output adjustments", () => {
  it("starts quick-calc tracking and applies clamped manual adjustments", async () => {
    installBackend({
      resolve_item: () => itemInfo({ id: 100, name: "Apple" }),
    });
    const store = freshStore();
    const applePie = recipe({
      id: 7,
      name: "Apple Pie",
      result_items: [{ item_id: 100, stack_size: 2, percent_chance: 100 }],
    });

    store.adjustTrackedOutput(7, 5); // no tracker -> no-op
    await store.startQuickCalcTracking(applePie, 10);
    assert.equal(store.tracker?.project_id, null);
    assert.equal(store.tracker?.entries.length, 1);
    const entry = store.tracker!.entries[0];
    assert.equal(entry.output_item_name, "Apple");
    assert.equal(entry.output_per_craft, 2);
    assert.equal(entry.target_quantity, 10);
    assert.equal(entry.manual_adjustment, 0);
    assert.equal(entry.crafts_completed, 0);

    entry.detected_output = 5;
    store.adjustTrackedOutput(7, 3);
    assert.equal(entry.manual_adjustment, 3);
    assert.equal(entry.crafts_completed, 4); // floor((5+3)/2)

    store.adjustTrackedOutput(7, -10);
    assert.equal(entry.manual_adjustment, -7);
    assert.equal(entry.crafts_completed, 0); // clamped at zero

    store.adjustTrackedOutput(999, 2); // unknown recipe -> no-op
    assert.equal(entry.manual_adjustment, -7);

    store.clearTracking();
    assert.equal(store.tracker, null);
  });
});

describe("craftingStore project mutations", () => {
  it("loads JSON-encoded project fields and updates active project fields", async () => {
    const fee: FeeConfig = {
      per_craft_fee: 1,
      material_pct: 2,
      material_pct_basis: "total",
      flat_fee: 3,
    };
    let activeRaw: Record<string, unknown> = {
      id: 1,
      name: "Old",
      notes: "n",
      group_name: null,
      fee_config: JSON.stringify(fee),
      customer_provides: JSON.stringify({ A: 2 }),
      created_at: "",
      updated_at: "",
      entries: [],
    };
    const backend = installBackend({
      get_crafting_project: () => activeRaw,
      update_crafting_project: () => null,
      get_crafting_projects: () => [summary(1, "New", "Group")],
    });
    const store = freshStore();

    await store.loadProject(1);
    assert.equal(store.activeGroupName, null);
    assert.deepEqual(store.activeProject?.fee_config, fee);
    assert.deepEqual(store.activeProject?.customer_provides, { A: 2 });

    const newFee: FeeConfig = { ...fee, flat_fee: 9 };
    await store.updateProject(1, "New", "Notes", "Group", newFee, { B: 3 });
    const updateCall = backend.calls.find(
      (c) => c.cmd === "update_crafting_project",
    );
    if (!updateCall) throw new Error("missing update_crafting_project call");
    const input = updateCall.args.input;
    if (!input || typeof input !== "object") {
      throw new Error("missing update_crafting_project input");
    }
    assert.equal("name" in input ? input.name : null, "New");
    assert.equal(
      "fee_config" in input ? input.fee_config : null,
      JSON.stringify(newFee),
    );
    assert.equal(
      "customer_provides" in input ? input.customer_provides : null,
      JSON.stringify({ B: 3 }),
    );
    assert.equal(store.activeProject?.name, "New");
    assert.equal(store.activeProject?.notes, "Notes");
    assert.equal(store.activeProject?.group_name, "Group");
    assert.deepEqual(store.activeProject?.fee_config, newFee);
    assert.deepEqual(store.activeProject?.customer_provides, { B: 3 });
    assert.deepEqual(store.projects, [summary(1, "New", "Group")]);
    assert.equal(activeRaw.id, 1); // raw backend object untouched
  });

  it("deletes active project, selects groups, and filters projects in a group", async () => {
    const backend = installBackend({
      delete_crafting_project: () => null,
      get_crafting_projects: () => [],
    });
    const store = freshStore();
    store.projects = [
      summary(1, "A", "Group One"),
      summary(2, "B", "Group One"),
      summary(3, "C", "Group Two"),
    ];
    assert.deepEqual(
      store.getProjectsInGroup("Group One").map((p) => p.id),
      [1, 2],
    );

    store.selectGroup("Group One");
    assert.equal(store.activeGroupName, "Group One");
    assert.equal(store.activeProject, null);
    store.clearGroupSelection();
    assert.equal(store.activeGroupName, null);

    store.activeProject = project({ id: 2 });
    await store.deleteProject(2);
    assert.equal(store.activeProject, null);
    assert.deepEqual(store.projects, []);
    assert.deepEqual(
      backend.calls.find((c) => c.cmd === "delete_crafting_project"),
      {
        cmd: "delete_crafting_project",
        args: { projectId: 2 },
      },
    );
  });

  it("creates a project from a leveling plan, aggregating craft counts per recipe", async () => {
    const backend = installBackend({
      resolve_recipe: (args) => {
        const id = Number(args.reference);
        return id === 1
          ? recipe({
              id: 1,
              name: "R1",
              result_items: [
                { item_id: 10, stack_size: 2, percent_chance: 100 },
              ],
            })
          : recipe({
              id: 2,
              name: "R2",
              result_items: [
                { item_id: 11, stack_size: 1, percent_chance: 100 },
              ],
            });
      },
      create_crafting_project: () => 42,
      add_project_entry: () => null,
      get_crafting_projects: () => [summary(42, "Level Plan")],
    });
    const store = freshStore();
    store.levelingState = {
      selectedSkill: "Crafting",
      currentLevel: 1,
      bonusLevels: 0,
      snapshotLevel: null,
      xpBuffPercent: 0,
      xpTable: [],
      startingXp: 0,
      planLevels: [
        {
          from_level: 1,
          to_level: 2,
          xp_needed: 100,
          xp_accumulated: 100,
          entries: [
            levelingEntry(1, "R1", 2),
            levelingEntry(1, "R1", 3),
            levelingEntry(2, "R2", 1),
          ],
        },
      ],
    };

    const id = await store.createProjectFromLevelingPlan("Level Plan");
    assert.equal(id, 42);
    const adds = backend.calls.filter((c) => c.cmd === "add_project_entry");
    assert.deepEqual(
      adds.map((c) => c.args.input),
      [
        {
          project_id: 42,
          recipe_id: 1,
          recipe_name: "R1",
          quantity: 10,
          target_stock: null,
          slot_item_ids: null,
        },
        {
          project_id: 42,
          recipe_id: 2,
          recipe_name: "R2",
          quantity: 1,
          target_stock: null,
          slot_item_ids: null,
        },
      ],
    );
  });
});

describe("craftingStore history and stats", () => {
  it("merges completions with resolved recipe data sorted by completions", async () => {
    const backend = installBackend({
      resolve_recipes_batch: () => ({
        Recipe_1: recipe({
          id: 1,
          name: "Recipe One",
          skill: "Cooking",
          reward_skill: "Cooking",
          skill_level_req: 10,
        }),
      }),
    });
    const store = freshStore();
    const gameState = useGameStateStore();
    gameState.recipes = [gameStateRecipe(1, 5), gameStateRecipe(2, 10)];

    const history = await store.getCraftingHistory();
    assert.deepEqual(history, [
      {
        recipe_key: "Recipe_2",
        recipe_name: "Recipe_2",
        completions: 10,
        skill: null,
        reward_skill: null,
        skill_level_req: null,
      },
      {
        recipe_key: "Recipe_1",
        recipe_name: "Recipe One",
        completions: 5,
        skill: "Cooking",
        reward_skill: "Cooking",
        skill_level_req: 10,
      },
    ]);
    const batchCall = backend.calls.find(
      (c) => c.cmd === "resolve_recipes_batch",
    );
    assert.deepEqual(batchCall?.args, {
      references: ["Recipe_1", "Recipe_2"],
    });

    gameState.recipes = [];
    backend.calls.length = 0;
    assert.deepEqual(await store.getCraftingHistory(), []);
    assert.equal(backend.calls.length, 0);
  });

  it("computes per-skill crafting stats with completion percentages", async () => {
    const backend = installBackend({
      get_all_skills: () => [
        skillInfo(1, "Cooking", "CookingInternal", "[1,2,3]"),
        skillInfo(2, "No Table", "NoTableInternal", null),
      ],
      get_recipes_for_skills: () => ({
        Cooking: [
          recipe({ id: 1, name: "R1", reward_skill: "Cooking" }),
          recipe({ id: 2, name: "R2", reward_skill: "Cooking" }),
          recipe({ id: 3, name: "R3", reward_skill: "Other" }),
        ],
      }),
    });
    const store = freshStore();
    const gameState = useGameStateStore();
    gameState.recipes = [gameStateRecipe(1, 3)];

    const stats = await store.getSkillCraftingStats();
    assert.deepEqual(
      backend.calls.find((c) => c.cmd === "get_recipes_for_skills")?.args,
      { skills: ["Cooking"] },
    );
    assert.deepEqual(stats, [
      {
        skill_name: "Cooking",
        total_recipes: 2,
        crafted_recipes: 1,
        total_completions: 3,
        uncrafted_count: 1,
        completion_percent: 50,
      },
    ]);
  });
});

describe("craftingStore material availability and dynamic prefs", () => {
  it("reads and persists dynamic-item disabled sets with exact patch payloads", async () => {
    const backend1 = installBackend({
      save_settings_patch: () =>
        makeBackendSettings({
          revision: 1,
          active_character_name: "Alice",
          active_server_name: "Dreva",
          view_preferences: { dynamicItems: { Crystal: [5, 6, 7] } },
        }),
    });
    const first = setupSettings("Alice", {
      view_preferences: { dynamicItems: { Crystal: [5, 6] } },
    });
    assert.equal(first.settings.activeCharacterName, "Alice");
    const store1 = useCraftingStore();
    assert.deepEqual(
      [...store1.getDynamicItemDisabledSet("Crystal")].sort(),
      [5, 6],
    );
    assert.equal(store1.getDynamicItemDisabledSet("Unknown").size, 0);

    await store1.setDynamicItemDisabled("Crystal", 7, true);
    assert.equal(backend1.calls.length, 1);
    assert.deepEqual(backend1.calls[0], {
      cmd: "save_settings_patch",
      args: {
        patch: { view_preferences: { dynamicItems: { Crystal: [5, 6, 7] } } },
        expectedRevision: 0,
      },
    });
    assert.deepEqual(
      [...store1.getDynamicItemDisabledSet("Crystal")].sort(),
      [5, 6, 7],
    );

    const backend2 = installBackend({
      save_settings_patch: () =>
        makeBackendSettings({
          revision: 1,
          active_character_name: "Alice",
          active_server_name: "Dreva",
          view_preferences: { dynamicItems: { Crystal: [5, 6], Herb: [1, 2] } },
        }),
    });
    setupSettings("Alice", {
      view_preferences: { dynamicItems: { Crystal: [5, 6] } },
    });
    const store2 = useCraftingStore();
    await store2.setAllDynamicItems("Herb", [1, 2], true);
    assert.equal(backend2.calls.length, 1);
    assert.deepEqual(backend2.calls[0], {
      cmd: "save_settings_patch",
      args: {
        patch: {
          view_preferences: {
            dynamicItems: { Crystal: [5, 6], Herb: [1, 2] },
          },
        },
        expectedRevision: 0,
      },
    });
    assert.deepEqual(
      [...store2.getDynamicItemDisabledSet("Herb")].sort(),
      [1, 2],
    );

    // Re-enabling a previously disabled item removes it from the stored list.
    const backend3 = installBackend({
      save_settings_patch: () =>
        makeBackendSettings({
          revision: 1,
          active_character_name: "Alice",
          active_server_name: "Dreva",
          view_preferences: { dynamicItems: { Crystal: [5] } },
        }),
    });
    setupSettings("Alice", {
      view_preferences: { dynamicItems: { Crystal: [5, 7] } },
    });
    const store3 = useCraftingStore();
    await store3.setDynamicItemDisabled("Crystal", 7, false);
    assert.equal(backend3.calls.length, 1);
    assert.deepEqual(backend3.calls[0], {
      cmd: "save_settings_patch",
      args: {
        patch: { view_preferences: { dynamicItems: { Crystal: [5] } } },
        expectedRevision: 0,
      },
    });
    assert.deepEqual(
      [...store3.getDynamicItemDisabledSet("Crystal")].sort(),
      [5],
    );
  });

  it("checks concrete and dynamic material availability with shortfall math", async () => {
    const backend = installBackend({
      check_material_availability: (args) => {
        const ids = args.itemTypeIds as number[];
        const rows: MaterialAvailability[] = ids.map((id) => ({
          item_type_id: id,
          item_name: `Item ${id}`,
          inventory_quantity: id === 10 ? 2 : 1,
          storage_quantity: id === 10 ? 3 : 0,
          vault_breakdown:
            id === 10 ? [{ vault_name: "Vault", quantity: 3 }] : [],
          total_available: id === 10 ? 5 : 1,
        }));
        return rows;
      },
      resolve_items_batch: () => ({
        "10": itemInfo({ id: 10, name: "Ore", value: 4 }),
        "20": itemInfo({ id: 20, name: "Crystal A", value: 2 }),
        "21": itemInfo({ id: 21, name: "Crystal B", value: 2 }),
      }),
      get_vendor_purchasable_item_ids: () => [],
      get_items_by_keyword: () => [
        itemInfo({ id: 20, name: "Crystal A" }),
        itemInfo({ id: 21, name: "Crystal B" }),
      ],
    });
    setupSettings("Alice");
    const store = useCraftingStore();
    const flat = new Map([
      [
        "10",
        {
          key: "10",
          item_id: 10,
          item_name: "Ore",
          quantity: 4,
          chance_to_consume: 1,
          expected_quantity: 8,
          is_dynamic: false,
          item_keys: [],
          is_craftable: false,
        },
      ],
      [
        "kw:Crystal",
        {
          key: "kw:Crystal",
          item_id: null,
          item_name: "Any Crystal",
          quantity: 2,
          chance_to_consume: 1,
          expected_quantity: 5,
          is_dynamic: true,
          item_keys: ["Crystal"],
          is_craftable: false,
        },
      ],
    ]);
    const needs = await store.checkMaterialAvailability(flat);
    assert.ok(
      backend.calls.some((c) => c.cmd === "check_material_availability"),
    );
    assert.deepEqual(
      backend.calls.find((c) => c.cmd === "get_items_by_keyword")?.args,
      { keyword: "Crystal" },
    );
    assert.deepEqual(
      needs.map((n) => ({
        id: n.item_id,
        name: n.item_name,
        shortfall: n.shortfall,
        inv: n.inventory_have,
        storage: n.storage_have,
        isDynamic: n.is_dynamic ?? false,
      })),
      [
        {
          id: 0,
          name: "Any Crystal",
          shortfall: 3, // 5 needed - (1 + 1) across enabled crystals
          inv: 2,
          storage: 0,
          isDynamic: true,
        },
        {
          id: 10,
          name: "Ore",
          shortfall: 3, // 8 needed - 5 owned
          inv: 2,
          storage: 3,
          isDynamic: false,
        },
      ],
    );
    const ore = needs.find((n) => n.item_id === 10);
    assert.equal(ore?.unit_price, 8); // value 4 -> vendor fallback 8
    assert.equal(ore?.vendor_price, null); // not vendor-purchasable
  });
});
