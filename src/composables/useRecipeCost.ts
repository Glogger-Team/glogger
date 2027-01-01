import { ref, type Ref } from "vue";
import { useGameDataStore } from "../stores/gameDataStore";
import { useMarketStore } from "../stores/marketStore";
import type { RecipeInfo } from "../types/gameData/recipes";
import {
  chooseIngredientPrice,
  effectiveRecipeOutput,
  expectedIngredientQuantity,
  summarizeRecipeBreakdown,
  vendorPriceFor,
  type IngredientCost,
  type RecipeCostBreakdown,
} from "./recipeCostLogic";

/**
 * Recursively compute the material cost for a recipe.
 *
 * For each ingredient:
 * - Use market price if available
 * - If the ingredient is craftable, recursively compute the craft cost
 *   and use min(market, craft cost) as the effective price
 * - Fall back to estimated price (value × 2) if no market or craft price
 */
export function useRecipeCost() {
  const gameData = useGameDataStore();
  const marketStore = useMarketStore();

  const breakdown = ref<RecipeCostBreakdown | null>(
    null,
  ) as Ref<RecipeCostBreakdown | null>;
  const loading = ref(false);
  let calculateGen = 0;

  function getMarketPrice(itemId: number): number | null {
    const market = marketStore.valuesByItemId[itemId];
    return market ? market.market_value : null;
  }

  /**
   * Compute the cost to craft one unit of a recipe's primary output.
   * Returns null if cost cannot be determined.
   * visited prevents infinite recursion on circular recipes.
   */
  async function computeCraftCostPerUnit(
    recipe: RecipeInfo,
    visited: Set<number>,
  ): Promise<number | null> {
    const effectiveOutput = effectiveRecipeOutput(recipe.result_items[0]);

    let totalCraftCost = 0;
    let hasUnknown = false;

    // Resolve all ingredient items in one batch
    const itemIds = recipe.ingredients
      .filter((i) => i.item_id !== null)
      .map((i) => i.item_id!);
    const items =
      itemIds.length > 0
        ? await gameData.resolveItemsBatch(itemIds.map(String))
        : {};

    for (const ing of recipe.ingredients) {
      const expectedQty = expectedIngredientQuantity(
        ing.stack_size,
        ing.chance_to_consume,
      );

      if (ing.item_id === null) {
        // Dynamic/keyword ingredient — can't price
        hasUnknown = true;
        continue;
      }

      const unitPrice = await resolveIngredientUnitPrice(
        ing.item_id,
        items[String(ing.item_id)]?.value,
        visited,
      );
      if (unitPrice === null) {
        hasUnknown = true;
        continue;
      }
      totalCraftCost += unitPrice * expectedQty;
    }

    if (hasUnknown && totalCraftCost === 0) return null;
    return totalCraftCost / effectiveOutput;
  }

  /**
   * Find the best unit price for an ingredient:
   * market price vs recursive craft cost vs vendor fallback.
   */
  async function resolveIngredientUnitPrice(
    itemId: number,
    vendorValue: number | null | undefined,
    visited: Set<number>,
  ): Promise<number | null> {
    const marketPrice = getMarketPrice(itemId);
    const vendorPrice = vendorPriceFor(vendorValue);

    // Try to compute craft cost if not in a cycle
    let craftCost: number | null = null;
    if (!visited.has(itemId)) {
      const producingRecipes = await gameData.getRecipesForItem(itemId);
      if (producingRecipes.length > 0) {
        visited.add(itemId);
        craftCost = await computeCraftCostPerUnit(producingRecipes[0], visited);
        visited.delete(itemId);
      }
    }

    return chooseIngredientPrice(marketPrice, craftCost, vendorPrice).unitPrice;
  }

  async function computeBreakdown(
    recipe: RecipeInfo,
  ): Promise<RecipeCostBreakdown> {
    const effectiveOutput = effectiveRecipeOutput(recipe.result_items[0]);

    // Resolve all ingredient items in one batch
    const itemIds = recipe.ingredients
      .filter((i) => i.item_id !== null)
      .map((i) => i.item_id!);
    const items =
      itemIds.length > 0
        ? await gameData.resolveItemsBatch(itemIds.map(String))
        : {};

    const ingredientCosts: IngredientCost[] = [];

    for (const ing of recipe.ingredients) {
      const chanceToConsume = ing.chance_to_consume ?? 1;
      const expectedQty = expectedIngredientQuantity(
        ing.stack_size,
        ing.chance_to_consume,
      );
      const isDynamic =
        ing.item_id === null && (ing.item_keys?.length ?? 0) > 0;

      if (ing.item_id === null) {
        ingredientCosts.push({
          item_id: null,
          item_name: ing.description || ing.item_keys?.join(" / ") || "Unknown",
          stack_size: ing.stack_size,
          chance_to_consume: chanceToConsume,
          expected_quantity: expectedQty,
          unit_price: null,
          total_price: null,
          price_source: null,
          craft_unit_cost: null,
          craft_recipe_name: null,
          is_dynamic: isDynamic,
        });
        continue;
      }

      const item = items[String(ing.item_id)];
      const itemName = item?.name || `Item #${ing.item_id}`;
      const vendorValue = item?.value;

      // Get market price
      const marketPrice = getMarketPrice(ing.item_id);
      const vendorPrice = vendorPriceFor(vendorValue);

      // Try craft cost
      let craftCost: number | null = null;
      let craftRecipeName: string | null = null;
      const visited = new Set<number>();
      const producingRecipes = await gameData.getRecipesForItem(ing.item_id);
      if (producingRecipes.length > 0) {
        visited.add(ing.item_id);
        craftCost = await computeCraftCostPerUnit(producingRecipes[0], visited);
        craftRecipeName = producingRecipes[0].name;
      }

      // Pick cheapest
      const { unitPrice, priceSource } = chooseIngredientPrice(
        marketPrice,
        craftCost,
        vendorPrice,
      );
      const totalPrice =
        unitPrice !== null ? Math.round(unitPrice * expectedQty) : null;

      ingredientCosts.push({
        item_id: ing.item_id,
        item_name: itemName,
        stack_size: ing.stack_size,
        chance_to_consume: chanceToConsume,
        expected_quantity: expectedQty,
        unit_price: unitPrice,
        total_price: totalPrice,
        price_source: priceSource,
        craft_unit_cost: craftCost,
        craft_recipe_name: craftRecipeName,
        is_dynamic: isDynamic,
      });
    }

    return summarizeRecipeBreakdown(ingredientCosts, effectiveOutput);
  }

  async function calculate(recipe: RecipeInfo) {
    // Supersede any in-flight calculation: clear the previous recipe's
    // breakdown up front (the template renders breakdown before the
    // loading branch) and guard install/finally on the generation.
    const gen = ++calculateGen;
    breakdown.value = null;
    loading.value = true;
    try {
      const result = await computeBreakdown(recipe);
      if (gen === calculateGen) breakdown.value = result;
    } catch (e) {
      console.error("[useRecipeCost] Failed to compute cost:", e);
      if (gen === calculateGen) breakdown.value = null;
    } finally {
      if (gen === calculateGen) loading.value = false;
    }
  }

  return {
    breakdown,
    loading,
    calculate,
  };
}
