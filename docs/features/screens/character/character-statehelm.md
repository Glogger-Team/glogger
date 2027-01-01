# Statehelm Reputation Tracker

Tracks weekly gift progress for Statehelm NPCs. Each NPC accepts up to 5 gifts per week (weeks reset Monday 00:00 America/New_York — the game's own reset instant, 04:00/05:00 UTC). Shows NPC services (training, storage, vendor) and gift preferences at a glance.

## How It Works

Gift events are detected from `DeltaFavor` JSON chat events, dispatched in `chat_status_dispatch.rs`'s `E::FavorDelta` arm, which resolves the NPC via CDN data and applies the gift-cap/gift-taste rules. When a gift is detected:

1. A favor event is appended to `favor_events`, and the NPC's `game_state_favor` row is touched up for name/recency (the row is not used for delta totals)
2. A separate row is inserted into `game_state_gift_log` with the NPC key, timestamp, and favor delta for positive deltas on giftable NPCs (CDN gift tastes present and not in a gift-capped area; unknown CDN NPCs default to giftable). Drops and gift-capped-area events are skipped; scripted positive payouts on uncapped NPCs can still be logged because the JSON `DeltaFavor` line carries no `is_gift` flag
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
`currentWeekStart` in `statehelmTrackerLogic.ts` (mirrored by the module-private
`weekStart` computed in `useStatehelmTracker.ts`; backend week helpers were
removed with the Player.log pipeline). Visible weekly counts merge the latest
character export's `GiftsThisWeek` baseline with post-export
`game_state_gift_log` rows (`gifted_at >= weekStart`; prior-week snapshots are
ignored — see `docs/architecture/reconciliation-contract.md`). No data is
deleted on reset — old gift logs are retained for history.

## Gift Sources

- Uncapped NPCs: positive chat `DeltaFavor` deltas on giftable CDN NPCs insert gift rows (see How It Works).
- Capped Statehelm NPCs: no automatic backfill/reconcile (the Player.log gift-note backfill / "Rescan logs" flow was retired with the Player.log item pipeline); `add_manual_gift` / `remove_last_gift` commands exist but have no current UI caller, so capped counts are not editable in the current view. See [statehelm-gift-backfill.md](../../statehelm-gift-backfill.md), retained as a historical design record.

## Manual Adjustment

The `add_manual_gift` / `remove_last_gift` commands exist (`favor_delta = 0.0` inserts, delete the most recent current-week gift row) but are not wired to any UI controls in the current Statehelm view. Capped Statehelm counts therefore have no in-app editing or automatic reconcile back to cap notes.

## NPC Card Info

Each card displays:

- **NPC name** (clickable via `NpcInline`)
- **Favor tier** badge (from `game_state_favor`)
- **Gift progress** — dot indicators and count (X / 5), only when the NPC has CDN gift data (`giftTracking`); otherwise no counter and no dots
- **Training** — skills the NPC trains (via `SkillInline`)
- **Storage** — whether they offer storage and at which tiers space increases
- **Vendor** — buying caps per favor tier and item types
- **Gift preferences** — what the NPC likes/loves/hates with pref values

## Filters

- **Hide at/above tier** — dropdown to hide NPCs at or above a chosen favor tier (e.g., hide Soul Mates)
- **Trainers / Vendors / Storage** — checkbox filters (additive: show NPCs matching any checked service)
- **Gift Planner filters** — tier cutoff and "Only NPCs with vault matches" on the planner tab

## Data Sources

| Data | Source |
|------|--------|
| Gift events | `game_state_gift_log` (DB), populated from positive `DeltaFavor` JSON chat deltas on giftable CDN NPCs (`E::FavorDelta` arm; unknown CDN NPCs default giftable) |
| NPC list & preferences | CDN via `gameDataStore.npcsByKey` |
| NPC services | CDN `services` array, parsed via `parseServices()` |
| Favor tiers | `game_state_favor` (DB) via `gameStateStore.favorByNpc` |

## Key Files

- Gift log persistence: `src-tauri/src/chat_status_dispatch.rs` (`FavorDelta` arm)
- Database migration: `src-tauri/src/db/migrations.rs` (v17)
- Tauri commands: `src-tauri/src/db/game_state_commands.rs` (`get_gift_log`, `add_manual_gift`, `remove_last_gift`)
- Frontend composable: `src/composables/useStatehelmTracker.ts`
- Pure tracking logic (week boundaries, gift merging, target selection): `src/composables/statehelmTrackerLogic.ts`
- UI: `src/components/Character/StatehelmView.vue`
- Historical design record: [statehelm-gift-backfill.md](../../statehelm-gift-backfill.md) (retired with the Player.log pipeline)
