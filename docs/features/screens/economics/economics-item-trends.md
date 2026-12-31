# Economics: Item Trends

Item quantity trends over time, backed by `item_quantity_history` (v114).

## UI

- **Searchable item picker** (`SearchableSelect`) lists items with recorded
  history for the active character/server via `get_item_quantity_items`.
- **Time range selector** shares the standard `TimeRangeSelector` presets
  (Today, All time, 1D, 7D, 1M, 3M, 6M, 1Y, custom, saved windows).
- **Summary stats**: latest total, inventory, storage, net change in the
  selected window, and point count.
- **Line chart** (`VueUiXy`) plots total, inventory, and storage counts over the
  selected window (downsampled to at most 400 points for rendering while keeping
  the first and last point).
- **Backfill reports** button calls `backfill_item_quantity_history` to scan
  historical `*_items_*.json` Storage reports in the configured Reports
  directory for the active character/server and insert history-only `import`
  rows (duplicates are ignored; current snapshots and game state are untouched).

## Data flow

1. `get_item_quantity_items` returns the latest row per item for the picker.
2. Selecting an item queries `get_item_quantity_history` with the current
   range; `get_item_quantity_at` supports point-in-time lookups.
3. The view reloads when identity or range changes, when an
   `item_quantity_history` `game-state-updated` domain fires (backfill and
   periodic snapshot writes; inventory/storage events also reload), and after a
   manual backfill.
4. Writers feeding the table:
   - Storage report import (`import`) aggregates `IsInInventory` rows as
     inventory stack totals and other rows as storage totals per item name.
   - Periodic coordinator snapshots every 30 minutes while live and tailing
     (`periodic`) aggregate `game_state_inventory` + `game_state_storage`.
   - Historical report-file backfill (`import`, history-only).
   - v114 migration backfills existing `character_item_snapshots` /
     `character_snapshot_items`.
