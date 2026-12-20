/** Recipe Items widget preferences — persisted via useViewPrefs. */

export interface RecipeItemsPrefs {
  [key: string]: unknown;
  showKnown: boolean;
  showReady: boolean;
  showMissing: boolean;
}

export type RecipeItemSectionKey = "showKnown" | "showReady" | "showMissing";

export const RECIPE_ITEMS_PREFS_KEY = "widget.recipe-items";

export const RECIPE_ITEM_SECTION_DEFAULTS: RecipeItemsPrefs = {
  showKnown: true,
  showReady: true,
  showMissing: true,
};

export const RECIPE_ITEM_SECTION_OPTIONS: {
  key: RecipeItemSectionKey;
  label: string;
}[] = [
  { key: "showKnown", label: "Already Known" },
  { key: "showReady", label: "Ready to Learn" },
  { key: "showMissing", label: "Missing Requirements" },
];
