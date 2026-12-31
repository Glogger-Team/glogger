# Owned quantity changes over time

Consolidates the earlier investigation, the quantity-tracking-over-time plan, and
the time-series history plan (2026-11-27) into one current plan.

## Goal

Track how owned quantities of currencies and items change over time, answering
"how much X on date Y?", "graph gold over time", and "net change this week".
Start with currencies, then expand to item quantities.

## Current state

### Currencies

- Currencies are **not** inventory items. They live in a dedicated `Currencies`
  object in the character export JSON (14 keys observed: `GOLD`,
  `GUILDCREDITS`, `REDWINGTOKENS`, `DRUIDCREDITS`, `WARDENPOINTS`,
  `FAEENERGY`, `LIVEEVENTCREDITS`, `GLAMOUR_CREDITS`, `COMBAT_WISDOM`,
  `BLOOD_OATHS`, `VIDARIA_RENOWN`, `STATEHELM_RENOWN`,
  `STATEHELM_DEMERITS`, `NORALA_TOKENS`).
- Character exports seed `character_currencies` (per-import snapshot rows) and
  anchor `currency_estimate` (v56: `anchor_amount` at `anchor_at`, plus
  `delta_since` from chat). Exports are overwritten by the game, so they do not
  backfill currency history by themselves.
- Chat status parsing detects council/cash changes (`CouncilsChanged`,
  `CoinsLooted`) in `chat_status_parser.rs`; dispatch accrues them through
  `accrue_currency_delta` (`chat_status_dispatch.rs`).
- **Implemented (v103):** per-event council ledger `council_events` (see
  "Council ledger contract" below). This is the delta series for councils.

### Items

- `game_state_inventory` and `game_state_storage` hold current owned state per
  character/server (inventory + vaults). `inventoryItemCounts`,
  `heldItemCounts`, and `ownedItemCounts` in `gameStateStore.ts` derive
  in-memory totals.
- `item_transactions` (v15, v96 per-occurrence identity) is an append-only audit
  trail of item gains/losses (signed quantity, context, source, instance id,
  vault key).
- Storage report import (`*_items_*.json`, Export Storage as JSON in
  Settings → VIP) seeds `game_state_inventory` / `game_state_storage` and writes
  `character_item_snapshots` + `character_snapshot_items`. PG does not
  overwrite old inventory reports in the reports folder, so they are a historical
  backfill source.

### Existing time-series family (no new tables needed)

`item_transactions`, `favor_events` (v91/v97), `chat_xp_awards` +
`xp_snapshot_at` anchor (v101), per-import snapshot children
(`character_currencies`, `character_recipe_completions`, ...),
`combat_wisdom_earns` (v51), `player_messages`, milking/pooping logs.

## Gaps

- Item quantity history, periodic item snapshots, and the item trend UI/widget are
  implemented (v114: `item_quantity_history`, `get_item_quantity_history` /
  `get_item_quantity_at` / `get_item_quantity_items`,
  `backfill_item_quantity_history`, `ItemTrendsView`, `ItemTrendsWidget`).
- No point-in-time absolute quantity history for non-council currencies (14 keys)
  in the live tree yet (`character_currencies` answers per-export balances only;
  councils have a delta ledger `council_events`, v103, and `CouncilWealthView.vue`
  via `get_council_history`). The currency history branch is tracked separately.
- No backend range/point-in-time query commands or trend UI for non-council
  currencies (multi-currency picker, date range, chart).

## Governing rule: the time-question test

A domain keeps history only if a named consumer reads past points (widget,
window query, reconciliation math). Otherwise it stays a last-known-value row.

Precedent: `garden_almanac_history` appended one row per import per season with
zero readers, so v102 dropped it as dead surface. `harvest_almanac` is the same
shape (snapshot-replace, no history). Every history table in this plan ships
with a named consumer.

## `game_state_*` disposition (post-v1 8-set)

