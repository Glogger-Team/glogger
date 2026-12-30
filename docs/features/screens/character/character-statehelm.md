# Statehelm Reputation Tracker

Tracks weekly gift progress for Statehelm NPCs. Each NPC accepts up to 5 gifts per week (weeks reset Monday 00:00 America/New_York — the game's own reset instant, 04:00/05:00 UTC). Shows NPC services (training, storage, vendor) and gift preferences at a glance.

## How It Works

Gift events are detected from `FavorDelta` JSON chat events in `chat_status_dispatch`, which resolves the NPC via CDN data and applies the gift-cap/gift-taste rules. When a gift is detected:

1. The favor delta is applied to `game_state_favor` (existing behavior)
2. A separate row is inserted into `game_state_gift_log` with the NPC key, timestamp, and favor delta for positive deltas on giftable NPCs (CDN gift tastes present and not in a gift-capped area; unknown CDN NPCs default to giftable). Drops and gift-capped-area events are skipped; scripted positive payouts on uncapped NPCs can still be logged because `FavorDelta` carries no `is_gift` flag
3. The frontend composable watches the DB-backed favor data (`gameState.favor`, refreshed by `game-state-updated`) and reloads the gift log

## NPC Selection

Statehelm NPCs are identified from CDN data by area alone:

- `area_name` is `AreaStatehelm` (the city) **or** `AreaStatehelmCaves` (the
  sewers — Hamilton, Smoke Tail, Fuzzlebun).

The weekly cap is a Statehelm-region rule (the game's own note: "Statehelm
townsfolk are more sophisticated than villagers elsewhere…"), and it applies in
the sewers too. No CDN field marks the cap, so the area is the signal — and the
**only** signal. `preferences` is a *favourites* list, not a giftability flag:
the CDN omits it for NPCs that still emit `ProcessDeltaFavor(…, True)` lines
(Gossamyr the Great — storage, `AreaStatehelm` — Captain Gregory, Slim Ostren
and Fenna all carry none). Those lines are card readings and scripted payouts,
not gifts the player spent — the exact rows this tracker now refuses to write —
so gating on it hid Statehelm's own storage NPCs. Fully data-driven — new
Statehelm NPCs in future CDN updates appear automatically.

## Weekly Reset

The week boundary is Monday 00:00 America/New_York, computed by
`useStatehelmTracker.getCurrentWeekStart` (frontend; backend week helpers were
removed with the Player.log pipeline). Gift counts are derived by filtering
`game_state_gift_log` entries with `gifted_at >= weekStart`. No data is deleted
on reset — old gift logs are retained for history.

## Gift Sources

- Uncapped NPCs: positive chat `FavorDelta` deltas on giftable CDN NPCs insert gift rows (see How It Works).
- Capped Statehelm NPCs: counts are manual-only via the +/- buttons below; the historical Player.log gift-note backfill / "Rescan logs" reconcile was retired with the Player.log item pipeline (see [statehelm-gift-backfill.md](../../statehelm-gift-backfill.md), retained as a historical design record).

## Manual Adjustment

Users can manually increment/decrement gift counts per NPC using +/- buttons on each card — those render only for NPCs whose gifts can move their reputation (`giftTracking`, i.e. CDN gift data present). Manual additions insert a row with `favor_delta = 0.0`; removals delete the most recent gift log entry for that NPC within the current week. For a tracked NPC, manual changes are the sole source of capped Statehelm counts; there is no automatic reconcile back to cap notes.

## NPC Card Info

Each card displays:

- **NPC name** (clickable via `NpcInline`)
- **Favor tier** badge (from `game_state_favor`)
- **Gift progress** — dot indicators and count (X / 5), only when the NPC has CDN gift data (`giftTracking`); otherwise no counter, no dots, no ± buttons
- **Training** — skills the NPC trains (via `SkillInline`)
- **Storage** — whether they offer storage and at which tiers space increases
- **Vendor** — buying caps per favor tier and item types
- **Gift preferences** — what the NPC likes/loves/hates with pref values

## Filters

- **Hide at/above tier** — dropdown to hide NPCs at or above a chosen favor tier (e.g., hide Soul Mates)
- **Trainers / Vendors / Storage** — checkbox filters (additive: show NPCs matching any checked service)
- **Hide maxed gifts** — hide *tracked* NPCs that already received 5 gifts this week (meaningless for NPCs whose gifts do nothing, so those are kept)
- **Only NPCs whose gifts matter** — opt-in: keep only NPCs with CDN gift data (`giftTracking`), the same set the header's gift total counts

## Data Sources

| Data | Source |
|------|--------|
| Gift events | `game_state_gift_log` (DB), populated from `FavorDelta` chat-status events where the game's signals say a gift was actually spent |
| NPC list & preferences | CDN via `gameDataStore.npcsByKey` |
| NPC services | CDN `services` array, parsed via `parseServices()` |
| Favor tiers | `game_state_favor` (DB) via `gameStateStore.favorByNpc` |

## Key Files

- Gift log persistence: `src-tauri/src/chat_status_dispatch.rs` (`FavorDelta` arm)
- Database migration: `src-tauri/src/db/migrations.rs` (v17)
- Tauri commands: `src-tauri/src/db/game_state_commands.rs` (`get_gift_log`, `add_manual_gift`, `remove_last_gift`)
- Frontend composable: `src/composables/useStatehelmTracker.ts`
- UI: `src/components/Character/StatehelmView.vue`
- Historical design record: [statehelm-gift-backfill.md](../../statehelm-gift-backfill.md) (retired with the Player.log pipeline)
