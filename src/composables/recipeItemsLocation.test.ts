/**
 * Pins for Recipe Items location formatting and storage refresh fingerprinting.
 * Run: `node --test src/composables/recipeItemsLocation.test.ts`
 */
// @ts-ignore: no @types/node on purpose
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  buildRecipeStorageFingerprint,
  buildRecipeVaultLabels,
  formatRecipeItemLocations,
  resolveRecipeItemLocationLabel,
} from "./recipeItemsLocation.ts";

describe("resolveRecipeItemLocationLabel", () => {
  it("keeps Inventory as Inventory", () => {
    assert.equal(
      resolveRecipeItemLocationLabel("Inventory", new Map()),
      "Inventory",
    );
  });

  it("uses a known friendly vault name", () => {
    const labels = new Map([["SerbuleVault", "Serbule Vault"]]);
    assert.equal(
      resolveRecipeItemLocationLabel("SerbuleVault", labels),
      "Serbule Vault",
    );
  });

  it("uses Account Storage fallback when vault has no friendly name", () => {
    // null friendly names are not stored in the label map; the pretty fallback wins.
    assert.equal(
      resolveRecipeItemLocationLabel("*AccountStorage_Serbule", new Map()),
      "Account Storage (Serbule)",
    );
  });

  it("prefers a real friendly name over the Account Storage fallback", () => {
    const labels = new Map([["*AccountStorage_Serbule", "Serbule Bank"]]);
    assert.equal(
      resolveRecipeItemLocationLabel("*AccountStorage_Serbule", labels),
      "Serbule Bank",
    );
  });

  it("falls back to the raw key for unknown non-AccountStorage vaults", () => {
    assert.equal(
      resolveRecipeItemLocationLabel("SomeVaultKey", new Map()),
      "SomeVaultKey",
    );
  });
});

describe("buildRecipeVaultLabels", () => {
  it("skips null friendly names so Account Storage fallback resolves", () => {
    const labels = buildRecipeVaultLabels([
      { vault_key: "*AccountStorage_Serbule", npc_friendly_name: null },
      { vault_key: "SerbuleVault", npc_friendly_name: "Serbule Vault" },
    ]);
    assert.equal(labels.has("*AccountStorage_Serbule"), false);
    assert.equal(
      resolveRecipeItemLocationLabel("*AccountStorage_Serbule", labels),
      "Account Storage (Serbule)",
    );
    assert.equal(
      resolveRecipeItemLocationLabel("SerbuleVault", labels),
      "Serbule Vault",
    );
  });
});

describe("formatRecipeItemLocations", () => {
  it("returns empty string for no locations", () => {
    assert.equal(formatRecipeItemLocations([], new Map()), "");
  });

  it("formats locations with labels and ×count join", () => {
    const labels = new Map([["SerbuleVault", "Serbule Vault"]]);
    const formatted = formatRecipeItemLocations(
      [
        { location: "Inventory", count: 2 },
        { location: "SerbuleVault", count: 3 },
        { location: "*AccountStorage_Eltibule", count: 1 },
      ],
      labels,
    );
    assert.equal(
      formatted,
      "Inventory ×2, Serbule Vault ×3, Account Storage (Eltibule) ×1",
    );
  });
});

describe("buildRecipeStorageFingerprint", () => {
  it("includes vault_key so the same item in different vaults is not collapsed", () => {
    const a = buildRecipeStorageFingerprint([
      {
        vault_key: "SerbuleVault",
        item_name: "SkillBook_Carpentry",
        stack_size: 1,
      },
    ]);
    const b = buildRecipeStorageFingerprint([
      {
        vault_key: "EltibuleVault",
        item_name: "SkillBook_Carpentry",
        stack_size: 1,
      },
    ]);
    assert.notEqual(a, b);
  });

  it("changes when stack size changes", () => {
    const a = buildRecipeStorageFingerprint([
      {
        vault_key: "SerbuleVault",
        item_name: "SkillBook_Carpentry",
        stack_size: 1,
      },
    ]);
    const b = buildRecipeStorageFingerprint([
      {
        vault_key: "SerbuleVault",
        item_name: "SkillBook_Carpentry",
        stack_size: 2,
      },
    ]);
    assert.notEqual(a, b);
  });

  it("changes when item_name changes in the same vault and stack", () => {
    const a = buildRecipeStorageFingerprint([
      {
        vault_key: "SerbuleVault",
        item_name: "SkillBook_Carpentry",
        stack_size: 1,
      },
    ]);
    const b = buildRecipeStorageFingerprint([
      {
        vault_key: "SerbuleVault",
        item_name: "SkillBook_Cooking",
        stack_size: 1,
      },
    ]);
    assert.notEqual(a, b);
  });

  it("is order-independent for the same rows", () => {
    const rowsA = [
      {
        vault_key: "SerbuleVault",
        item_name: "SkillBook_Carpentry",
        stack_size: 1,
      },
      {
        vault_key: "EltibuleVault",
        item_name: "SkillBook_Carpentry",
        stack_size: 1,
      },
    ];
    const rowsB = [...rowsA].reverse();
    assert.equal(
      buildRecipeStorageFingerprint(rowsA),
      buildRecipeStorageFingerprint(rowsB),
    );
  });
});