| Domain | Live writer | Time question | Disposition |
|---|---|---|---|
| `game_state_area` | coordinator `AreaTransition` arm (upsert) | Travel/time-in-zone is real, but presence is derivable from `chat_messages` timestamps + kill/death area columns | Point-in-time. No table |
| `game_state_npc_vendor` | report seeder (character import: spend/reset, `councils_earned_current`/`vendor_gold_timer_start`) + manual `set_manual_vendor_gold` command (available/max/timer) | Gold availability is transient; per-NPC spend already has a per-import series in `character_npc_favor` | Point-in-time live row. No table |
| `game_state_guild` | none (write-dead since v33; seed-only) | Join/leave log needs a producer that does not exist | No producer, no consumer. Wire-or-drop decision, not history |
| `game_state_directed_goals` | none (write-dead since v33; seed-only) | Completion timestamps belong to the quest-tracking effort when it lands | Point-in-time. No table |
| `game_state_strings` | none (write-dead since v33; seed-only) | Generic KV cache; a key with time semantics gets its own table | Point-in-time. No table |
| `game_state_books` | books watcher + chat dispatch + coordinator (replace on re-read) | "What changed since last export" is a read-time diff of stored `raw_json`; Books/ files are the archive | Point-in-time latest content. No table |
| `game_state_teleportation` | `ingest_teleportation_binds` + mushroom-circle command | Bind moves are rare; no bind-change events parsed today | Point-in-time. No table |
| `game_state_moon` | none (write-dead since v33, world singleton) | Phase is a deterministic function of date | Point-in-time. No table |

None of the 8 gets a history table. Four (`guild`, `directed_goals`, `strings`,
`moon`) are write-dead since v33 (zero live writers/readers outside lifecycle
lists and test seeds) — a wire-or-drop decision for a future slice, not history
scope.

Build triggers (only when a named consumer lands):

- `area`: zone-time/area-history view → presence log (enter/exit events), not
  snapshot sampling.
- `npc_vendor`: vendor-economy view + a restock event source → availability
  series.
- `guild`: guild events exist → join/leave log (or drop the dead table first).
- `directed_goals`: quest-tracking effort wants completion timestamps → ships
  with that effort.
- `strings`: a specific key gains time semantics → a per-key table; `strings`
  itself never gets history.
- `books`: book-diff view → read-time `raw_json` diff, no table.
- `teleportation`: bind-change audit + bind-change events → bind-move log.
- `moon`: only if the game decouples phase from the real moon (override events,
  not nightly snapshots).

## Council ledger contract (implemented, v103)

Named consumer (implemented): council wealth history view
(`CouncilWealthView.vue` via `get_council_history`, mounted in Economics;
timeboxed window query / line graph of council amount over time). The ledger
breaks out the council side of the quantity-history goal; broader
multi-currency trend views remain planned (item trends shipped in v114).

### Schema

```sql
CREATE TABLE IF NOT EXISTS council_events (
    character_name TEXT NOT NULL,
    server_name TEXT NOT NULL,
    event_ts TEXT NOT NULL,        -- space-format naive UTC (v98 contract)
    delta INTEGER NOT NULL,        -- signed; negative = spend/theft/gift
    kind TEXT NOT NULL,            -- 'councils_changed' | 'coins_looted'
    source_line_id TEXT            -- "file:offset" per-occurrence identity
);
CREATE UNIQUE INDEX idx_council_events_line ON council_events(
    character_name, server_name, event_ts, delta, kind,
    COALESCE(source_line_id, ''));
CREATE INDEX idx_council_events_char_ts
    ON council_events(character_name, server_name, event_ts);
```

No PRIMARY KEY (v97 `favor_events` precedent): a plain UNIQUE index treats NULLs
as distinct and rescans would reduplicate; the `COALESCE` expression key keeps
legacy NULL rows collapsing among themselves. `event_ts` is normalized via
`normalize_contract_ts` (`game_state_commands.rs`) so ordering never mixes `T`
and space families. No backfill (pre-existing rows are unrecoverable line
identities, same accepted limit as v96/v97).

### Writer sites

1. Parse (existing): `try_coins_looted`, `try_councils_changed`,
   `try_councils_misc` in `chat_status_parser.rs` produce `CoinsLooted` /
   `CouncilsChanged` events.
2. Dispatch (existing): `CoinsLooted` / `CouncilsChanged` arms in
   `chat_status_dispatch.rs` funnel into `accrue_currency_delta`.
3. `accrue_currency_delta` takes `kind` + `source_line_id` (from
   `DispatchCtx.source_line_id`, populated live as `file:offset` in
   `coordinator.rs`); it wraps the `delta_since` UPDATE and the ledger INSERT in
   one unchecked transaction and returns the same contract (true iff accrued).
