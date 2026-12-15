# Widget: Recipe Items

**ID:** `recipe-items` | **Default size:** Medium | **Component:** `widgets/RecipeItemsWidget.vue`

Shows recipe-teaching items (recipe scrolls, skill books) found in the player's inventory and storage, classified by learnability:

- **Already Known** — all recipes bestowed by the item are already learned. Shown with a green "safe to sell" label. These are duplicates and can be safely sold or traded, but some are kept on purpose. This section is collapsible (state persisted), and each row has a one-way "hide" control that removes it from the list. Hidden items are tracked by `item_id` in the per-character `recipe_items_hidden` SQLite table (v109), so the existing character rename/delete lifecycle carries them with the identity. A minimal settings-save gate around character lifecycle invokes keeps stale full-object saves from overwriting committed backend state. They can be restored together with the "N hidden · Show all" action (also reachable while collapsed); the heading counts only visible rows.
- **Ready to Learn** — the player hasn't learned the recipes yet but meets all skill requirements. Shown with a blue "can learn" label.
- **Missing Requirements** — the player doesn't meet the skill prerequisites. Each entry lists the unmet skills with current/required levels (e.g. "Toolcrafting 12/25").

Each section shows a scrollable list (max 160px) of `ItemInline` entries. Only Already Known rows show a stack count (`xN`) when the stack is greater than 1; Ready to Learn and Missing Requirements rows do not. The Already Known section adds a per-row one-way hide control and a Show all restore action; Ready to Learn and Missing Requirements are plain lists. A footer counts the distinct recipe item types found across inventory and storage, not the number of copies.

**Legacy prefs migration:** At startup, before any character lifecycle op, a single backend pass moves every legacy `dashboard.recipe-items-known.hidden:*` key into `recipe_items_hidden`, groups ids by the decoded `character@server` identity, and removes only keys whose extraction produced ids. Malformed or empty entries stay for a later retry. Inserts use `INSERT OR IGNORE`, preserving ids already written by the widget.

## Data flow

1. Calls the `find_recipe_items_in_inventory` Tauri command with the active character/server
2. Backend aggregates items from `game_state_inventory` + `game_state_storage`, summing stack sizes by item type
3. For each item with a `BestowRecipes` field, resolves recipe internal names via `GameData::resolve_recipe()`
4. Checks each resolved recipe ID against `game_state_recipes` (row existence marks it known; `completion_count` is 0 on learn)
5. Checks item `SkillReqs` against `game_state_skills` for unmet requirements
6. Results sorted: known first, then learnable, then missing requirements, alphabetical within each group

Reloads automatically on a debounced fingerprint change: sorted inventory `item:count` pairs, and sorted storage `item_name:stack_size` pairs — not on every individual item event.

**Data source:** `find_recipe_items_in_inventory` Tauri command. Combines CDN item/recipe data with persisted inventory, storage, recipe, and skill state from SQLite.
