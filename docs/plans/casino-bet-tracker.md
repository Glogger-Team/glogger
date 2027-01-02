# Casino Arena Bet Tracker

Parse arena fight announcements, bet confirmations, and outcomes. Track bet history with win/loss stats and P&L.

## Status

- **Phase 0 (log capture): DONE.** Real samples confirmed — see "Confirmed Log Events" below.
- **Fighter prediction tracker: SHIPPED** (the "who wins most often" subset the user asked for). Kuzavek's `[NPC Chatter]` intro/result narration is parsed into resolved matches, no manual tips:
  - `arena_parser.rs` — stateful `ArenaTracker` (intro pair → result line), 7-fighter seed roster + auto-discovery.
  - `db/arena_commands.rs` + migration v64 (`arena_matches`) — records + aggregates (per-fighter W/L, directed H2H matrix, recent), chat-log backfill.
  - `coordinator.rs` wiring (live) + startup backfill in `lib.rs`.
  - `ArenaWidget.vue` (`arena` dashboard widget) — rankings, H2H matrix, matchup predictor (H2H ≥3 samples, else overall win rate).
- **Betting/P&L half: SHIPPED.** `arena_parser.rs` — stateful `ArenaBetTracker` resolves the player's own wager from `Player.log` NPC 5712 talk screens (`Confirm Bet`) and correlates the payout with the fight outcome. `db/arena_commands.rs` + migration v65 (`arena_bets`, dedup via `idx_arena_bets_dedup`) persist them with `record_arena_bet` and aggregate them into `ArenaStats.betting` via `get_arena_stats`; startup backfill is `backfill_arena_bets_from_player_logs` (both registered in `lib.rs`). Rendered by `ArenaWidget.vue` — personal betting rate + P&L in the header next to the fighter tracker.

## Confirmed Log Events (captured from real logs)

- **Fighters + matchup** (`Chat.log`, `[NPC Chatter] Kuzavek:`): `Introducing our two competitors! On the far side is ... OTIS!` then `And on the side nearest me is Leo ...!`
- **Result** (`Chat.log`): `<X> wins!` / `<X> loses!` / `<X> has been defeated!` / `... has fallen` / `... is down`. Winner named OR loser named; wording is highly variable, so resolution is scoped to the already-known pending pair.
- **Bet placement + odds** (`Player.log`, NPC 5712 "Kuzavek"): `ProcessTalkScreen(5712, "Confirm Bet", "You are betting <em>7500</em> Councils that Otis defeats Leo... you will receive <em>14250</em> Councils...")` — wager, pick, opponent, payout.
- **Payout**: win → `ProcessScreenText(CombatInfo, "You received N Councils.")` (generic — must gate on expected amount + area + time); loss → no line.

## Other Log Events

Arena captures now exist (see "Confirmed Log Events" above), and the events below are handled by the shipped parsers (`ArenaTracker` / `ArenaBetTracker`); kept here as reference:

- `ProcessScreenText` — fight announcements, bet confirmations, outcomes
- `ProcessTalkScreen` — arena NPC bet placement dialogue
- `[Status]` chat — "You used N councils" (bet) / "You received N Councils" (payout) — already parsed as `CouncilsChanged`
- Area detection — `current_area == "Casino"` provides context guard

## State Machine Design

Follows [survey aggregator](../../src-tauri/src/survey/aggregator.rs) pattern:

```text
Idle → FightAnnounced → BetPlaced → FightInProgress → FightResolved → PayoutSettled
```

Cross-source correlation via timestamp proximity (Player.log events + chat CouncilsChanged). Area guard limits processing to Casino zone. Pending state in-memory with timeouts.

## Data Model

Shipped as `arena_matches` (migration v64) and `arena_bets` (migration v65, dedup via `idx_arena_bets_dedup`); there are no `casino_fights`/`casino_bets`/`casino_sessions` tables. `arena_bets` stores the wager, pick, opponent, odds/payout fields, outcome, and net profit, aggregated into `ArenaStats.betting`.

## UI

Shipped as the **Arena** dashboard widget (`ArenaWidget.vue`, id `arena`), not an Economics Casino tab. It shows rankings, H2H matrix, matchup predictor, and personal betting rate/P&L; no separate Live/History/Analytics tab pages were built.

## Phases

> The phases below are the original design sketch; the shipped implementation is summarized under Status above.

### Phase 0: Log Sample Collection (PREREQUISITE)

- Capture full betting cycle via debug capture in-game
- Document ProcessScreenText, ProcessTalkScreen, and chat messages
- Store in `docs/samples/player-log-samples/casino-arena/`
- **This gates everything else**

### Phase 1: Parser

- `src-tauri/src/arena_parser.rs` — parse arena-specific events (shipped)
- Extend ChatStatusEvent if needed

### Phase 2: Aggregator

- `ArenaTracker` / `ArenaBetTracker` state machines in `arena_parser.rs` (shipped)
- Wire into coordinator

### Phase 3: Persistence

- DB migrations v64 (`arena_matches`) / v65 (`arena_bets`), read/write functions, Tauri commands (shipped)

### Phase 4: Frontend — basic UI

- Shipped as the Arena dashboard widget (`ArenaWidget.vue`), not an Economics Casino view

### Phase 5: Analytics + Polish

- Arena widget ships rankings, H2H matrix, predictor, and betting P&L; no separate P&L chart/history tab pages

## Key Files

- [arena_parser.rs](../../src-tauri/src/arena_parser.rs) — arena match and bet parsing
- [arena_commands.rs](../../src-tauri/src/db/arena_commands.rs) — persistence and stats aggregation
- [ArenaWidget.vue](../../src/components/Dashboard/widgets/ArenaWidget.vue) — dashboard UI