4. Gating: the ledger INSERT is not gated on the anchor guard — pre-anchor and
   anchor-less events still happened, and the anchor filter applies at read
   time. `count_currency = false` scan paths record neither accrual nor ledger
   (live owns accumulation).

### Anchor-reconciliation contract

`currency_estimate` (v56) remains the estimate: `anchor_amount` at `anchor_at`
(seed: character-export GOLD, re-anchor on newer export only) plus
`delta_since` from chat. The ledger reconciles against it, never replaces it:

`delta_since == SUM(council_events.delta WHERE event_ts > anchor_at)`

This holds while (a) every post-anchor event accrued exactly once (live owns
accrual; `count_currency = true` rescans double-accrue — the accumulator's
documented limit — while the ledger `OR IGNORE`s to one row), and (b) no
second-granularity same-content twin collapsed on an unstamped line (same
accepted limit as `favor_events`).

Lifecycle: `council_events` is in `SCOPED_TABLES` (`setup_commands.rs`, delete +
rename coverage) and the test seed; it is NOT in `PURGE_TABLES` (time-series are
not age-purged, same as `favor_events` / `chat_xp_awards`).

## Currency & item quantity history

`council_events` covers council deltas. The remaining gap is a point-in-time
absolute series across all currencies and aggregated item totals.

### Data model

**`currency_quantity_history`** (planned)

- Columns: `timestamp`, `character_name`, `server_name`, `currency_key`,
  `amount` (absolute), `delta`, `source`
  (`snapshot_import` / `chat_event` / `periodic` / `session_boundary`).
- Index: `(character_name, server_name, currency_key, timestamp)`.
- PK: `(timestamp, character_name, server_name, currency_key)`.

**`item_quantity_history`** (implemented, v114)

- Columns: `timestamp`, `character_name`, `server_name`, `item_name`,
  `item_type_id`, `inventory_count`, `storage_count`, `total_count`,
  `snapshot_type` (`periodic` / `import`; `session_start` / `session_end` were
  planned values, deferred in ticket 04).
- Index: `(character_name, server_name, item_name, timestamp)` plus
  `(character_name, server_name, timestamp)` for chronological scans.
- Marker table `item_quantity_history_snapshots` (PK `(timestamp,
  character_name, server_name)`) records every snapshot including empty
  snapshots so out-of-order zero-fill sees them.
- PK: `(timestamp, character_name, server_name, item_name)`.
- Writers: Storage report import (`import`), periodic `game_state_inventory` +
  `game_state_storage` snapshots every 30 minutes while live and tailing
  (`periodic`), and historical `*_items_*.json` Reports-directory backfill
  (`backfill_item_quantity_history`, `import`, history-only so old files never
  clobber current state). v114 backfills existing `character_item_snapshots` /
  `character_snapshot_items`. Commands: `get_item_quantity_history`,
  `get_item_quantity_at`, `get_item_quantity_items`. Lifecycle: `SCOPED_TABLES`,
  never `PURGE_TABLES`.

Storage is cheap at expected volumes: the fixture has 1,194 item rows / 920
unique item names. At the 30-minute live cadence, 4 active hours/day gives 8
snapshots/day (≈7.4k rows/day); 24-hour coverage gives 48 snapshots/day (≈44k
rows/day). Assuming roughly 100–250 bytes per row plus index overhead, that is
≈0.7–1.9 MB/day for 4 active hours (≈250–700 MB/year) — acceptable for a local
flat table, though the multi-hour assumption should be revisited if always-on
tailing becomes common. A split report/entries model is still not justified.

### Recording strategy (hybrid)

#### Currencies

1. Event-driven: persist council/coin chat deltas to history (council delta
   ledger exists; extend coverage to the absolute series).
2. Report-based: write absolute currency values on character report import.
3. Periodic: record `game_state_currencies` on a fixed interval while active and
   at session boundaries.

Event-driven alone is insufficient because only council changes are detected
from chat today; other currencies have no chat events.

#### Items (implemented, v114)

Periodic reports of `game_state_inventory` + `game_state_storage` aggregated by
`item_name` every 30 minutes while live (`periodic`), plus report-based writes
on inventory/storage import (`import`) and historical `*_items_*.json`
Reports-directory backfill (`import`, direct history write).
`item_transactions` remains the event-level detail source; quantity history adds
point-in-time totals.

### Backfill

