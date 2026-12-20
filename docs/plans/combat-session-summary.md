# Combat Session Summary with Honest Loot Attribution

## Problem Statement

The Combat view shows a live session's kills, deaths, XP, Combat Wisdom and event
log. The arbitrary-time-window Activity panel lives under Economics → Farming →
Activity. The Combat view has no view of what was looted during that live
session, and the item ledger (`item_transactions`) cannot be naively folded
into kills: receipts may carry no corpse entity (English
`[Status]` lines), may belong to group kills (which emit no `FATALITY` kill
row), or may arrive from non-kill loot sources. The old `enemy_kill_loot` link
table was dropped in v99 in favour of the read-time `kill_receipt_join_on`
predicate in `kill_tracking_commands.rs`.

## Settled Decisions

### Session definition

The summary follows the existing live session in `combatStore`:
`startedAt` is the first live combat event, cleared by the "Reset session"
button. The backend read uses the inclusive UTC window `[startedAt, now]`
supplied by the frontend, reusing the space-format naive UTC contract the chat
pipeline stores. It is a live read-only view with no persisted session history;
the Economics → Farming → Activity panel remains the arbitrary-time-window
reader. When `startedAt` is absent (before the first live event or after reset)
the summary is hidden. Legacy NULL-identity rows and time-only legacy stamps
fall outside the explicit character/server and dated window filters.

### Commands and attribution

Existing `get_timeboxed_kills` / `get_timeboxed_loot` / `get_timeboxed_xp`
return raw window totals without kill attribution; `get_enemy_kill_stats`
is an all-time per-enemy reader that drops unattributed receipts. One new
read-only command joins the existing tables:

`get_combat_session_summary(start_ts, end_ts, character_name, server_name)`

It lives in `kill_tracking_commands.rs` beside the shared match rule, is
registered in `lib.rs`, and uses no new tables, writes or migrations. Every
read is strictly scoped to the requested non-empty character/server.
`kill_receipt_join_on` is reused unchanged: matching means same identity,
matching corpse entity id, inclusive 30-minute window, newest-kill-wins. Only
`item_transactions` rows with `context = 'loot' AND quantity > 0` are loot
receipts. A receipt in the session window is attributed only when it joins a
kill in the session window; otherwise it is an unattributed receipt.

### Three buckets and the death veto

The response partitions the session honestly:

- **Attributed loot** — `context = 'loot' AND quantity > 0` receipts joined to a
  session kill, grouped by item with quantity, receipt count and distinct kill
  count.
- **Unattributed receipts** — loot receipts in the same identity/window with no
  session kill match, grouped by item; never folded into a kill.
- **Kills with nothing attributed** — session kills with no attributed receipt,
  listed per kill (enemy, killed_at) and counted.

A lootless session kill followed by a same-identity player death in the
inclusive 5-minute forward window (`character_deaths`, via
`death_veto_window_on`) is excluded from the third bucket and reported
separately as `vetoed_kills`, matching the drop-rate denominator's player-death
veto. `total_kills = kills_with_loot + kills_without_loot + vetoed_kills`.
Inverted windows return an empty summary; empty bounds or identity are errors.

### UI and existing data

A new `CombatSessionSummaryPanel` is rendered inside `CombatView` when a live
session exists. It renders a session-loot summary (a strip of kill counts —
total kills, kills with matched loot, kills with no matched loot, kills
excluded by the player-death veto, and unmatched drops — plus three side-by-side
bucket cards covering loot matched to a session kill, loot not matched to a
session kill, and kills with no matched loot) with list rows (no new data
tables or raw `<table>` elements); the session window itself is carried by the
enclosing `CombatView` "Live session" card (started/elapsed). It refreshes on
`startedAt` or active character/server changes, on live kill, death and loot
status events, and on the dedicated `loot-receipt-updated` signal emitted when
a JSON `AddItem` receipt inserts a ledger row or stamps/enriches an existing
English twin row. It ignores replay-preview envelopes, guards stale responses
with a monotonic sequence and surfaces fetch errors inline. Existing XP,
kills/hr, XP/hr and enemy/skill breakdowns remain; no XP/rates or loot-value
claims are added to this summary.

## Out of Scope

- Persisting sessions, new tables, migrations, write-back or new kill tracking.
- Resurrecting the dead `enemy_kill_loot` link table or the Player.log
  corpse-search pipeline.
- Attributing receipts with no corpse entity, group kills without `FATALITY`,
  or receipts outside the join window; they stay in the unattributed bucket.
- Loot valuation, price joins, XP inclusion in the new summary, and session
  history browsing.
- Changing existing kill-tracking commands, import/export shapes or the
  Economics → Farming → Activity time-window panel.

## Testing Decisions

- Rust DB/command tests cover the three-bucket partition, attributed receipts
  and item/kill counts, unattributed receipts (including NULL-entity, non-loot
  context and out-of-window receipts), the player-death veto and its forward
  5-minute boundary, strict character/server scope, inclusive/outside window
  bounds, inverted/empty windows, rescan-safe kill replay, and a covering-index
  plan pin for the attributed query.
- Specta freshness pin covers the new payload shapes (`killTracking.specta.ts`).
- A pure frontend helper pins the UTC space-format session window builder.
- Verification runs the targeted tests, `cargo test --lib`, `npm run build` and
  `mise run lint:full` on the committed tree.
