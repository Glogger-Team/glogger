# Widget: Recipe Items

**ID:** `recipe-items` | **Default size:** Medium | **Component:** `widgets/RecipeItemsWidget.vue`

Shows recipe-teaching items (recipe scrolls, skill books) found in the player's inventory and storage, classified by learnability:

- **Already Known** — all recipes bestowed by the item are already learned. Shown with a green "safe to sell" label. These are duplicates and can be safely sold or traded, but some are kept on purpose. This section is not collapsible; each row has a one-way "hide" control that removes it from the list. Hidden items are tracked by `item_id` in the per-character `recipe_items_hidden` SQLite table (v109), so the existing character rename/delete lifecycle carries them with the identity. They can be restored together with the "N hidden · Show all" action; the heading counts only visible rows.
- **Ready to Learn** — the player hasn't learned the recipes yet but meets all skill requirements. Shown with a blue "can learn" label.
- **Missing Requirements** — the player doesn't meet the skill prerequisites. Each entry lists the unmet skills with current/required levels (e.g. "Toolcrafting 12/25").

The widget's gear menu toggles visibility of each category (Already Known, Ready to Learn, Missing Requirements). The choices are persisted app-wide as view preferences under the `widget.recipe-items` key (`showKnown`, `showReady`, `showMissing`, all enabled by default).

Each section shows a scrollable list (max 160px) of `ItemInline` entries. Every row shows where the copies are held — `Inventory` and/or each storage vault (friendly vault name resolved from `get_storage_vault_zones`, falling back to the vault key or `Account Storage (<location>)` for `*AccountStorage_<location>` keys), with the copy count per location (e.g. `Inventory ×2, Serbule Vault ×3`). Only Already Known rows also show a total stack count (`xN`) when the stack is greater than 1; Ready to Learn and Missing Requirements rows do not. The Already Known section adds a per-row one-way hide control and a Show all restore action; Ready to Learn and Missing Requirements are plain lists. A footer counts the distinct recipe item types found across inventory and storage, not the number of copies.

Location granularity is limited to what the game's Storage reports provide: backpack items are grouped as `Inventory` (slot/bag position is not recorded in the import) and storage items keep their `vault_key`. If a storage row has an empty `vault_key`, the backend normalizes its location to `Unknown`.

## Data flow

1. Calls the `find_recipe_items_in_inventory` Tauri command with the active character/server
2. Backend aggregates items from `game_state_inventory` + `game_state_storage`, summing stack sizes by item type and grouping copies into `locations: [{ location, count }]` (`Inventory` for backpack rows, `vault_key` for storage rows; Inventory ordered first, then vault key)
3. For each item with a `BestowRecipes` field, resolves recipe internal names via `GameData::resolve_recipe()`
4. Checks each resolved recipe ID against `game_state_recipes` (row existence marks it known; `completion_count` is 0 on learn)
5. Checks item `SkillReqs` against `game_state_skills` for unmet requirements
6. Results sorted: known first, then learnable, then missing requirements; within the learnable and missing-requirements groups alphabetical by item name, within Already Known by meets-requirements first, then item name

Reloads automatically on a debounced fingerprint change: sorted inventory `item:count` pairs, and sorted storage `vault_key:item_name:stack_size` triples — not on every individual item event.

**Data source:** `find_recipe_items_in_inventory` Tauri command returns the classified items and the character's hidden ids together in one snapshot. It combines CDN item/recipe data with persisted inventory, storage, recipe, skill state and `recipe_items_hidden` from SQLite.