- **Items (implemented, v114):** v114 backfills existing
  `character_item_snapshots` / `character_snapshot_items` in normalized
  timestamp order (`id` tiebreak, collapsing duplicate normalized timestamps);
  `backfill_item_quantity_history` scans historical `*_items_*.json` Storage
  reports in the configured Reports directory for the active character/server
  and inserts history-only `import` rows (does not touch snapshots or
  `game_state_inventory`/`storage`).
- **Currencies:** mine `character_snapshots` / `character_currencies` already in
  the DB. Historical file backfill is limited because character exports are
  overwritten on each export (enable "Automatically Export on Logout" in
  Settings → VIP to keep exports fresh).

### Query patterns

- "How much X on date Y?" — latest row at or before Y
  (`ORDER BY timestamp DESC LIMIT 1`) using the compound index
  (`get_item_quantity_at`; `get_currency_quantity_at` when currency history is
  merged).
- "Graph value over time" — range query returning a time series for direct chart
  rendering (`get_item_quantity_history`; `get_currency_quantity_history` when
  merged).
- "Net change this week" — two point-in-time queries with subtraction (or
  delta-sum over the window where a delta series exists).

## Trend UI

Council wealth history is implemented (`CouncilWealthView.vue` via
`get_council_history`). Item trends are implemented; multi-currency trends
remain planned (currency history work is on a separate tabled branch).

Charts follow the existing `vue-data-ui` pattern (`VueUiXy` line/area charts,
see `LootDonutChart.vue`). Lives in Economics.

- **Multi-currency trends view (planned):** currency picker using
  `CURRENCY_DISPLAY_ORDER`, date range selector, line chart.
- **Item trends view (implemented, v114):** `ItemTrendsView.vue` in Economics —
  searchable item picker (`get_item_quantity_items`), `TimeRangeSelector` date
  range, three-series line chart (total / inventory / storage), summary stats,
  and "Backfill reports" action (`backfill_item_quantity_history`).
- **Dashboard widget (implemented):** `ItemTrendsWidget.vue` (registered as
  `item-trends`) with `ItemTrendsWidgetConfig.vue` pinned-item picker under the
  `widget.item-trends` view preference; shows latest counts, 30-day net, and a
  compact total-quantity chart.
- Time range presets (shared `TimeRangeSelector`): Today, All time, 1D, 7D, 1M,
  3M, 6M, 1Y, custom, and saved windows; the dashboard widget uses a fixed
  rolling 30-day window.

## Phases

1. **Currency history infrastructure** — `currency_quantity_history` migration,
   Tauri insert/query commands, write on character report import, backfill from
   existing `character_snapshots` / `character_currencies`.
2. **Live currency persistence** — persist council/coin chat events to the
   absolute currency history and record periodic `game_state_currencies`
   snapshots (e.g. every 30 minutes while active) + session boundaries.
3. **Multi-currency trends UI** — `CurrencyTrendsView` with chart, currency picker,
   date range.
4. **Item quantity history** — **implemented (v114)**: `item_quantity_history`
   migration + snapshot backfill, periodic inventory+storage snapshots while
   live, report-import writes, and historical `*_items_*.json` Reports-directory
   backfill command.
5. **Item trends UI** — **implemented**: `ItemTrendsView` in Economics (searchable
   item picker, date range, total/inventory/storage chart, summary, backfill
   action) and the pinned-item `ItemTrendsWidget` dashboard widget.

## Open questions

1. **Non-council currency change events:** only council/coin changes are parsed
   from chat today. Are there chat/log messages for other currency changes? If
   not, non-council currencies rely on report/periodic snapshots between
   exports.
2. **Session boundary detection:** what reliable session start/end signal should
   trigger boundary reports? (Parser/coordinator lifecycle events are the
   candidate; confirm before implementing.)
3. **Character export frequency:** currency backfill depends on how often users
   export. "Automatically Export on Logout" (Settings → VIP) reduces gaps but is
   opt-in.

## Non-goals

- Timeboxed-view changes and vendor/anchor semantics beyond what the council
  ledger contract states (anchor is read-only here).
- A `character_currencies` absolutes-history redesign (per-import rows already
  answer per-export balances; the wealth view pins level via the anchor).
- History tables for the post-v1 `game_state_*` domains without a named
  consumer.
- Schema, backend, or UI implementation in this docs ticket.
