/**
 * Pins for the crafting price-calculator math: customer-provides clamping,
 * per-material rounding, unknown-price tracking, fee bases, and totals.
 * Run: `node --test src/composables/priceCalculatorLogic.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import type { FeeConfig, FlattenedMaterial } from "../types/crafting.ts";
import { calculatePrice } from "./priceCalculatorLogic.ts";

function material(
  over: Partial<FlattenedMaterial> & {
    key: string;
    item_name: string;
    expected_quantity: number;
  },
): FlattenedMaterial {
  return {
    item_id: 1,
    quantity: 1,
    chance_to_consume: 1,
    is_dynamic: false,
    item_keys: [],
    is_craftable: false,
    ...over,
  };
}

function fee(over: Partial<FeeConfig> = {}): FeeConfig {
  return {
    per_craft_fee: 0,
    material_pct: 0,
    material_pct_basis: "total",
    flat_fee: 0,
    ...over,
  };
}

describe("calculatePrice", () => {
  it("splits customer-provided and player-provided material costs with rounding", () => {
    const flatMaterials = new Map<string, FlattenedMaterial>([
      [
        "1",
        material({
          key: "1",
          item_id: 10,
          item_name: "Ore",
          expected_quantity: 3,
        }),
      ],
      [
        "2",
        material({
          key: "2",
          item_id: 20,
          item_name: "Cloth",
          expected_quantity: 2,
        }),
      ],
    ]);
    const materialPrices = new Map<
      string,
      { unitPrice: number | null; source: "market" | "craft" | "vendor" | null }
    >([
      ["1", { unitPrice: 2.5, source: "market" }],
      ["2", { unitPrice: 3.4, source: "craft" }],
    ]);

    const result = calculatePrice({
      flatMaterials,
      materialPrices,
      customerProvides: { "1": 1, "2": 5 },
      feeConfig: fee(),
      totalCrafts: 2,
    });

    assert.equal(result.materials.length, 2);
    assert.deepEqual(result.materials[0], {
      key: "1",
      item_id: 10,
      item_name: "Ore",
      quantity_needed: 3,
      customer_provides: 1,
      you_provide: 2,
      unit_price: 2.5,
      price_source: "market",
      your_cost: 5,
      their_value: 3,
    });
    // customerProvides is clamped to the expected quantity.
    assert.deepEqual(result.materials[1], {
      key: "2",
      item_id: 20,
      item_name: "Cloth",
      quantity_needed: 2,
      customer_provides: 2,
      you_provide: 0,
      unit_price: 3.4,
      price_source: "craft",
      your_cost: 0,
      their_value: 7,
    });
    assert.equal(result.yourMaterialCost, 5);
    assert.equal(result.theirMaterialValue, 10);
    assert.equal(result.totalMaterialCost, 15);
    assert.equal(result.hasUnknownPrices, false);
    assert.equal(result.chargeCustomer, 5);
  });

  it("applies per-craft, percentage-basis, and flat fees to the player's charge", () => {
    const base = {
      flatMaterials: new Map<string, FlattenedMaterial>([
        [
          "1",
          material({
            key: "1",
            item_name: "A",
            expected_quantity: 2,
          }),
        ],
      ]),
      materialPrices: new Map([
        ["1", { unitPrice: 10, source: "market" as const }],
      ]),
      customerProvides: { "1": 1 },
      totalCrafts: 3,
    };

    const yours = calculatePrice({
      ...base,
      feeConfig: fee({
        per_craft_fee: 5,
        material_pct: 10,
        material_pct_basis: "yours",
        flat_fee: 7,
      }),
    });
    // Your cost = 10 (1 provided by customer), pct fee = round(10% * 10) = 1.
    assert.equal(yours.yourMaterialCost, 10);
    assert.equal(yours.theirMaterialValue, 10);
    assert.equal(yours.perCraftTotal, 15);
    assert.equal(yours.materialPctFee, 1);
    assert.equal(yours.flatFee, 7);
    assert.equal(yours.totalFee, 23);
    assert.equal(yours.chargeCustomer, 33);

    const theirs = calculatePrice({
      ...base,
      feeConfig: fee({ material_pct: 15, material_pct_basis: "theirs" }),
    });
    assert.equal(theirs.materialPctFee, 2); // round(15% * 10) = round(1.5) = 2
    assert.equal(theirs.chargeCustomer, 12);

    const total = calculatePrice({
      ...base,
      feeConfig: fee({ material_pct: 12.5, material_pct_basis: "total" }),
    });
    assert.equal(total.materialPctFee, 3); // round(12.5% * 20) = round(2.5) = 3
    assert.equal(total.chargeCustomer, 13);
  });

  it("marks unknown prices and leaves their costs null without zeroing known lines", () => {
    const result = calculatePrice({
      flatMaterials: new Map<string, FlattenedMaterial>([
        [
          "known",
          material({ key: "known", item_name: "Known", expected_quantity: 4 }),
        ],
        [
          "unknown",
          material({
            key: "unknown",
            item_name: "Unknown",
            expected_quantity: 4,
          }),
        ],
      ]),
      materialPrices: new Map([
        ["known", { unitPrice: 4, source: "vendor" as const }],
        ["unknown", { unitPrice: null, source: null }],
      ]),
      customerProvides: {},
      feeConfig: fee({ flat_fee: 3 }),
      totalCrafts: 1,
    });

    assert.equal(result.hasUnknownPrices, true);
    assert.deepEqual(result.materials[1], {
      key: "unknown",
      item_id: 1,
      item_name: "Unknown",
      quantity_needed: 4,
      customer_provides: 0,
      you_provide: 4,
      unit_price: null,
      price_source: null,
      your_cost: null,
      their_value: null,
    });
    assert.equal(result.yourMaterialCost, 16);
    assert.equal(result.chargeCustomer, 19);
  });

  it("rounds material costs and percentage fees below half toward the nearest integer", () => {
    const result = calculatePrice({
      flatMaterials: new Map<string, FlattenedMaterial>([
        ["a", material({ key: "a", item_name: "A", expected_quantity: 2 })],
      ]),
      materialPrices: new Map([
        ["a", { unitPrice: 2.4, source: "market" as const }],
      ]),
      customerProvides: { a: 1 },
      feeConfig: fee({ material_pct: 20, material_pct_basis: "yours" }),
      totalCrafts: 1,
    });
    // 1 unit each side at 2.4 rounds to 2; fee = round(20% * 2) = round(0.4) = 0.
    assert.equal(result.materials[0].your_cost, 2);
    assert.equal(result.materials[0].their_value, 2);
    assert.equal(result.yourMaterialCost, 2);
    assert.equal(result.theirMaterialValue, 2);
    assert.equal(result.materialPctFee, 0);
    assert.equal(result.chargeCustomer, 2);
  });

  it("charges a flat fee even with no materials", () => {
    const result = calculatePrice({
      flatMaterials: new Map(),
      materialPrices: new Map(),
      customerProvides: {},
      feeConfig: fee({ flat_fee: 12, per_craft_fee: 2 }),
      totalCrafts: 4,
    });
    assert.deepEqual(result.materials, []);
    assert.equal(result.hasUnknownPrices, false);
    assert.equal(result.perCraftTotal, 8);
    assert.equal(result.chargeCustomer, 20);
  });
});
