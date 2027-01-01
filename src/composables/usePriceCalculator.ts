import { computed, type Ref } from "vue";
import type { FeeConfig, FlattenedMaterial } from "../types/crafting";
import { calculatePrice, type PriceCalculation } from "./priceCalculatorLogic";

export function usePriceCalculator(
  flatMaterials: Ref<Map<string, FlattenedMaterial>>,
  materialPrices: Ref<
    Map<
      string,
      { unitPrice: number | null; source: "market" | "craft" | "vendor" | null }
    >
  >,
  customerProvides: Ref<Record<string, number>>,
  feeConfig: Ref<FeeConfig>,
  totalCrafts: Ref<number>,
) {
  const calculation = computed<PriceCalculation>(() =>
    calculatePrice({
      flatMaterials: flatMaterials.value,
      materialPrices: materialPrices.value,
      customerProvides: customerProvides.value,
      feeConfig: feeConfig.value,
      totalCrafts: totalCrafts.value,
    }),
  );

  return { calculation };
}
