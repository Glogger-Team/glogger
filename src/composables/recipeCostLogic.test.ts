/**
 * Pins for recipe cost math: vendor fallback, effective output, expected
 * quantity, cheapest-price source selection, breakdown totals, and gold text.
 * Run: `node --test src/composables/recipeCostLogic.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import {
  chooseIngredientPrice,
  effectiveRecipeOutput,
  expectedIngredientQuantity,
  formatGold,
  summarizeRecipeBreakdown,
  vendorPriceFor,
  type IngredientCost,
} from "./recipeCostLogic.ts";

function ingredient(over: Partial<IngredientCost> = {}): IngredientCost {
  return {
    item_id: 1,
    item_name: "Item",
    stack_size: 1,
    chance_to_consume: 1,
    expected_quantity: 1,
    unit_price: null,
    total_price: null,
    price_source: null,
    craft_unit_cost: null,
    craft_recipe_name: null,
    is_dynamic: false,
    ...over,
  };
}

describe("recipe cost scalar math", () => {
  it("uses 2x vendor value as the fallback and ignores zero/unknown values", () => {
    assert.equal(vendorPriceFor(7), 14);
    assert.equal(vendorPriceFor(0), null);
    assert.equal(vendorPriceFor(null), null);
    assert.equal(vendorPriceFor(undefined), null);
  });

  it("computes effective output from stack size and primary drop chance", () => {
    assert.equal(effectiveRecipeOutput(undefined), 1);
    assert.equal(
      effectiveRecipeOutput({ stack_size: 4, percent_chance: null }),
      4,
    );
    assert.equal(
      effectiveRecipeOutput({ stack_size: 4, percent_chance: 50 }),
      2,
    );
    assert.equal(
      effectiveRecipeOutput({ stack_size: 1, percent_chance: 25 }),
      0.25,
    );
  });

  it("multiplies stack size by consume chance with a default of 1", () => {
    assert.equal(expectedIngredientQuantity(4, null), 4);
    assert.equal(expectedIngredientQuantity(4, undefined), 4);
    assert.equal(expectedIngredientQuantity(4, 0.5), 2);
    assert.equal(expectedIngredientQuantity(3, 0.25), 0.75);
  });
});

describe("chooseIngredientPrice", () => {
  it("picks the cheapest of market, craft, and vendor prices", () => {
    assert.deepEqual(chooseIngredientPrice(10, 8, 20), {
      unitPrice: 8,
      priceSource: "craft",
    });
    assert.deepEqual(chooseIngredientPrice(5, 8, 20), {
      unitPrice: 5,
      priceSource: "market",
    });
    assert.deepEqual(chooseIngredientPrice(10, 12, 4), {
      unitPrice: 4,
      priceSource: "vendor",
    });
  });

  it("breaks ties in market -> craft -> vendor order", () => {
    assert.deepEqual(chooseIngredientPrice(5, 5, 9), {
      unitPrice: 5,
      priceSource: "market",
    });
    assert.deepEqual(chooseIngredientPrice(null, 5, 5), {
      unitPrice: 5,
      priceSource: "craft",
    });
    assert.deepEqual(chooseIngredientPrice(null, null, 5), {
      unitPrice: 5,
      priceSource: "vendor",
    });
  });

  it("returns null when no price source is known, while zero prices are valid", () => {
    assert.deepEqual(chooseIngredientPrice(null, null, null), {
      unitPrice: null,
      priceSource: null,
    });
    assert.deepEqual(chooseIngredientPrice(0, 4, null), {
      unitPrice: 0,
      priceSource: "market",
    });
  });
});

describe("summarizeRecipeBreakdown", () => {
  it("sums priced lines and rounds the per-unit cost", () => {
    const result = summarizeRecipeBreakdown(
      [
        ingredient({
          unit_price: 2,
          total_price: 5.2,
          price_source: "market",
        }),
        ingredient({
          unit_price: 3,
          total_price: 5.1,
          price_source: "vendor",
        }),
      ],
      2,
    );
    assert.equal(result.total_cost, 10);
    assert.equal(result.cost_per_unit, 5);
    assert.equal(result.has_unknown_prices, false);
  });

  it("rounds total_cost at half boundaries in both directions", () => {
    const belowHalf = summarizeRecipeBreakdown(
      [
        ingredient({
          unit_price: 4.3,
          total_price: 4.3,
          price_source: "market",
        }),
      ],
      2,
    );
    assert.equal(belowHalf.total_cost, 4);
    assert.equal(belowHalf.cost_per_unit, 2);

    const aboveHalf = summarizeRecipeBreakdown(
      [
        ingredient({
          unit_price: 4.6,
          total_price: 4.6,
          price_source: "market",
        }),
      ],
      2,
    );
    assert.equal(aboveHalf.total_cost, 5);
    assert.equal(aboveHalf.cost_per_unit, 2);
  });

  it("keeps the priced subtotal when another line is unknown", () => {
    const result = summarizeRecipeBreakdown(
      [
        ingredient({
          unit_price: 4,
          total_price: 12,
          price_source: "craft",
        }),
        ingredient({ item_id: null, is_dynamic: true }),
      ],
      3,
    );
    assert.equal(result.total_cost, 12);
    assert.equal(result.cost_per_unit, 4);
    assert.equal(result.has_unknown_prices, true);
  });

  it("returns null totals when every line is unknown or priced at zero", () => {
    const unknown = summarizeRecipeBreakdown(
      [ingredient({ item_id: null, is_dynamic: true })],
      1,
    );
    assert.equal(unknown.total_cost, null);
    assert.equal(unknown.cost_per_unit, null);
    assert.equal(unknown.has_unknown_prices, true);

    const zero = summarizeRecipeBreakdown(
      [ingredient({ unit_price: 0, total_price: 0, price_source: "market" })],
      1,
    );
    assert.equal(zero.total_cost, 0);
    assert.equal(zero.cost_per_unit, null);
    assert.equal(zero.has_unknown_prices, false);
  });

  it("rounds per-unit cost half up and passes the ingredients array through", () => {
    const ingredients = [
      ingredient({ unit_price: 5, total_price: 5, price_source: "market" }),
    ];
    const result = summarizeRecipeBreakdown(ingredients, 2);
    assert.equal(result.total_cost, 5);
    assert.equal(result.cost_per_unit, 3); // Math.round(2.5) === 3
    assert.equal(result.ingredients, ingredients);
  });
});

describe("formatGold", () => {
  // Format through the host default locale so the pins stay stable on
  // non-comma locales while still pinning the rounded integer.
  function localizedGold(rounded: number): string {
    return rounded >= 0
      ? rounded.toLocaleString() + "g"
      : "-" + Math.abs(rounded).toLocaleString() + "g";
  }

  it("rounds and suffixes positive amounts, sign-first for negatives", () => {
    assert.equal(formatGold(1234.6), localizedGold(1235));
    assert.equal(formatGold(1234.4), localizedGold(1234));
    assert.equal(formatGold(0), localizedGold(0));
    assert.equal(formatGold(-1234.4), localizedGold(-1234));
    assert.equal(formatGold(-1234.6), localizedGold(-1235));
  });
});
