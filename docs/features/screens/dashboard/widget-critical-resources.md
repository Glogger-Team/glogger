# Widget: Critical Resources

**ID:** `critical-resources` | **Default size:** Small | **Component:** `widgets/CriticalResourcesWidget.vue`

Displays quantities of tracked valuable items at a glance:

- Each row shows an `ItemInline` (hoverable, clickable) with the owned count (gold text, right-aligned)
- Items with 0 count render dimmed
- Default tracked items: Diamond, Amethyst, Aquamarine, Eternal Greens, Salt, Fire Dust

Uses `gameStateStore.ownedItemCounts[itemName]`, which aggregates persisted inventory (database) plus storage; the former live session-event inventory input is dark after the PlayerEvent pipeline removal.

## Configuration

`CriticalResourcesConfig.vue` exists in the codebase but is not wired into the dashboard registry (no `configComponent`, so no gear/config popover on this card). The tracked item list is therefore driven by the `widget.critical-resources` view preference defaults (or any persisted value) and currently defaults to: Diamond, Amethyst, Aquamarine, Eternal Greens, Salt, Fire Dust.

**Data source:** `gameStateStore.ownedItemCounts`. Persistent (database inventory + storage); live session-event input dark/removed.
