# Gardening Helper

Real-time garden plot tracking with inventory integration, complementary to the almanac widget.

## Status

Phase 0 (almanac widget) is shipped. Phase 1 is **blocked on a report/export field carrying per-plot garden state** (plot id, crop, growth/water/harvest state, area). The live client's verbose `Player.log` `EntityDescriptionUpdated` stream went dark 2026-10-21 and its parser was removed — do not resurrect Player.log tracking.

## Data Source (waiting on export/report field)

When an export field lands, each plot row needs:

- **plot entity/id**: persistent per plot, enables lifecycle tracking
- **crop name** (e.g., "Ripe Onion", "Thirsty Barley")
- **state**: Thirsty → Growing → Hungry → Growing → Ripe
- **action/interaction hint** ("Water Barley", "Harvest Potato") if exposed
- **growth/scale** (correlates with progress) if exposed
- **area name**

## Backend Persistence Plan (blocked)

When the source field exists, ingest export rows into a `garden_plots` table (character, server, plot id, crop_name, state, action, scale, area_name, first_seen_at, last_updated_at) and expose a `get_garden_plots` Tauri command. The report import replaces the per-character slice; no live event handler is planned.

## Inventory Integration

Query `game_state_inventory` (and storage) for gardening items (seeds, fertilizer, water) filtered by CDN keywords or name patterns. Cross-reference: thirsty plots → water count, hungry plots → fertilizer count.

## UI: Dashboard Widget

Medium-size widget with:

- Summary bar: "3 need water | 1 needs fertilizer | 2 growing | 4 ready"
- Plot list grouped by area, state-colored badges
- Inventory sidebar showing relevant supply counts
- Almanac cross-reference: gold badge when crop+zone has active bonus

## Relationship to Almanac Widget

- **Almanac**: "What should I plant?" (server-wide bonus events)
- **Garden Plots**: "What do my plants need right now?" (player's actual plots)
- Cross-reference: highlight planted crops with active almanac bonuses
- Both live under the single "Gardening" dashboard widget, as tabs or sections

## Phases

### Phase 0: Almanac widget + history (DONE)

- `get_garden_almanac` Tauri command (history command removed with the dead history table in v102)
- Migration v41: `garden_almanac` + `garden_almanac_history` tables
- Coordinator replaces the snapshot on each almanac ingest (rescan-safe no-op; history writes removed in v102)
- `GardenAlmanacWidget.vue` registered as "Gardening" in dashboardWidgets.ts
- Shows active bonuses with countdown timers, upcoming events, and empty-state prompt

### Phase 1: Backend export ingest + persistence (BLOCKED — needs export plot-state field)

- Export/report source carrying garden plot state (no Player.log `EntityDescriptionUpdated` source)
- Garden state classification
- Migration for garden_plots table
- `get_garden_plots` Tauri command

### Phase 2: Basic widget

- Add garden plots tab/section to Gardening widget
- Plot list grouped by area, state-colored badges

### Phase 3: Inventory integration

- `get_garden_inventory` command
- Supply count display, cross-reference with plot states

### Phase 4: Almanac cross-reference

- Query garden_almanac for active bonuses, show badges on matching plots

### Phase 5: History + analytics (future)

- garden_plot_history table, average grow times, yield tracking
- Season rotation patterns (needs a new history design — v102 dropped the unconsumed `garden_almanac_history` log)

## Key Files

- [game_state.rs](../../src-tauri/src/game_state.rs) — game-state storage/schema conventions
- [migrations.rs](../../src-tauri/src/db/migrations.rs) — garden_plots table (future)
- [game_state_commands.rs](../../src-tauri/src/db/game_state_commands.rs) — new commands (future)
- [capture-analysis-results.md](../architecture/capture-analysis-results.md) — historical capture analysis
