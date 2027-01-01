# Reconciliation contract (dual-write convention)

Several domains track one quantity through two lanes: an absolute (authoritative but infrequent — character export, report import) and a delta (live but lossy — chat accrual, session accumulation). Every ad-hoc merge of the two has produced one bug class: double-counted or vanished gains when an export, rescan, or character switch lands mid-session.

## Rule

Do not unify the mechanism. Declare the reconciliation per domain, in four fields:

| Field | Meaning |
|---|---|
| Anchor source | Where the absolute comes from, and its cadence. |
| Delta source | Where live accrual comes from. |
| Conflict rule | Which side wins on disagreement, per surface. There is no merge that does not pick a loser — state the loser. |
| Re-anchor points | The enumerated moments the anchor refreshes (load/login, fresh export, rescan). A re-anchor is also a baseline decision: state whether in-flight session progress restarts or backfills. |

New dual-write domains declare all four before shipping. Existing domains migrate opportunistically — no retrofit program.

## Verification shape

Each declared contract carries the same pins the tree already uses per domain:

- Both-orders tests where arrival order varies (twin pattern: `json_additem_twins_converge_*`).
- A re-anchor pin (fresh export mid-session does not move the session total).
- A rescan-convergence pin (repeat runs converge without doubling).

## Worked example (conforming)

Council-wallet estimate (`game_state_commands.rs` `get_currency_estimate`, `gameStateStore.ts` `loadCurrencyEstimate`): anchor is `anchor_amount` at `anchor_at`, seeded by character export; delta is `delta_since` from chat; `estimated = anchor_amount + delta_since`. Anchor wins on fresh export; delta wins intra-session. Re-anchors at load/login and fresh export.

## Known instances

