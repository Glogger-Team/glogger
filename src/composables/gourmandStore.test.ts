/**
 * Store-level pins for the gourmand store: eaten-food loading/toggling,
 * filters, sorting, selection state, and uneaten export formatting.
 * Run: `node --test src/composables/gourmandStore.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { createPinia, setActivePinia } from "pinia";
import { installBackend } from "./storeTestHarness.ts";
import type { FoodItem } from "../types/gourmand.ts";

const { matchesSourceFilter, useGourmandStore } =
  await import("../stores/gourmandStore.ts");

function food(name: string, over: Partial<FoodItem> = {}): FoodItem {
  return {
    item_id: 1,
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

function freshStore() {
  setActivePinia(createPinia());
  return useGourmandStore();
}

describe("gourmandStore source filter", () => {
  it("matches all, not-crafted, and any listed source kind", () => {
    const mixed = food("Mixed", {
      source_kinds: ["crafted", "vendor", "quest"],
    });
    const eventOnly = food("Event", { source_kinds: ["event"] });
    assert.equal(matchesSourceFilter(mixed, "all"), true);
    assert.equal(matchesSourceFilter(mixed, "crafted"), true);
    assert.equal(matchesSourceFilter(mixed, "vendor"), true);
    assert.equal(matchesSourceFilter(mixed, "quest"), true);
    assert.equal(matchesSourceFilter(mixed, "npc-gift"), false);
    assert.equal(matchesSourceFilter(mixed, "not-crafted"), false);
    assert.equal(matchesSourceFilter(eventOnly, "not-crafted"), true);
    assert.equal(matchesSourceFilter(eventOnly, "event"), true);
  });
});

describe("gourmandStore eaten-food mutations", () => {
  it("loadEatenFoods installs counts and manual flags, leaves state on empty, and records errors", async () => {
    let rows: {
      name: string;
      count: number;
      manually_marked: boolean;
    }[] = [
      { name: "Apple", count: 2, manually_marked: true },
      { name: "Bread", count: 1, manually_marked: false },
    ];
    let fail = false;
    installBackend({
      get_gourmand_eaten_foods: () => {
        if (fail) throw new Error("load failed");
        return rows;
      },
    });
    const store = freshStore();
    await store.loadEatenFoods();
    assert.deepEqual(
      [...store.eatenFoods.entries()],
      [
        ["Apple", 2],
        ["Bread", 1],
      ],
    );
    assert.deepEqual([...store.manuallyMarkedFoods], ["Apple"]);
    assert.equal(store.reportLoaded, true);

    // Empty response does not wipe the loaded report.
    rows = [];
    await store.loadEatenFoods();
    assert.equal(store.eatenFoods.size, 2);
    assert.equal(store.reportLoaded, true);

    fail = true;
    await store.loadEatenFoods();
    assert.equal(store.error, "Error: load failed");
    assert.equal(store.eatenFoods.size, 2);
  });

  it("toggleFoodEaten adds/removes the food and updates manual/report flags", async () => {
    let eaten = true;
    let fail = false;
    const backend = installBackend({
      toggle_food_eaten_status: () => {
        if (fail) throw new Error("toggle failed");
        return eaten;
      },
    });
    const store = freshStore();
    await store.toggleFoodEaten("Apple");
    assert.equal(store.eatenFoods.get("Apple"), 1);
    assert.equal(store.manuallyMarkedFoods.has("Apple"), true);
    assert.equal(store.reportLoaded, true);
    assert.deepEqual(
      backend.calls.find((c) => c.cmd === "toggle_food_eaten_status")?.args,
      { foodName: "Apple" },
    );

    eaten = false;
    await store.toggleFoodEaten("Apple");
    assert.equal(store.eatenFoods.has("Apple"), false);
    assert.equal(store.manuallyMarkedFoods.has("Apple"), false);
    assert.equal(store.reportLoaded, false);

    fail = true;
    await store.toggleFoodEaten("Bread");
    assert.equal(store.error, "Error: toggle failed");
    assert.equal(store.eatenFoods.has("Bread"), false);
  });

  it("loadAllFoods sets rows on success and records errors", async () => {
    let fail = false;
    installBackend({
      get_all_foods: () => {
        if (fail) throw new Error("foods failed");
        return [food("Apple")];
      },
    });
    const store = freshStore();
    await store.loadAllFoods();
    assert.equal(store.allFoods.length, 1);
    assert.equal(store.loading, false);
    assert.equal(store.error, null);

    fail = true;
    await store.loadAllFoods();
    assert.equal(store.error, "Error: foods failed");
    assert.equal(store.loading, false);
  });
});

describe("gourmandStore UI state and sorting", () => {
  it("sets manual level and meal/snack selections and combines effects", () => {
    installBackend({});
    const store = freshStore();
    store.setManualLevel(42);
    assert.equal(store.manualGourmandLevel, 42);
    store.setManualLevel(null);
    assert.equal(store.manualGourmandLevel, null);

    store.selectMeal(food("Meal", { effect_descs: ["+5 HP"] }));
    store.selectSnack(food("Snack", { effect_descs: ["+2 MP"] }));
    assert.deepEqual(store.combinedEffects, ["+5 HP", "+2 MP"]);
    store.clearSelection();
    assert.equal(store.selectedMeal, null);
    assert.equal(store.selectedSnack, null);
    assert.deepEqual(store.combinedEffects, []);
  });

  it("sortedFoods orders by level, food-level, alpha, and source", () => {
    installBackend({});
    const store = freshStore();
    const foods = [
      food("Alpha", {
        gourmand_req: 10,
        food_level: 3,
        source_kinds: ["vendor"],
      }),
      food("Beta", {
        gourmand_req: null,
        food_level: 1,
        source_kinds: ["crafted"],
      }),
      food("Gamma", {
        gourmand_req: 10,
        food_level: 2,
        source_kinds: ["quest"],
      }),
      food("Delta", {
        gourmand_req: 5,
        food_level: 1,
        source_kinds: ["event"],
      }),
    ];
    const names = () => store.sortedFoods(foods).map((f) => f.name);

    store.sortMode = "level";
    assert.deepEqual(names(), ["Beta", "Delta", "Alpha", "Gamma"]);
    store.sortMode = "food-level";
    assert.deepEqual(names(), ["Beta", "Delta", "Gamma", "Alpha"]);
    store.sortMode = "alpha";
    assert.deepEqual(names(), ["Alpha", "Beta", "Delta", "Gamma"]);
    store.sortMode = "source";
    assert.deepEqual(names(), ["Beta", "Alpha", "Gamma", "Delta"]);
  });
});

describe("gourmandStore export", () => {
  it("exports filtered uneaten foods with a scoped header and line formatting", async () => {
    const backend = installBackend({
      "plugin:dialog|save": () => "/tmp/uneaten.txt",
      export_text_file: () => null,
    });
    const store = freshStore();
    store.allFoods = [
      food("Apple", {
        gourmand_req: 5,
        food_level: 2,
        source_kinds: ["crafted"],
      }),
      food("Bread", {
        food_category: "Snack",
        food_level: 1,
        source_kinds: ["event"],
      }),
      food("Cheese", {
        food_level: 3,
        source_kinds: ["crafted", "vendor"],
      }),
      food("Stew", {
        gourmand_req: 10,
        food_level: 4,
        source_kinds: ["vendor"],
      }),
    ];
    store.eatenFoods = new Map([["Apple", 1]]);
    store.sourceFilter = "vendor";
    store.attainableOnly = true;

    await store.exportUneaten();
    const call = backend.calls.find((c) => c.cmd === "export_text_file");
    assert.equal(call?.args.filePath, "/tmp/uneaten.txt");
    assert.equal(
      call?.args.content,
      [
        "Uneaten Foods (2 remaining — source: vendor, attainable only)",
        "",
        "Cheese — Meal Level 3 [Cooking]",
        "Stew — Meal Level 4 (Gourmand 10) [Vendor]",
        "",
      ].join("\n"),
    );
  });

  it("skips writing when the save dialog is cancelled and records write errors", async () => {
    let savePath: string | null = null;
    let fail = false;
    const backend = installBackend({
      "plugin:dialog|save": () => savePath,
      export_text_file: () => {
        if (fail) throw new Error("write failed");
        return null;
      },
    });
    const store = freshStore();
    store.allFoods = [food("Apple")];

    await store.exportUneaten();
    assert.equal(
      backend.calls.some((c) => c.cmd === "export_text_file"),
      false,
    );

    savePath = "/tmp/out.txt";
    fail = true;
    await store.exportUneaten();
    assert.equal(
      store.error,
      "Failed to write export file: Error: write failed",
    );
  });

  it("exportableUneatenFoods applies source and attainable filters", () => {
    installBackend({});
    const store = freshStore();
    store.allFoods = [
      food("Crafted", { source_kinds: ["crafted"] }),
      food("Event", { source_kinds: ["event"] }),
      food("Vendor", { source_kinds: ["vendor"] }),
    ];
    store.eatenFoods = new Map([["Crafted", 1]]);
    assert.deepEqual(
      store.exportableUneatenFoods.map((f) => f.name),
      ["Event", "Vendor"],
    );
    store.attainableOnly = true;
    assert.deepEqual(
      store.exportableUneatenFoods.map((f) => f.name),
      ["Vendor"],
    );
  });
});
