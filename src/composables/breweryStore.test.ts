/**
 * Store-level pins for the brewery store: selection state, manual discovery
 * add/delete, identity-guarded loads, power-info batching, and combo/effect
 * derivations.
 * Run: `node --test src/composables/breweryStore.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { createPinia, setActivePinia } from "pinia";
import { installBackend, setupSettings } from "./storeTestHarness.ts";
import type {
  BrewingDiscovery,
  BrewingRecipe,
  TsysPowerInfo,
} from "../types/gameData/brewing.ts";

const { useBreweryStore } = await import("../stores/breweryStore.ts");

function recipe(over: Partial<BrewingRecipe> = {}): BrewingRecipe {
  return {
    recipe_id: 1,
    name: "Amber Ale",
    internal_name: "AmberAleInternal",
    description: null,
    icon_id: null,
    category: "Beer",
    skill_level_req: 1,
    xp: 10,
    xp_first_time: null,
    xp_drop_off_level: null,
    usage_delay_message: null,
    fixed_ingredients: [],
    variable_slots: [],
    brew_item_effect: null,
    result_item_id: null,
    ...over,
  };
}

function discovery(over: Partial<BrewingDiscovery> = {}): BrewingDiscovery {
  return {
    id: 1,
    character: "Alice",
    recipe_id: 1,
    ingredient_ids: [10, 20],
    power: "Power",
    power_tier: 1,
    effect_label: null,
    race_restriction: null,
    item_name: null,
    first_seen_at: "",
    last_seen_at: "",
    ...over,
  };
}

function powerInfo(over: Partial<TsysPowerInfo> = {}): TsysPowerInfo {
  return {
    internal_name: "Power",
    skill: null,
    prefix: null,
    suffix: null,
    slots: [],
    tier_effects: [],
    tier_effects_structured: [],
    icon_id: null,
    ...over,
  };
}

function freshStore() {
  setActivePinia(createPinia());
  return useBreweryStore();
}

describe("breweryStore selection", () => {
  it("selecting a recipe clears the effect and selecting an effect clears the recipe", () => {
    const store = freshStore();
    store.selectRecipe(12);
    assert.equal(store.selectedRecipeId, 12);
    store.selectEffect("PowerA");
    assert.equal(store.selectedEffect, "PowerA");
    assert.equal(store.selectedRecipeId, null);

    store.selectRecipe(12);
    assert.equal(store.selectedRecipeId, 12);
    assert.equal(store.selectedEffect, null);

    store.clearSelection();
    assert.equal(store.selectedRecipeId, null);

    store.selectEffect("PowerB");
    store.clearEffectSelection();
    assert.equal(store.selectedEffect, null);
  });
});

describe("breweryStore discovery mutations", () => {
  it("addManualDiscovery replaces an existing id in place", async () => {
    const backend = installBackend({
      add_brewing_discovery_manual: (args) =>
        discovery({
          id: 10,
          recipe_id: Number(args.recipeId),
          ingredient_ids: args.ingredientIds as number[],
          effect_label: args.effectLabel as string | null,
        }),
    });
    const store = freshStore();
    store.discoveries = [
      discovery({ id: 10, ingredient_ids: [1, 2] }),
      discovery({ id: 5, ingredient_ids: [3, 4] }),
    ];

    const replaced = await store.addManualDiscovery(
      "Alice",
      1,
      [7, 8],
      "Label",
    );
    assert.equal(replaced?.id, 10);
    const firstCall = backend.calls.find(
      (c) => c.cmd === "add_brewing_discovery_manual",
    );
    assert.deepEqual(firstCall?.args, {
      character: "Alice",
      recipeId: 1,
      ingredientIds: [7, 8],
      effectLabel: "Label",
    });
    assert.deepEqual(
      store.discoveries.map((d) => d.id),
      [10, 5],
    );
    assert.deepEqual(store.discoveries[0].ingredient_ids, [7, 8]);
  });

  it("addManualDiscovery unshifts a brand-new discovery and reports errors", async () => {
    let fail = false;
    let nextId = 20;
    installBackend({
      add_brewing_discovery_manual: () => {
        if (fail) throw new Error("add failed");
        return discovery({ id: nextId++ });
      },
    });
    const store = freshStore();
    store.discoveries = [discovery({ id: 1 })];

    const added = await store.addManualDiscovery("Alice", 1, [1, 2]);
    assert.equal(added?.id, 20);
    assert.deepEqual(
      store.discoveries.map((d) => d.id),
      [20, 1],
    );

    fail = true;
    assert.equal(await store.addManualDiscovery("Alice", 1, [1, 2]), null);
    assert.equal(store.error, "Add failed: Error: add failed");
    assert.deepEqual(
      store.discoveries.map((d) => d.id),
      [20, 1],
    );
  });

  it("deleteDiscovery removes only the deleted id and preserves state on failure", async () => {
    let fail = false;
    const backend = installBackend({
      delete_brewing_discovery: () => {
        if (fail) throw new Error("delete failed");
        return null;
      },
    });
    const store = freshStore();
    store.discoveries = [
      discovery({ id: 1 }),
      discovery({ id: 2 }),
      discovery({ id: 3 }),
    ];

    await store.deleteDiscovery(2);
    assert.deepEqual(
      store.discoveries.map((d) => d.id),
      [1, 3],
    );
    assert.deepEqual(backend.calls.at(-1), {
      cmd: "delete_brewing_discovery",
      args: { discoveryId: 2 },
    });

    fail = true;
    await store.deleteDiscovery(1);
    assert.deepEqual(backend.calls.at(-1), {
      cmd: "delete_brewing_discovery",
      args: { discoveryId: 1 },
    });
    assert.equal(store.error, "Delete failed: Error: delete failed");
    assert.deepEqual(
      store.discoveries.map((d) => d.id),
      [1, 3],
    );
  });
});

describe("breweryStore backend loads", () => {
  it("loadDiscoveries installs rows and batches only missing power info keys", async () => {
    const backend = installBackend({
      get_brewing_discoveries: () => [
        discovery({ id: 1, power: "Power", power_tier: 1 }),
        discovery({ id: 2, power: "Power", power_tier: 2 }),
        discovery({ id: 3, power: "Other", power_tier: 1 }),
      ],
      get_tsys_power_info_batch: (args) => {
        const powers = args.powers as [string, number][];
        const out: Record<string, TsysPowerInfo> = {};
        for (const [power, tier] of powers) {
          out[`${power}:${tier}`] = powerInfo({ internal_name: power });
        }
        return out;
      },
    });
    setupSettings("Alice");
    const store = useBreweryStore();
    store.powerInfoMap = new Map([
      ["Power:1", powerInfo({ internal_name: "Cached" })],
    ]);

    await store.loadDiscoveries("Alice");
    assert.deepEqual(
      store.discoveries.map((d) => d.id),
      [1, 2, 3],
    );
    const batch = backend.calls.find(
      (c) => c.cmd === "get_tsys_power_info_batch",
    );
    assert.deepEqual(batch?.args.powers, [
      ["Power", 2],
      ["Other", 1],
    ]);
    assert.equal(store.powerInfoMap.get("Power:1")?.internal_name, "Cached");
    assert.equal(store.powerInfoMap.get("Power:2")?.internal_name, "Power");
    assert.equal(store.powerInfoMap.get("Other:1")?.internal_name, "Other");
  });

  it("loadDiscoveries drops rows for a stale character identity", async () => {
    const backend = installBackend({
      get_brewing_discoveries: () => [discovery({ id: 99 })],
      get_tsys_power_info_batch: () => ({}),
    });
    setupSettings("Alice");
    const store = useBreweryStore();
    store.discoveries = [discovery({ id: 1 })];

    await store.loadDiscoveries("Bob");
    assert.deepEqual(
      store.discoveries.map((d) => d.id),
      [1],
    );
    assert.equal(
      backend.calls.some((c) => c.cmd === "get_tsys_power_info_batch"),
      false,
    );
  });

  it("loadBrewingData loads once and records errors without marking loaded", async () => {
    let fail = false;
    const backend = installBackend({
      get_brewing_recipes: () => {
        if (fail) throw new Error("load failed");
        return [recipe({ recipe_id: 1 }), recipe({ recipe_id: 2 })];
      },
      get_brewing_ingredients: () => [
        {
          item_id: 10,
          name: "Hops",
          internal_name: null,
          icon_id: null,
          brewing_keywords: [],
        },
      ],
    });
    const store = freshStore();

    await store.loadBrewingData();
    assert.equal(store.loaded, true);
    assert.equal(store.loading, false);
    assert.equal(store.recipes.length, 2);
    assert.equal(store.ingredients.length, 1);
    assert.equal(store.recipeById.get(2)?.name, "Amber Ale");
    assert.equal(store.ingredientById.get(10)?.name, "Hops");

    backend.calls.length = 0;
    await store.loadBrewingData();
    assert.equal(backend.calls.length, 0, "already-loaded store skips IPC");

    const failing = freshStore();
    fail = true;
    await failing.loadBrewingData();
    assert.equal(failing.loaded, false);
    assert.equal(failing.loading, false);
    assert.equal(
      failing.error,
      "Failed to load brewing data: Error: load failed",
    );
  });

  it("onInventoryImported is a no-op before load and rescans when loaded", async () => {
    const backend = installBackend({
      scan_all_snapshots_for_brewing: () => ({
        new_discoveries: 1,
        updated_discoveries: 0,
        total_brewing_items: 1,
      }),
      get_brewing_discoveries: () => [discovery({ id: 42 })],
      get_tsys_power_info_batch: () => ({}),
    });
    setupSettings("Alice");
    const store = useBreweryStore();
    await store.onInventoryImported("Alice");
    assert.equal(backend.calls.length, 0);

    store.loaded = true;
    await store.onInventoryImported("Alice");
    assert.equal(store.discoveries[0].id, 42);
    assert.ok(
      backend.calls.some((c) => c.cmd === "scan_all_snapshots_for_brewing"),
    );
  });
});

describe("breweryStore derived combo and effect stats", () => {
  it("computes deduped, clamped combination progress per recipe and overall", () => {
    const store = freshStore();
    store.recipes = [
      recipe({
        recipe_id: 1,
        variable_slots: [
          {
            keyword: "A",
            description: null,
            valid_item_ids: [1, 2],
            stack_size: 1,
          },
          {
            keyword: "B",
            description: null,
            valid_item_ids: [3, 4, 5],
            stack_size: 1,
          },
        ],
      }),
      recipe({
        recipe_id: 2,
        variable_slots: [
          {
            keyword: "C",
            description: null,
            valid_item_ids: [7],
            stack_size: 1,
          },
        ],
      }),
      recipe({ recipe_id: 3, variable_slots: [] }),
    ];
    store.discoveries = [
      discovery({ id: 1, recipe_id: 1, ingredient_ids: [1, 3] }),
      discovery({ id: 2, recipe_id: 1, ingredient_ids: [3, 1] }),
      discovery({ id: 3, recipe_id: 1, ingredient_ids: [2, 5] }),
      discovery({ id: 4, recipe_id: 1, ingredient_ids: [2, 4] }),
      discovery({ id: 5, recipe_id: 2, ingredient_ids: [7] }),
      discovery({ id: 6, recipe_id: 2, ingredient_ids: [8, 9] }),
    ];

    assert.deepEqual(store.comboStatsByRecipe.get(1), {
      discovered: 3,
      total: 6,
      remaining: 3,
    });
    // Two distinct keys are clamped to the single valid combination.
    assert.deepEqual(store.comboStatsByRecipe.get(2), {
      discovered: 1,
      total: 1,
      remaining: 0,
    });
    assert.equal(store.comboStatsByRecipe.has(3), false);
    assert.deepEqual(store.overallComboStats, {
      discovered: 4,
      total: 7,
      remaining: 3,
    });
  });

  it("filters recipes by category/search and groups effects by power", () => {
    const store = freshStore();
    const recipes = [
      recipe({ recipe_id: 1, name: "Amber Ale", category: "Beer" }),
      recipe({
        recipe_id: 2,
        name: "Bitter Brew",
        internal_name: "BitterInternal",
        category: "Beer",
      }),
      recipe({ recipe_id: 3, name: "Red Wine", category: "Wine" }),
    ];
    store.recipes = recipes;
    assert.deepEqual(
      store.filteredRecipesByCategory.map((g) => ({
        category: g.category,
        ids: g.recipes.map((r) => r.recipe_id),
      })),
      [
        { category: "Beer", ids: [1, 2] },
        { category: "Wine", ids: [3] },
      ],
    );
    assert.equal(store.categoryCounts.get("all"), 3);

    store.searchQuery = " bitterinternal ";
    assert.deepEqual(
      store.filteredRecipesByCategory.flatMap((g) =>
        g.recipes.map((r) => r.recipe_id),
      ),
      [2],
    );
    store.searchQuery = "";
    store.categoryFilter = "Wine";
    assert.deepEqual(
      store.filteredRecipesByCategory.map((g) => g.category),
      ["Wine"],
    );
    assert.equal(store.filteredCount, 1);

    store.discoveries = [
      discovery({ id: 1, power: "Zeta", power_tier: 1 }),
      discovery({
        id: 2,
        power: "Zeta",
        power_tier: 2,
        effect_label: "Zeta Effect",
      }),
      discovery({
        id: 3,
        power: "Alpha",
        race_restriction: "Human",
        effect_label: "Alpha Effect",
      }),
    ];
    store.powerInfoMap = new Map([
      [
        "Zeta:1",
        powerInfo({ tier_effects: ["Grants zeta power"], skill: "Brewing" }),
      ],
    ]);
    assert.deepEqual(
      store.effectEntries.map((e) => ({
        power: e.power,
        label: e.effectLabel,
        count: e.discoveryCount,
      })),
      [
        { power: "Zeta", label: "Zeta Effect", count: 2 },
        { power: "Alpha", label: "Alpha Effect", count: 1 },
      ],
    );
    store.effectSearchQuery = "zeta";
    assert.deepEqual(
      store.filteredEffects.map((e) => e.power),
      ["Zeta"],
    );
    store.effectSearchQuery = "brewing";
    assert.deepEqual(
      store.filteredEffects.map((e) => e.power),
      ["Zeta"],
    );
    store.effectSearchQuery = "missing";
    assert.equal(store.filteredEffects.length, 0);
  });
});
