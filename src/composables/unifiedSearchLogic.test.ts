/**
 * Pins for unified-search query gating, ranked player results, backend result
 * grouping/capping, and category ordering.
 * Run: `node --test src/composables/unifiedSearchLogic.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  isUnifiedSearchQueryAccepted,
  mapUnifiedSearchResults,
  mergeUnifiedCategories,
  searchUnifiedPlayerData,
  type SearchCategory,
} from "./unifiedSearchLogic.ts";

describe("isUnifiedSearchQueryAccepted", () => {
  it("requires two characters unless the query carries a colon prefix", () => {
    assert.equal(isUnifiedSearchQueryAccepted(""), false);
    assert.equal(isUnifiedSearchQueryAccepted("a"), false);
    assert.equal(isUnifiedSearchQueryAccepted("ab"), true);
    assert.equal(isUnifiedSearchQueryAccepted("a:"), true);
    assert.equal(isUnifiedSearchQueryAccepted("item:"), true);
  });
});

describe("searchUnifiedPlayerData", () => {
  it("scores backpack, vault, aggregate, skill, and market results and includes market suffix", () => {
    const result = searchUnifiedPlayerData(
      {
        inventoryItemCounts: { CopperOre: 3 },
        storageByVault: {
          V1: [{ item_name: "CopperBar", stack_size: 2 }],
          V2: [{ item_name: "CopperBar", stack_size: 4 }],
        },
        vaultNames: { V1: "Vault One", V2: "Vault Two" },
        aggregateInventory: [
          {
            item_name: "CopperCoin",
            total_stack_size: 12,
            characters: [{ character_name: "Bob" }],
          },
        ],
        skills: [{ skill_name: "Copperworking", level: 8, xp: 450 }],
        marketValues: [
          { item_name: "CopperOre", market_value: 3 },
          { item_name: "Copper Ingot", market_value: 99 },
        ],
      },
      "copper",
      10,
    );

    const byName = new Map(result.map((c) => [c.name, c.results]));
    const items = byName.get("Your Items")!;
    assert.deepEqual(
      items.map((r) => ({
        label: r.label,
        detail: r.detail,
        score: r.score,
        nav: r.navigation,
      })),
      [
        {
          label: "CopperOre",
          detail: `x3 · Backpack · ${(3).toLocaleString()}g`,
          score: 90,
          nav: { view: "inventory", subTab: "storage" },
        },
        {
          label: "CopperBar",
          detail: "x6 · Vault One, Vault Two",
          score: 85,
          nav: { view: "inventory", subTab: "vaults" },
        },
        {
          label: "CopperCoin",
          detail: "x12 · Bob",
          score: 80,
          nav: { view: "inventory", subTab: "vaults" },
        },
      ],
    );

    assert.deepEqual(byName.get("Your Skills"), [
      {
        category: "Your Skills",
        label: "Copperworking",
        detail: `Lv 8 · ${(450).toLocaleString()} XP`,
        navigation: {
          view: "character",
          subTab: "skills",
          skillName: "Copperworking",
        },
        score: 85,
      },
    ]);
    assert.deepEqual(byName.get("Market Values"), [
      {
        category: "Market Values",
        label: "CopperOre",
        detail: `${(3).toLocaleString()}g`,
        navigation: { view: "economics", subTab: "market-prices" },
        score: 70,
      },
      {
        category: "Market Values",
        label: "Copper Ingot",
        detail: `${(99).toLocaleString()}g`,
        navigation: { view: "economics", subTab: "market-prices" },
        score: 70,
      },
    ]);
  });

  it("uses the last market row for duplicate item names (valuesByName last-wins)", () => {
    const result = searchUnifiedPlayerData(
      {
        inventoryItemCounts: { CopperOre: 2 },
        storageByVault: {},
        vaultNames: {},
        aggregateInventory: [],
        skills: [],
        marketValues: [
          { item_name: "CopperOre", market_value: 3 },
          { item_name: "CopperOre", market_value: 99 },
        ],
      },
      "copper",
      10,
    );
    const items = result.find((c) => c.name === "Your Items")!.results;
    assert.equal(items.length, 1);
    assert.equal(items[0].detail, `x2 · Backpack · ${(99).toLocaleString()}g`);
    const market = result.find((c) => c.name === "Market Values")!.results;
    assert.deepEqual(
      market.map((r) => r.detail),
      [`${(3).toLocaleString()}g`, `${(99).toLocaleString()}g`],
    );
  });
});

describe("mapUnifiedSearchResults", () => {
  it("groups known entity types in first-seen order, caps each category, and drops unknowns", () => {
    const results = mapUnifiedSearchResults(
      [
        {
          entity_type: "npc",
          name: "Ann",
          detail: "Serbule",
          entity_id: "NPC_Ann",
          score: 50,
          icon_id: 7,
        },
        {
          entity_type: "unknown",
          name: "Skip",
          detail: "",
          entity_id: "x",
          score: 1,
          icon_id: null,
        },
        {
          entity_type: "item",
          name: "Apple",
          detail: "Food",
          entity_id: "Apple",
          score: 90,
          icon_id: null,
        },
        {
          entity_type: "npc",
          name: "Bob",
          detail: "",
          entity_id: "NPC_Bob",
          score: 40,
          icon_id: 8,
        },
        {
          entity_type: "npc",
          name: "Cara",
          detail: "",
          entity_id: "NPC_Cara",
          score: 30,
          icon_id: 9,
        },
      ],
      2,
    );

    assert.deepEqual(
      results.map((c) => c.name),
      ["NPCs", "Game Items"],
    );
    const npcs = results[0].results;
    assert.equal(npcs.length, 2);
    assert.deepEqual(npcs[0], {
      category: "NPCs",
      label: "Ann",
      detail: "Serbule",
      navigation: {
        view: "data-browser",
        subTab: "npcs",
        entityType: "npc",
        entityId: "NPC_Ann",
      },
      score: 50,
      iconId: 7,
    });
    assert.equal(npcs[1].label, "Bob");
    assert.equal(results[1].results[0].iconId, undefined);
    assert.deepEqual(results[1].results[0].navigation, {
      view: "data-browser",
      subTab: "items",
      entityType: "item",
      entityId: "Apple",
    });
  });

  it("returns an empty list for no backend results", () => {
    assert.deepEqual(mapUnifiedSearchResults([], 5), []);
  });
});

describe("mergeUnifiedCategories", () => {
  it("drops empty categories and sorts by display order with unknowns last", () => {
    const category = (name: string, count: number): SearchCategory => ({
      name,
      results: Array.from({ length: count }, (_, i) => ({
        category: name,
        label: `${name}${i}`,
        detail: "",
        navigation: { view: "data-browser" },
        score: 1,
      })),
    });
    const merged = mergeUnifiedCategories(
      [
        category("Market Values", 1),
        category("Your Items", 1),
        category("Empty", 0),
      ],
      [
        category("Game Items", 1),
        category("Mystery", 1),
        category("Your Skills", 1),
      ],
    );
    assert.deepEqual(
      merged.map((c) => c.name),
      ["Your Items", "Your Skills", "Game Items", "Market Values", "Mystery"],
    );
  });
});
