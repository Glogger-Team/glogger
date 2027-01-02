/**
 * Store-level pins for Cook's Helper: selection toggles, helpful/filtered
 * recipe derivation, fresh-slate/clear resets, loaded state, and project
 * creation mutations.
 * Run: `node --test src/composables/cooksHelperStore.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { createPinia, setActivePinia } from "pinia";
import { installBackend, type BackendHandler } from "./storeTestHarness.ts";
import type { RecipeInfo } from "../types/gameData/recipes.ts";
import type { FoodItem } from "../types/gourmand.ts";
import type { MaterialNeed } from "../types/crafting.ts";

const { useCooksHelperStore } = await import("../stores/cooksHelperStore.ts");
const { useGameStateStore } = await import("../stores/gameStateStore.ts");

function food(
  item_id: number,
  name: string,
  over: Partial<FoodItem> = {},
): FoodItem {
  return {
    item_id,
    name,
    icon_id: null,
    food_category: "Meal",
    food_level: 1,
    gourmand_req: null,
    effect_descs: [],
    keywords: [],
    value: null,
    source_kinds: ["crafted"],
    craft_skills: ["Cooking"],
    ...over,
  };
}

function recipe(
  id: number,
  name: string,
  resultIds: number[],
  over: Partial<RecipeInfo> = {},
): RecipeInfo {
  return {
    id,
    name,
    description: null,
    internal_name: null,
    icon_id: null,
    skill: "Cooking",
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
    result_item_ids: resultIds,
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

function need(shortfall: number, vendorPrice: number | null): MaterialNeed {
  return {
    item_id: 1,
    item_name: "Item",
    quantity_needed: 1,
    inventory_have: 0,
    storage_have: 0,
    vault_breakdown: [],
    shortfall,
    vendor_price: vendorPrice,
    unit_price: null,
    is_craftable: false,
  };
}

function freshStore() {
  setActivePinia(createPinia());
  return useCooksHelperStore();
}

async function seededStore(
  foods: FoodItem[],
  recipes: RecipeInfo[],
  extraHandlers: Record<string, BackendHandler> = {},
) {
  installBackend({
    get_all_foods: () => foods,
    get_recipes_producing_items: () => recipes,
    ...extraHandlers,
  });
  const store = freshStore();
  await store.startFresh();
  return store;
}

describe("cooksHelperStore selection", () => {
  it("toggles selection membership and count", () => {
    installBackend({});
    const store = freshStore();
    store.toggleSelection(1);
    store.toggleSelection(2);
    assert.deepEqual([...store.selectedRecipeIds], [1, 2]);
    assert.equal(store.selectionCount, 2);
    store.toggleSelection(1);
    assert.deepEqual([...store.selectedRecipeIds], [2]);
    assert.equal(store.selectionCount, 1);
  });

  it("selectAll selects the filtered recipe ids and deselectAll clears them", async () => {
    const store = await seededStore(
      [food(10, "Apple"), food(11, "Bread")],
      [
        recipe(1, "Apple Pie", [10], { skill: "Cooking" }),
        recipe(2, "Bread", [11], { skill: "Baking" }),
      ],
    );

    store.selectAll();
    assert.deepEqual([...store.selectedRecipeIds], [1, 2]);

    store.deselectAll();
    assert.equal(store.selectedRecipeIds.size, 0);

    store.filterSkill = "Baking";
    store.selectAll();
    assert.deepEqual([...store.selectedRecipeIds], [2]);
  });
});

describe("cooksHelperStore recipe derivation", () => {
  it("builds helpful recipes from uneaten foods and the learned-key gate", async () => {
    const store = await seededStore(
      [food(10, "EatenApple"), food(11, "Fresh")],
      [
        recipe(1, "Eaten Pie", [10]),
        recipe(2, "Fresh Dishes", [11, 12]),
        recipe(3, "Fresh Again", [11]),
      ],
    );
    store.importedEatenNames = new Set(["EatenApple"]);

    assert.deepEqual(
      store.helpfulRecipes.map((h) => h.recipe.id),
      [2, 3],
    );
    assert.equal(store.helpfulRecipes[0].food.name, "Fresh");
    assert.equal(
      store.helpfulRecipes.every((h) => h.recipe.id !== 1),
      true,
    );

    // With a non-empty learned set only learned recipes survive.
    const gameState = useGameStateStore();
    gameState.recipes = [
      {
        recipe_id: 2,
        completion_count: 0,
        last_confirmed_at: "",
        source: "snapshot",
      },
    ];
    assert.deepEqual(
      store.helpfulRecipes.map((h) => h.recipe.id),
      [2],
    );

    gameState.recipes = [];
    assert.deepEqual(
      store.helpfulRecipes.map((h) => h.recipe.id),
      [2, 3],
    );
  });

  it("applies skill, availability, search, and sort modes", async () => {
    const store = await seededStore(
      [
        food(12, "Cake", { food_level: 2 }),
        food(10, "Apple", { food_level: 3 }),
        food(11, "Bread", { food_level: 1 }),
      ],
      [
        // Insertion order (2,1,3) differs from food-name [1,2,3], skill-level
        // [3,2,1], and food-level [2,3,1] sorted outputs so each sort branch
        // is independently pinned.
        recipe(2, "Alpha", [11], { skill: "Baking", skill_level_req: 2 }),
        recipe(1, "Zeta", [10], { skill: "Cooking", skill_level_req: 5 }),
        recipe(3, "Mid", [12], { skill: "Cooking", skill_level_req: 1 }),
      ],
    );

    const ids = () => store.filteredRecipes.map((h) => h.recipe.id);
    assert.deepEqual(ids(), [1, 2, 3]); // apple, bread, cake by food name

    store.filterSkill = "Cooking";
    assert.deepEqual(ids(), [1, 3]);
    store.filterSkill = "all";

    store.searchQuery = "mid";
    assert.deepEqual(ids(), [3]);
    store.searchQuery = "bread";
    assert.deepEqual(ids(), [2]);
    store.searchQuery = "";

    store.sortMode = "skill-level";
    assert.deepEqual(ids(), [3, 2, 1]);
    store.sortMode = "food-level";
    assert.deepEqual(ids(), [2, 3, 1]);
    store.sortMode = "name";
    assert.deepEqual(ids(), [1, 2, 3]);

    store.materialNeedsMap = new Map([
      [1, [need(0, null)]],
      [2, [need(3, null)]],
      [3, [need(2, 5)]],
    ]);
    store.filterAvailability = "can-craft";
    assert.deepEqual(ids(), [1, 3]);
    store.filterAvailability = "missing-materials";
    assert.deepEqual(ids(), [2]);

    // Recipes without a checked material map count as missing-materials.
    store.materialNeedsMap = new Map<number, MaterialNeed[]>([
      [1, [need(0, null)]],
    ]);
    assert.deepEqual(ids(), [2, 3]);
  });

  it("derives available skills and summary stats", async () => {
    const store = await seededStore(
      [food(10, "Apple"), food(11, "Bread")],
      [
        recipe(1, "A", [11], { skill: "Baking" }),
        recipe(2, "B", [11], { skill: "Cooking" }),
        recipe(3, "C", [11], { skill: null }),
      ],
    );
    store.importedEatenNames = new Set(["Apple"]);
    assert.deepEqual(store.availableSkills, ["Baking", "Cooking"]);
    assert.deepEqual(store.stats, {
      totalFoods: 2,
      eaten: 1,
      uneaten: 1,
      craftable: 3,
    });
  });
});

describe("cooksHelperStore freshness and project mutations", () => {
  it("tryAutoImport hydrates eaten names and food/recipe data", async () => {
    const backend = installBackend({
      import_latest_gourmand_report: () => ({ foods_imported: 2 }),
      get_gourmand_eaten_foods: () => [
        { name: "Apple", count: 1, manually_marked: false },
        { name: "Bread", count: 2, manually_marked: true },
      ],
      get_all_foods: () => [food(12, "Cake")],
      get_recipes_producing_items: () => [recipe(1, "Cake", [12])],
    });
    const store = freshStore();
    await store.tryAutoImport();
    assert.deepEqual([...store.importedEatenNames].sort(), ["Apple", "Bread"]);
    assert.equal(store.loading, false);
    assert.equal(store.uneatenFoods.length, 1);
    assert.equal(
      backend.calls.filter((c) => c.cmd === "get_gourmand_eaten_foods").length,
      1,
    );
  });

  it("startFresh resets selection and loads foods/recipes", async () => {
    const backend = installBackend({
      get_all_foods: () => [food(10, "Apple"), food(11, "Bread")],
      get_recipes_producing_items: () => [
        recipe(1, "Apple Pie", [10]),
        recipe(2, "Bread", [11]),
      ],
    });
    const store = freshStore();
    store.importedEatenNames = new Set(["Eaten"]);
    store.selectedRecipeIds = new Set([1]);
    store.materialNeedsMap = new Map([[1, [need(1, null)]]]);

    await store.startFresh();
    assert.equal(store.isImported, true);
    assert.equal(store.importedEatenNames.size, 0);
    assert.equal(store.uneatenFoods.length, 2);
    assert.equal(store.helpfulRecipes.length, 2);
    assert.equal(store.selectedRecipeIds.size, 0);
    assert.equal(store.materialNeedsMap.size, 0);
    assert.equal(store.loading, false);
    assert.equal(store.error, null);
    const recipeCall = backend.calls.find(
      (c) => c.cmd === "get_recipes_producing_items",
    );
    assert.deepEqual(recipeCall?.args, { itemIds: [10, 11] });
  });

  it("startFresh records load failures and clear resets state", async () => {
    installBackend({
      get_all_foods: () => {
        throw new Error("foods failed");
      },
    });
    const store = freshStore();
    await store.startFresh();
    assert.equal(store.error, "Error: foods failed");
    assert.equal(store.loading, false);
    assert.equal(store.isImported, true);

    store.filterSkill = "Baking";
    store.error = "stale";
    store.clear();
    assert.equal(store.isImported, false);
    assert.equal(store.importedEatenNames.size, 0);
    assert.equal(store.uneatenFoods.length, 0);
    assert.equal(store.selectedRecipeIds.size, 0);
    assert.equal(store.materialNeedsMap.size, 0);
    assert.equal(store.error, null);
    // Filter controls are view state and survive clear().
    assert.equal(store.filterSkill, "Baking");
  });

  it("addToProject adds only selected helpful recipes and clears selection", async () => {
    const store = await seededStore(
      [food(10, "Apple"), food(11, "Bread")],
      [recipe(1, "R1", [10]), recipe(2, "R2", [11]), recipe(3, "R3", [10])],
    );
    const backend = installBackend({
      add_project_entry: () => null,
      get_crafting_projects: () => [],
    });
    store.selectedRecipeIds = new Set([1, 3]);
    await store.addToProject(77);
    const adds = backend.calls.filter((c) => c.cmd === "add_project_entry");
    assert.equal(adds.length, 2);
    assert.deepEqual(
      adds.map((c) => c.args.input),
      [
        {
          project_id: 77,
          recipe_id: 1,
          recipe_name: "R1",
          quantity: 1,
          target_stock: null,
          slot_item_ids: null,
        },
        {
          project_id: 77,
          recipe_id: 3,
          recipe_name: "R3",
          quantity: 1,
          target_stock: null,
          slot_item_ids: null,
        },
      ],
    );
    assert.equal(store.selectedRecipeIds.size, 0);
  });

  it("createProjectFromSelection creates the project and adds its entries", async () => {
    const store = await seededStore(
      [food(10, "Apple")],
      [recipe(1, "R1", [10])],
    );
    const backend = installBackend({
      create_crafting_project: () => 55,
      add_project_entry: () => null,
      get_crafting_projects: () => [],
    });
    store.selectedRecipeIds = new Set([1]);

    const id = await store.createProjectFromSelection("My Project");
    assert.equal(id, 55);
    const createCall = backend.calls.find(
      (c) => c.cmd === "create_crafting_project",
    );
    const input = createCall?.args.input;
    if (!input || typeof input !== "object") {
      throw new Error("missing create_crafting_project input");
    }
    assert.equal("name" in input ? input.name : undefined, "My Project");
    assert.equal("group_name" in input ? input.group_name : undefined, null);
    const addCall = backend.calls.find((c) => c.cmd === "add_project_entry");
    const addInput = addCall?.args.input;
    if (!addInput || typeof addInput !== "object") {
      throw new Error("missing add_project_entry input");
    }
    assert.equal(
      "project_id" in addInput ? addInput.project_id : undefined,
      55,
    );
    assert.equal(store.selectedRecipeIds.size, 0);
  });
});
