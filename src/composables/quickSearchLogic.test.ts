/**
 * Pins for quick-search matching and category mapping: backpack/vault/aggregate
 * precedence, market suffix, cap enforcement, and game-data result mapping.
 * Run: `node --test src/composables/quickSearchLogic.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import type { ItemInfo } from "../types/gameData/items.ts";
import type { RecipeInfo } from "../types/gameData/recipes.ts";
import type { NpcInfo } from "../types/gameData/npcs.ts";
import type { QuestInfo } from "../types/gameData/quests.ts";
import {
  searchQuickGameData,
  searchQuickPlayerData,
  type QuickPlayerSearchInput,
} from "./quickSearchLogic.ts";

function playerInput(
  over: Partial<QuickPlayerSearchInput> = {},
): QuickPlayerSearchInput {
  return {
    inventoryItemCounts: {},
    storageByVault: {},
    vaultNames: {},
    aggregateInventory: [],
    skills: [],
    marketValuesByName: {},
    ...over,
  };
}

describe("searchQuickPlayerData", () => {
  it("matches backpack first, then vault aggregation skipping seen names, with market suffix", () => {
    const result = searchQuickPlayerData(
      playerInput({
        inventoryItemCounts: { IronOre: 2 },
        storageByVault: {
          SerbuleVault: [
            { item_name: "IronOre", stack_size: 5 },
            { item_name: "IronBar", stack_size: 2 },
            { item_name: "IronPlate", stack_size: 3 },
          ],
          EltibuleVault: [{ item_name: "IronPlate", stack_size: 4 }],
          RahuVault: [{ item_name: "IronPlate", stack_size: 1 }],
        },
        vaultNames: {
          SerbuleVault: "Serbule Vault",
          EltibuleVault: "Eltibule Vault",
          RahuVault: "Rahu Vault",
        },
        marketValuesByName: { IronOre: { market_value: 12 } },
      }),
      "iron",
      10,
    );

    const items = result.find((c) => c.name === "Your Items")!;
    assert.deepEqual(
      items.results.map((r) => ({
        label: r.label,
        detail: r.detail,
        nav: r.navigation,
      })),
      [
        {
          label: "IronOre",
          detail: `x2 · Backpack · ${(12).toLocaleString()}g`,
          nav: { view: "inventory", subTab: "storage" },
        },
        {
          label: "IronBar",
          detail: "x2 · Serbule Vault",
          nav: { view: "inventory", subTab: "vaults" },
        },
        {
          label: "IronPlate",
          detail: "x8 · Serbule Vault +2 more",
          nav: { view: "inventory", subTab: "vaults" },
        },
      ],
    );
  });

  it("includes aggregate inventory and caps skill matches per category", () => {
    const result = searchQuickPlayerData(
      playerInput({
        aggregateInventory: [
          {
            item_name: "AggOne",
            total_stack_size: 4,
            characters: [{ character_name: "Bob" }, { character_name: "Cara" }],
          },
          {
            item_name: "AggTwo",
            total_stack_size: 9,
            characters: [{ character_name: "Dee" }],
          },
        ],
        skills: [
          { skill_name: "Mining", level: 30, xp: 1200 },
          { skill_name: "MiningMastery", level: 5, xp: 0 },
        ],
      }),
      "agg",
      5,
    );

    const items = result.find((c) => c.name === "Your Items")!;
    assert.deepEqual(
      items.results.map((r) => r.detail),
      ["x4 · Bob, Cara", "x9 · Dee"],
    );

    const skillsResult = searchQuickPlayerData(
      playerInput({
        skills: [
          { skill_name: "Mining", level: 30, xp: 1200 },
          { skill_name: "MiningMastery", level: 5, xp: 0 },
        ],
      }),
      "mining",
      1,
    );
    const skills = skillsResult.find((c) => c.name === "Your Skills")!;
    assert.equal(skills.results.length, 1);
    assert.deepEqual(skills.results[0], {
      category: "Your Skills",
      label: "Mining",
      detail: `Lv 30 · ${(1200).toLocaleString()} XP`,
      navigation: { view: "character", subTab: "skills" },
    });
  });

  it("caps backpack matches before vault and aggregate entries", () => {
    const result = searchQuickPlayerData(
      playerInput({
        inventoryItemCounts: { OreA: 1, OreB: 2 },
        aggregateInventory: [
          {
            item_name: "OreC",
            total_stack_size: 3,
            characters: [{ character_name: "Bob" }],
          },
        ],
      }),
      "ore",
      2,
    );
    const items = result.find((c) => c.name === "Your Items")!;
    assert.deepEqual(
      items.results.map((r) => r.label),
      ["OreA", "OreB"],
    );
  });
});

describe("searchQuickGameData", () => {
  it("maps items, recipes, npcs, quests, and market values with cap slicing", () => {
    const items = [
      {
        id: 1,
        name: "Apple",
        keywords: ["Food", "Fruit"],
      },
      { id: 2, name: "Apple Pie", keywords: null },
      { id: 3, name: "Apple Sauce", keywords: [] },
    ] as unknown as ItemInfo[];
    const recipes = [
      {
        id: 10,
        name: "Baked Apple",
        skill: "Cooking",
        skill_level_req: 12,
      },
      {
        id: 11,
        name: "Stew",
        skill: "Cooking",
        skill_level_req: null,
      },
    ] as unknown as RecipeInfo[];
    const npcs = [
      { key: "NPC_Ann", name: "Ann", area_name: "Serbule" },
      { key: "NPC_Bob", name: "Bob", area_name: null },
    ] as unknown as NpcInfo[];
    const quests = [
      {
        internal_name: "Q_Apple",
        raw: { Name: "Apple Quest", DisplayedLocation: "Serbule" },
      },
      { internal_name: "Q_Unknown", raw: {} },
    ] as unknown as QuestInfo[];

    const result = searchQuickGameData(
      {
        items,
        recipes,
        npcs,
        quests,
        marketValues: [
          { item_name: "apple", market_value: 5 },
          { item_name: "Apple Brandy", market_value: 100 },
          { item_name: "Pear", market_value: 7 },
        ],
      },
      "apple",
      2,
    );

    assert.deepEqual(
      result.map((c) => c.name),
      ["Game Items", "Game Recipes", "NPCs", "Quests", "Market Values"],
    );
    const byName = new Map(result.map((c) => [c.name, c.results]));

    assert.equal(byName.get("Game Items")!.length, 2);
    assert.equal(byName.get("Game Items")![0].detail, "Food, Fruit");
    assert.equal(byName.get("Game Items")![1].detail, "");
    assert.deepEqual(byName.get("Game Items")![0].navigation, {
      view: "data-browser",
      subTab: "items",
      entityType: "item",
      entityId: "Apple",
    });

    assert.equal(byName.get("Game Recipes")![0].detail, "Cooking · Lv 12");
    assert.equal(byName.get("Game Recipes")![1].detail, "Cooking");

    assert.equal(byName.get("NPCs")![0].detail, "Serbule");
    assert.equal(byName.get("NPCs")![1].detail, "");
    assert.equal(byName.get("NPCs")![0].navigation.entityId, "NPC_Ann");

    assert.equal(byName.get("Quests")![0].label, "Apple Quest");
    assert.equal(byName.get("Quests")![0].detail, "Serbule");
    assert.equal(byName.get("Quests")![1].label, "Q_Unknown");
    assert.equal(byName.get("Quests")![1].detail, "");
    assert.equal(byName.get("Quests")![1].navigation.entityId, "Q_Unknown");

    assert.deepEqual(
      byName.get("Market Values")!.map((r) => r.label),
      ["apple", "Apple Brandy"],
    );
    assert.equal(
      byName.get("Market Values")![1].detail,
      `${(100).toLocaleString()}g`,
    );
  });
});
