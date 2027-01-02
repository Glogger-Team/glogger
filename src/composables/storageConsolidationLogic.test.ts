/**
 * Pins for the storage-consolidation planner: vault identity parsing, slot
 * math, greedy target selection, partial/full blocking, alt/bank pooling,
 * gear/category filtering, completion flags, and zone-stop ordering.
 * Run: `node --test src/composables/storageConsolidationLogic.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  isAccountVault,
  isRoutableZone,
  makeVaultId,
  newSlotsNeeded,
  ownerDisplay,
  ownerKey,
  parseVaultId,
  planConsolidation,
  SHARED_OWNER,
  type ConsolidationContext,
  type ItemMeta,
  type OwnedItem,
} from "./storageConsolidationLogic.ts";

function owned(
  vaultKey: string,
  itemName: string,
  stackSize: number,
  character = "Alice",
): OwnedItem {
  return {
    character,
    server: "Dreva",
    vaultKey,
    itemName,
    stackSize,
  };
}

function meta(
  maxStack: number | null,
  equipSlot: string | null = null,
  keywords: string[] = [],
): ItemMeta {
  return { maxStack, equipSlot, keywords };
}

function context(
  over: Partial<ConsolidationContext> = {},
): ConsolidationContext {
  return {
    includeAlts: false,
    activeCharacter: "Alice",
    activeServer: "Dreva",
    bankKey: "",
    category: "",
    bankHeldItems: new Set(),
    itemMeta: new Map(),
    vaultDetails: {
      V_SERB: {
        npc_friendly_name: "Serbule Vault",
        area: "AreaSerbule",
        area_name: "Serbule",
      },
      V_ELT: {
        npc_friendly_name: "Eltibule Vault",
        area: "AreaEltibule",
        area_name: "Eltibule",
      },
      V_RAHU: {
        npc_friendly_name: "Rahu Vault",
        area: "AreaRahu",
        area_name: "Rahu",
      },
    },
    vaultList: [
      { area: "AreaSerbule", area_name: "Serbule" },
      { area: "AreaEltibule", area_name: "Eltibule" },
      { area: "AreaRahu", area_name: "Rahu" },
    ],
    vaultCapacity: () => null,
    completedMoves: new Set(),
    ...over,
  };
}

describe("vault identity helpers", () => {
  it("builds and parses composite vault ids only in alt mode", () => {
    assert.equal(makeVaultId("Alice", "Dreva", "V_SERB", false), "V_SERB");
    assert.deepEqual(parseVaultId("V_SERB", "Alice", "Dreva"), {
      character: "Alice",
      server: "Dreva",
      vaultKey: "V_SERB",
    });

    const altId = makeVaultId("Bob", "Dreva", "V_SERB", true);
    assert.notEqual(altId, "V_SERB");
    assert.deepEqual(parseVaultId(altId, "Alice", "Dreva"), {
      character: "Bob",
      server: "Dreva",
      vaultKey: "V_SERB",
    });

    const accountId = makeVaultId(
      "Alice",
      "Dreva",
      "*AccountStorage_Serbule",
      true,
    );
    assert.equal(isAccountVault("*AccountStorage_Serbule"), true);
    assert.equal(isAccountVault("V_SERB"), false);
    assert.deepEqual(parseVaultId(accountId, "Alice", "Dreva"), {
      character: SHARED_OWNER,
      server: "Dreva",
      vaultKey: "*AccountStorage_Serbule",
    });
    assert.equal(ownerDisplay(SHARED_OWNER), "Account");
    assert.equal(ownerDisplay("Bob"), "Bob");
    assert.equal(
      ownerKey("Alice", "Dreva"),
      `Alice${String.fromCharCode(31)}Dreva`,
    );
    assert.notEqual(ownerKey("Alice", "Dreva"), ownerKey("Bob", "Dreva"));
    assert.notEqual(ownerKey("Alice", "Dreva"), ownerKey("Alice", "Elteria"));
  });

  it("recognizes routable Area zones only", () => {
    assert.equal(isRoutableZone("AreaSerbule"), true);
    assert.equal(isRoutableZone("*"), false);
    assert.equal(isRoutableZone("Serbule"), false);
    assert.equal(isRoutableZone(null), false);
  });
});

describe("newSlotsNeeded", () => {
  it("charges one slot per stack for non-stackable items", () => {
    assert.equal(newSlotsNeeded(1, 0, 0, 2, 2), 2);
    assert.equal(newSlotsNeeded(1, 3, 3, 1, 1), 1);
  });

  it("merges stackable quantities into existing stacks", () => {
    assert.equal(newSlotsNeeded(20, 1, 10, 1, 5), 0);
    assert.equal(newSlotsNeeded(20, 1, 10, 1, 15), 1);
    assert.equal(newSlotsNeeded(20, 2, 30, 1, 10), 0);
    // Unresolved metadata (Infinity) never reports a false slot need.
    assert.equal(newSlotsNeeded(Infinity, 1, 5, 1, 5), 0);
  });
});

describe("planConsolidation", () => {
  it("consolidates stackable duplicates into the biggest holder and orders zones", () => {
    const plan = planConsolidation(
      [owned("V_SERB", "Ore", 6), owned("V_ELT", "Ore", 4)],
      context({
        itemMeta: new Map([["Ore", meta(20)]]),
      }),
    );

    assert.equal(plan.moves.length, 1);
    assert.deepEqual(plan.moves[0], {
      itemName: "Ore",
      quantity: 4,
      fromVaultKey: "V_ELT",
      fromVaultName: "Eltibule Vault",
      fromAreaKey: "AreaEltibule",
      toVaultKey: "V_SERB",
      toVaultName: "Serbule Vault",
      toAreaKey: "AreaSerbule",
      reason: "duplicate",
      completed: false,
      toVaultOccupied: 1,
      toVaultCapacity: null,
      fromCharacter: "Alice",
      toCharacter: "Alice",
      crossCharacter: false,
    });
    assert.equal(plan.slotsSaved, 1);
    assert.equal(plan.itemsToMove, 1);
    assert.equal(plan.zonesInvolved, 2);
    assert.equal(plan.typeSpecificSuggestions, 0);
    assert.deepEqual(plan.blockedItems, []);

    assert.deepEqual(
      plan.zoneStops.map((z) => ({
        areaKey: z.areaKey,
        areaName: z.areaName,
        pickups: z.pickups.length,
        dropoffs: z.dropoffs.length,
        local: z.localMoves.length,
        completed: z.completed,
      })),
      [
        {
          areaKey: "AreaEltibule",
          areaName: "Eltibule",
          pickups: 1,
          dropoffs: 0,
          local: 0,
          completed: false,
        },
        {
          areaKey: "AreaSerbule",
          areaName: "Serbule",
          pickups: 0,
          dropoffs: 1,
          local: 0,
          completed: false,
        },
      ],
    );
  });

  it("keeps non-stackable co-location moves without claiming slot savings", () => {
    const plan = planConsolidation(
      [owned("V_SERB", "Trophy", 1), owned("V_ELT", "Trophy", 1)],
      context({ itemMeta: new Map([["Trophy", meta(1)]]) }),
    );
    assert.equal(plan.moves.length, 1);
    assert.equal(plan.moves[0].toVaultKey, "V_SERB");
    assert.equal(plan.slotsSaved, 0);
  });

  it("reroutes to the roomiest holder and reports leftovers when capacity is tight", () => {
    // V_SERB cap 3 (2 occupied), V_ELT cap 2 (1 occupied), V_RAHU cap 1 (1 occupied).
    const plan = planConsolidation(
      [
        owned("V_SERB", "Potion", 3),
        owned("V_SERB", "Potion", 3),
        owned("V_ELT", "Potion", 5),
        owned("V_RAHU", "Potion", 5),
      ],
      context({
        itemMeta: new Map([["Potion", meta(5)]]),
        vaultCapacity: (id) => ({ V_SERB: 3, V_ELT: 2, V_RAHU: 1 })[id] ?? null,
      }),
    );

    assert.equal(plan.moves.length, 1);
    assert.equal(plan.moves[0].fromVaultKey, "V_ELT");
    assert.equal(plan.moves[0].toVaultKey, "V_SERB");
    assert.equal(plan.moves[0].toVaultCapacity, 3);
    assert.equal(plan.moves[0].toVaultOccupied, 2);
    assert.equal(plan.slotsSaved, 0);
    assert.deepEqual(plan.blockedItems, [
      {
        itemName: "Potion",
        leftoverQuantity: 5,
        leftoverStacks: 1,
        leftoverVaultNames: ["Rahu Vault"],
        targetVaultName: "Serbule Vault",
        fullyBlocked: false,
      },
    ]);
  });

  it("flags fully blocked consolidation when every target is at capacity", () => {
    const plan = planConsolidation(
      [owned("V_SERB", "Potion", 4), owned("V_ELT", "Potion", 4)],
      context({
        itemMeta: new Map([["Potion", meta(5)]]),
        vaultCapacity: () => 1,
      }),
    );
    assert.equal(plan.moves.length, 0);
    assert.deepEqual(plan.blockedItems, [
      {
        itemName: "Potion",
        leftoverQuantity: 4,
        leftoverStacks: 1,
        leftoverVaultNames: ["Eltibule Vault"],
        targetVaultName: "Serbule Vault",
        fullyBlocked: true,
      },
    ]);
  });

  it("excludes gear and applies alt-mode category/bank-held filtering", () => {
    const baseMeta = new Map<string, ItemMeta>([
      ["Helm", meta(1, "Head", ["Gear"])],
      ["Ore", meta(20, null, ["Metal"])],
      ["Apple", meta(20, null, ["Food"])],
    ]);
    const ownedItems = [
      owned("V_SERB", "Helm", 1),
      owned("V_ELT", "Helm", 1),
      owned("V_SERB", "Ore", 2),
      owned("V_ELT", "Ore", 2),
      owned("V_SERB", "Apple", 2),
      owned("V_ELT", "Apple", 2),
    ];

    // Single-character mode excludes gear only.
    const single = planConsolidation(
      ownedItems,
      context({ itemMeta: baseMeta }),
    );
    assert.deepEqual(
      single.moves.map((m) => m.itemName),
      ["Apple", "Ore"],
    );

    // Alt-mode category filter alone: both items pass bank-held, Food keeps Apple.
    const categoryOnly = planConsolidation(ownedItems, {
      ...context({
        includeAlts: true,
        category: "Food",
        bankHeldItems: new Set(["Apple", "Ore"]),
      }),
      itemMeta: baseMeta,
    });
    assert.deepEqual(
      categoryOnly.moves.map((m) => m.itemName),
      ["Apple"],
    );

    // Alt-mode bank-held filter alone: no category filter, Apple passes, Ore excluded.
    const bankHeldOnly = planConsolidation(ownedItems, {
      ...context({
        includeAlts: true,
        category: "",
        bankHeldItems: new Set(["Apple"]),
      }),
      itemMeta: baseMeta,
    });
    assert.deepEqual(
      bankHeldOnly.moves.map((m) => m.itemName),
      ["Apple"],
    );
  });

  it("gathers duplicates onto the designated bank in alt mode and marks cross-character moves", () => {
    const vaultDetails = {
      V_SERB: {
        npc_friendly_name: "Serbule Vault",
        area: "AreaSerbule",
        area_name: "Serbule",
      },
      V_ELT: {
        npc_friendly_name: "Eltibule Vault",
        area: "AreaEltibule",
        area_name: "Eltibule",
      },
      "*AccountStorage_Serbule": {
        npc_friendly_name: "Account Storage",
        area: "AreaSerbule",
        area_name: "Serbule",
      },
    };
    const plan = planConsolidation(
      [
        owned("V_SERB", "Ore", 10, "Alice"),
        owned("V_ELT", "Ore", 5, "Bob"),
        owned("*AccountStorage_Serbule", "Ore", 1, "Alice"),
      ],
      context({
        includeAlts: true,
        activeCharacter: "Alice",
        activeServer: "Dreva",
        bankKey: ownerKey("Bob", "Dreva"),
        bankHeldItems: new Set(["Ore"]),
        itemMeta: new Map([["Ore", meta(20)]]),
        vaultDetails,
        vaultList: Object.values(vaultDetails),
      }),
    );

    const bobVault = makeVaultId("Bob", "Dreva", "V_ELT", true);
    assert.deepEqual(
      plan.moves.map((m) => ({
        from: m.fromVaultKey,
        to: m.toVaultKey,
        fromName: m.fromVaultName,
        toName: m.toVaultName,
        fromCharacter: m.fromCharacter,
        toCharacter: m.toCharacter,
        cross: m.crossCharacter,
        completed: m.completed,
      })),
      [
        {
          from: makeVaultId("Alice", "Dreva", "V_SERB", true),
          to: bobVault,
          fromName: "Serbule Vault",
          toName: "Eltibule Vault",
          fromCharacter: "Alice",
          toCharacter: "Bob",
          cross: true,
          completed: false,
        },
        {
          from: makeVaultId(
            SHARED_OWNER,
            "Dreva",
            "*AccountStorage_Serbule",
            true,
          ),
          to: bobVault,
          fromName: "Account Storage",
          toName: "Eltibule Vault",
          fromCharacter: "Account",
          toCharacter: "Bob",
          cross: false,
          completed: false,
        },
      ],
    );
  });

  it("marks completed moves and treats a same-zone move as local", () => {
    const details = {
      V_A: {
        npc_friendly_name: "A Vault",
        area: "AreaSerbule",
        area_name: "Serbule",
      },
      V_B: {
        npc_friendly_name: "B Vault",
        area: "AreaSerbule",
        area_name: "Serbule",
      },
    };
    const plan = planConsolidation(
      [owned("V_A", "Ore", 4), owned("V_B", "Ore", 2)],
      context({
        itemMeta: new Map([["Ore", meta(20)]]),
        vaultDetails: details,
        vaultList: Object.values(details),
        completedMoves: new Set(["Ore|V_B|V_A"]),
      }),
    );
    assert.equal(plan.moves.length, 1);
    assert.equal(plan.moves[0].completed, true);
    assert.equal(plan.itemsToMove, 0);
    assert.equal(plan.zoneStops.length, 1);
    assert.equal(plan.zoneStops[0].areaKey, "AreaSerbule");
    assert.equal(plan.zoneStops[0].localMoves.length, 1);
    assert.equal(plan.zoneStops[0].pickups.length, 0);
    assert.equal(plan.zoneStops[0].dropoffs.length, 0);
    assert.equal(plan.zoneStops[0].completed, true);
  });

  it("handles unresolved item metadata without false capacity blocks", () => {
    const plan = planConsolidation(
      [owned("V_SERB", "Mystery", 3), owned("V_ELT", "Mystery", 2)],
      // Tight finite capacity: a non-stackable fallback (maxStack=1) would need
      // an extra slot and block the move; unresolved metadata stays Infinity.
      context({ vaultCapacity: (id) => (id === "V_SERB" ? 1 : null) }),
    );
    assert.equal(plan.moves.length, 1);
    assert.equal(plan.moves[0].toVaultKey, "V_SERB");
    assert.equal(plan.blockedItems.length, 0);
  });
});
