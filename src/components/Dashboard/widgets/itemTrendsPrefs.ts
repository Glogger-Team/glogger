/** Item trends widget preferences — persisted via useViewPrefs. */

export interface ItemTrendsPrefs {
  [key: string]: unknown;
  itemName: string;
}

export const ITEM_TRENDS_PREFS_KEY = "widget.item-trends";

export const ITEM_TRENDS_PREFS_DEFAULTS: ItemTrendsPrefs = {
  itemName: "",
};