- Currency estimate — conforming (above).
- Currency quantity history (`currency_quantity_history`, v115) — absolute point-in-time series written on character report import (`snapshot_import`), live `GOLD` chat accrual in the same transaction as the council ledger (`chat_event`), periodic `game_state_currencies` snapshots every 30 minutes while live (`periodic`) and live session boundaries (`session_boundary`), which bound every currency to the latest history point at or before the snapshot timestamp. Anchored GOLD uses that point when it is after `anchor_at` or any later history exists; otherwise when the snapshot timestamp is at/after `anchor_at` it uses `anchor_amount` if no bounded point exists (or `anchor_amount + delta_since` when no later history exists), and a snapshot before `anchor_at` uses only a bounded earlier point or drops GOLD (never a future anchor level). Unanchored GOLD and non-GOLD rows prefer the bounded point when `last_confirmed_at` lies after the snapshot or that point is at or after `last_confirmed_at` (or no confirmation exists and later history exists), keep the confirmed row when it is at or before the snapshot and newer, and drop the currency when no bounded point exists while confirmation and later history are in the future; the v103 `council_events` ledger and `get_council_history` contract are unchanged. `delta` is re-derived against the previous strictly-earlier point per character/server/currency (0 for the first point). Rows carry `derived`: `chat_event`, anchored-GOLD `periodic`/`session_boundary` overlays, and any `periodic`/`session_boundary` row bounded from an existing history point (non-GOLD or unanchored GOLD) are derived (they shift with earlier point changes, stopping at the next absolute observation); `snapshot_import`, `manual`, and periodic/session rows recording a fresh confirmed game-state balance are absolute observations (authoritative amounts, barriers). A latest-row same-second chat override preserves the overridden row's `derived` flag, so overriding an unanchored absolute row leaves an absolute barrier with `source = 'chat_event'`. `snapshot_import` is authoritative for import collisions (a later import supersedes same-second chat and rebases later derived rows; an out-of-order chat event does not overwrite any existing non-chat row), while an unanchored same-second chat at the latest row supersedes/aggregates the confirmed snapshot. Provisional pre-anchor chat rows before the first absolute observation are dropped when the first `snapshot_import` arrives with no absolute observation before its timestamp (chat-first and report-first arrivals are equivalent). Chat events at exactly `anchor_at`, or before it with no earlier history point, are treated as already covered by the report snapshot and skipped; out-of-order chat events insert at the real timestamp and shift later derived rows up to the next absolute observation; report/periodic snapshots are idempotent on the `(timestamp, character_name, server_name, currency_key)` PK, and chat events skip history on ledger-guarded replay.
- Statehelm weekly gift totals (`useStatehelmTracker.ts` `mergedGiftsThisWeek` consuming `statehelmTrackerLogic.ts` `mergeWeeklyGiftCounts`, shipped in `b583e786`) — declared (resolves open instance #1):
  - Anchor source: latest character snapshot's per-NPC `gifts_this_week` (VIP report `GiftsThisWeek`, `src-tauri/src/db/character_commands.rs:66-71`, stored per snapshot `src-tauri/src/db/character_commands.rs:357-372`) plus the snapshot's own timestamp; snapshots read latest-first (`src-tauri/src/db/character_commands.rs:533-567`). Authoritative for gifts given while glogger was closed, when the chat path is dead (`useStatehelmTracker.ts` `loadGiftLog` loads the snapshot baseline alongside the gift log, initialized via `buildGiftBaseline` in `statehelmTrackerLogic.ts`). Read in `loadGiftLog` via `get_character_snapshots` + `get_snapshot_npc_favor` (`useStatehelmTracker.ts` `loadGiftLog`).
  - Delta source: `game_state_gift_log` live rows (`get_gift_log`, `src-tauri/src/db/game_state_commands.rs:1110-1139`) — chat `DeltaFavor` gift detection on giftable (uncapped) NPCs (`src-tauri/src/chat_status_dispatch.rs:1866-2015`, gift insert at `1992-2011`; capped Statehelm areas are not auto-counted there — the `add_manual_gift`/`remove_last_gift` commands exist at `src-tauri/src/db/game_state_commands.rs:1141-1185` but are unwired in the current UI) — filtered to the current cap week — Monday 00:00 America/New_York (`currentWeekStart`/`followingWeekStart`, `statehelmTrackerLogic.ts`; `weekStart` computed, `useStatehelmTracker.ts`) in gift-log storage format (`weekStartDbStamp`, `statehelmTrackerLogic.ts`; `weekStartDb` computed, `useStatehelmTracker.ts`), applied by the `giftsThisWeek` week predicate (`countGiftRowsThisWeek`, `statehelmTrackerLogic.ts`; `giftsThisWeek` computed, `useStatehelmTracker.ts`) — and to rows after the anchor (`mergeWeeklyGiftCounts`, `statehelmTrackerLogic.ts`; `mergedGiftsThisWeek` computed, `useStatehelmTracker.ts`).
  - Conflict rule: anchor wins up to the export stamp — live rows at or before it are already inside its counts and never re-added. Totals merge as baseline + post-export rows; the drill-down keeps live rows only and nothing is written back to the gift log (`mergeWeeklyGiftCounts` in `statehelmTrackerLogic.ts`; `npcStatuses` `giftLog` rows in `useStatehelmTracker.ts`).
  - Re-anchor points: every gift-log load re-reads the latest snapshot (`loadGiftLog`, `useStatehelmTracker.ts`); a previous-week snapshot is ignored — the baseline applies only while `anchorDb >= weekStartDbStamp` (`mergeWeeklyGiftCounts`, `statehelmTrackerLogic.ts`), reactive across the Monday reset without a reload; a fresh export becomes the anchor on the next load.

## Non-goals

- No shared merge implementation. Conflict rules differ per domain for real reasons (XP resets within-level balance on ding, currency does not; kills are append-only, inventory is replace-on-import; some domains have no absolute at all). One function would bury those differences.
- No per-commit gate. This convention is review-time only.
