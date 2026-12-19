<template>
  <div class="flex flex-col gap-2">
    <div class="section-heading mb-1">Sections</div>
    <label
      v-for="opt in RECIPE_ITEM_SECTION_OPTIONS"
      :key="opt.key"
      class="flex items-center gap-2 cursor-pointer"
    >
      <input
        type="checkbox"
        :checked="!!prefs[opt.key]"
        class="accent-accent-gold"
        @change="
          update({ [opt.key]: ($event.target as HTMLInputElement).checked })
        "
      />
      <span>{{ opt.label }}</span>
    </label>
  </div>
</template>

<script setup lang="ts">
import { useViewPrefs } from "../../../composables/useViewPrefs";
import {
  RECIPE_ITEM_SECTION_DEFAULTS,
  RECIPE_ITEM_SECTION_OPTIONS,
  RECIPE_ITEMS_PREFS_KEY,
  type RecipeItemsPrefs,
} from "./recipeItemsPrefs";

const { prefs, update } = useViewPrefs<RecipeItemsPrefs>(
  RECIPE_ITEMS_PREFS_KEY,
  RECIPE_ITEM_SECTION_DEFAULTS,
);
</script>
