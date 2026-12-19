<template>
  <div class="flex flex-col gap-2">
    <div class="section-heading mb-1">Sections</div>
    <label
      v-for="opt in sectionOptions"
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

interface RecipeItemsPrefs {
  [key: string]: unknown;
  showKnown: boolean;
  showReady: boolean;
  showMissing: boolean;
}

const RECIPE_ITEM_SECTION_DEFAULTS: RecipeItemsPrefs = {
  showKnown: true,
  showReady: true,
  showMissing: true,
};

type SectionPrefKey = "showKnown" | "showReady" | "showMissing";

const sectionOptions: { key: SectionPrefKey; label: string }[] = [
  { key: "showKnown", label: "Already Known" },
  { key: "showReady", label: "Ready to Learn" },
  { key: "showMissing", label: "Missing Requirements" },
];

const { prefs, update } = useViewPrefs<RecipeItemsPrefs>(
  "widget.recipe-items",
  RECIPE_ITEM_SECTION_DEFAULTS,
);
</script>
