# Widget: Item Trends

**ID:** `item-trends` | **Default size:** Medium | **Component:** `widgets/ItemTrendsWidget.vue`

Tracks one pinned item's quantity over the last 30 days using
`item_quantity_history` (v116).

- **No item pinned**: compact empty state pointing to the widget settings.
- **Pinned item**: `ItemInline` label, latest total count, inventory/storage
  breakdown, signed 30-day net change, and a compact total-quantity line chart
  (`VueUiXy`, downsampled to at most 120 points).
- **Data flow**: `get_item_quantity_history` over a 30-day space-format UTC
  window for the active character/server; reloads on pinned-item/identity
  change and on `item_quantity_history` / inventory / storage
  `game-state-updated` events.
- **Config** (`ItemTrendsWidgetConfig.vue`): `SearchableSelect` fed by
  `get_item_quantity_items`; selection persists in view preferences under
  `widget.item-trends` (`itemName`).
