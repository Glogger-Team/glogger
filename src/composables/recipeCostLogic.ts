import type { RecipeResultItem } from "../types/gameData/recipes";

export interface IngredientCost {
  item_id: number | null;
  item_name: string;
  stack_size: number;
  chance_to_consume: number;
  expected_quantity: number;
  /** Best unit price (market → craft cost → vendor fallback) */
  unit_price: number | null;
  /** Total cost for this ingredient line */
  total_price: number | null;
  /** How the price was sourced */
  price_source: "market" | "craft" | "vendor" | null;
  /** If craftable, the recursive cost to craft one unit */
  craft_unit_cost: number | null;
  /** If craftable, the recipe name */
  craft_recipe_name: string | null;
  /** Whether item_keys / dynamic ingredient */
  is_dynamic: boolean;
}

export interface RecipeCostBreakdown {
  /** Total cost to craft 1x of this recipe */
  total_cost: number | null;
  /** Per-ingredient breakdown */
  ingredients: IngredientCost[];
  /** True if any ingredient had no price at all */
  has_unknown_prices: boolean;
  /** Cost per output unit (total_cost / output stack size) */
  cost_per_unit: number | null;
}

export interface PriceChoice {
  unitPrice: number | null;
  priceSource: "market" | "craft" | "vendor" | null;
}

/** Vendor fallback estimate: 2× vendor buy value, or null when unknown/zero. */
export function vendorPriceFor(
  vendorValue: number | null | undefined,
): number | null {
  if (vendorValue) return vendorValue * 2;
  return null;
}

/** Effective output per craft (batch size × primary drop chance). */
export function effectiveRecipeOutput(
  resultItem:
    Pick<RecipeResultItem, "stack_size" | "percent_chance"> | undefined,
): number {
  const outputPerCraft = resultItem?.stack_size ?? 1;
  const primaryChance = (resultItem?.percent_chance ?? 100) / 100;
  return outputPerCraft * primaryChance;
}

/** Expected ingredient consumption for one craft batch. */
export function expectedIngredientQuantity(
  stackSize: number,
  chanceToConsume: number | null | undefined,
): number {
  return stackSize * (chanceToConsume ?? 1);
}

/**
 * Pick the cheapest known unit price among market, recursive craft cost, and
 * vendor fallback, classifying which source won (market → craft → vendor ties).
 */
export function chooseIngredientPrice(
  marketPrice: number | null,
  craftCost: number | null,
  vendorPrice: number | null,
): PriceChoice {
  const candidates = [marketPrice, craftCost, vendorPrice].filter(
    (p): p is number => p !== null,
  );
  const unitPrice = candidates.length > 0 ? Math.min(...candidates) : null;
  if (unitPrice === null) return { unitPrice: null, priceSource: null };
  if (marketPrice !== null && unitPrice === marketPrice) {
    return { unitPrice, priceSource: "market" };
  }
  if (craftCost !== null && unitPrice === craftCost) {
    return { unitPrice, priceSource: "craft" };
  }
  return { unitPrice, priceSource: "vendor" };
}

/** Sum priced ingredients and derive the rounded recipe-level totals. */
export function summarizeRecipeBreakdown(
  ingredients: IngredientCost[],
  effectiveOutput: number,
): RecipeCostBreakdown {
  let totalCost = 0;
  let hasUnknown = false;
  for (const ing of ingredients) {
    if (ing.unit_price === null) hasUnknown = true;
    if (ing.total_price !== null) totalCost += ing.total_price;
  }
  return {
    total_cost: totalCost > 0 || !hasUnknown ? Math.round(totalCost) : null,
    ingredients,
    has_unknown_prices: hasUnknown,
    cost_per_unit:
      totalCost > 0 ? Math.round(totalCost / effectiveOutput) : null,
  };
}

export function formatGold(amount: number): string {
  const rounded = Math.round(amount);
  if (rounded >= 0) return rounded.toLocaleString() + "g";
  return "-" + Math.abs(rounded).toLocaleString() + "g";
}
