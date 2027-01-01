# Live Event Streams

This document describes how live game data flows from log files through parsers to features. It is the single reference for any feature that consumes real-time game events — whether from Player.log, Chat.log, or both.

## Overview

The game produces two log files with complementary data about the same player actions:

| Log File | Format | Timezone | What it contains |
|---|---|---|---|
| **Player.log** | `[HH:MM:SS] LocalPlayer: ...` | Local time, no date | Retired feed — only `CharacterLogin` / `ChatLogPath` / `AreaTransition` still parse (identity + area); item/skill/NPC/vendor/storage/combat/UI arms are gone, gains come from Chat Status rows and structure from report snapshots |
| **Chat.log** | `YY-MM-DD HH:MM:SS\t[Channel] Sender: Message` | UTC | Chat messages across channels — including `[Status]` which carries item quantities, XP deltas, economy events, and more |

Each log has its own watcher and parser. The **DataIngestCoordinator** polls both, routes events through their respective parsers, and emits structured events to the frontend. Features subscribe to whichever events they need.

## Data Flow

```text
Player.log                                  Chat.log (Chat-YY-MM-DD.log)
    |                                            |
    v                                            v
PlayerLogWatcher::poll()                    ChatLogWatcher::poll()
    |                                            |
    +-- process_player_events()                  +-- parse_chat_lines()
    |   (CharacterLogin/ChatLogPath/             |       |
    |    AreaTransition only)                    |       v
    |                                            |   Vec<LogEvent::ChatMessage>
    v                                            v
DataIngestCoordinator                       DataIngestCoordinator
  ::process_player_events()                   ::process_chat_events()
    |                                            |
    +-- area-transition emit                     +-- parse_status_message()
    +-- game-state-updated (area)                |       |
                                                |       v
                                                |   Option<ChatStatusEvent>
                                                |       |
                                                +-- emit "chat-status-event"
                                                +-- insert_chat_messages()
                                                +-- evaluate_rules()
                                                +-- emit "watch-rule-triggered"
                                                +-- emit "chat-messages-inserted" (count + inserted-row metadata)
                                                +-- item_transactions ledger
                                                      (records chat-sourced gains)
```

### Poll cycle ordering

Both watchers are polled on the same coordinator tick (every 500ms — `spawn_polling_thread(coordinator, Duration::from_millis(500))`, `lib.rs`). Within a single tick:

1. **Player events processed first** — `process_player_events()`
2. **Chat events processed second** — `process_chat_events()`
3. **Game state switches to live mode** after the first poll (catch-up replay complete) — i.e. after both drains: the chat login marker's `set_active_character` clears only log-era inventory rows when live (the `source = 'log'` predicate, `game_state.rs:151` — equipment/combat/mount untouched, snapshot rows preserved), and that must not land on rows the replay just built
4. **Watcher positions saved** to database

This ordering describes the drain sequence within one poll tick, not a delivery guarantee: the two files can become readable on different ticks, and during catch-up a later area transition can process before an earlier chat message. Features must not use poll order to infer which area or session produced a chat event.

## Event Streams Reference

### Stream: `"chat-status-event"`

**Source:** Chat.log `[Status]` channel via [`ChatStatusParser`](../../src-tauri/src/chat_status_parser.rs)

Structured events parsed from `[Status]` channel messages. The parser is **stateless** — each message maps to 0 or 1 events. Accumulation and correlation are left to subscribing features.

| Event | Status Message Pattern | Key Fields |
|---|---|---|
| `ItemGained` | `X added to inventory.` / `X xN added to inventory.` | `item_name`, `quantity` |
| `XpGained` | `You earned N XP in Skill.` | `skill`, `amount` |
| `ProdigyXpGained` | `You earned N Prodigy XP in Skill.` | `skill`, `amount` |
| `CombatWisdomEarned` | `You earned N Combat Wisdom: <reason>` | `amount`, `source_name`, `verb`, `zone` |
| `LevelUp` | `You earned N XP and reached level L in Skill!` | `skill`, `level`, `xp` |
| `CoinsLooted` | `You searched the corpse and found N coins.` | `amount` |
| `CouncilsChanged` | `You received N Councils.` / `You used N councils.` / `You receive N coins.` / `You recovered N Councils stolen by <mob>.` / `You retrieve N stolen coins.` / `You were given N coins by <player>!` / `<mob> stole N Councils!` / `Sent N coins to <player>` | `amount` (signed; negative for spending, theft, and sent gifts) |
| `TreasureDistance` | `The treasure is N meters from here.` / `<subject> is <dx>m <east\|west> and <dy>m <north\|south>.` | `meters` |
| `AnatomyResult` | `You bury the corpse.` / `You botch the autopsy!` | `success` (bool) |
| `Summoned` | `Summoned X xN` | `item_name`, `quantity` |
| `ItemStudied` | `X carefully studied!` | `item_name` |
| `ReportSaved` | `Saved report to <path>` | `file_path` |
| `RouletteResult` | `Roulette ball ended on N!` | `number` |
| `WordOfPowerUsed` | `You use the word of power WORD!` | `word` |
| `MilkedBy` | `X has milked you.` | `milker` |

### Stream: `"damage-on-player"` (live-only; never replayed)

**Source:** Chat.log `[Combat]` non-fatal damage-on-player lines via [`chat_combat_parser.rs`](../../src-tauri/src/chat_combat_parser.rs) (`ChatCombatEvent::DamageOnPlayer`).

The live coordinator drain emits this only when the dispatch context is live (`is_live: true`). Startup catch-up and `run_scan_dispatch` never populate or emit it, so there is no backfill, no persisted history, and nothing survives a restart. Because catch-up never emits this stream, the `startupStore` listener forwards immediately without the `startupComplete` replay guard (the sibling replay-capable listeners keep that guard). The payload is the serialized `ChatCombatEvent::DamageOnPlayer` (`kind: "DamageOnPlayer"`, `timestamp`, `attacker_name`, `attacker_entity_id`, `ability_name`, `health_damage`, `armor_damage`, `is_crit`); the frontend `DamageOnPlayerPayload` derives from the specta-generated `ChatCombatEvent` so the discriminator stays in sync. Consumer: the `startupStore` listener forwards to `combatStore.handleDamageOnPlayer`, which keeps a newest-first ring buffer capped at `MAX_LIVE_DAMAGE_ENTRIES` (200) plus session totals; Reset session (`reset()`), character/server switch (`resetForCharacter()`), and app restart clear it. Scope is incoming **non-fatal** damage on the active player only: fatal `(FATALITY!)` killing blows parse as `PlayerDeath` (death rows + `character-death`), not `DamageOnPlayer`, so they never enter this panel. Per-attacker damage dealt to monsters was dropped with the log and must not be claimed, and self-ability lines (`Poop`/`Collect Milk`) are not damage events. The panel's window is since chat tailing started or Reset session, not "since app start": enabling chat tailing mid-session with no saved position reads the existing file from byte 0 as live and can include earlier lines from today's log.

### Stream: `"report-saved"` (never emitted — do not `listen` for it)

**Source:** Chat Status channel via `chat_status_parser.rs` — collected, not emitted.

`ReportSaved` chat lines (`Saved report to <path>`) land in `DispatchOutcome.report_saved_paths`. The coordinator's live drain auto-imports them (`import_report_saved`); scan/replay paths skip them by design. No Tauri `"report-saved"` event is emitted (backend-wide grep: zero emitters), so new reports surface through the `reportWatchInterval` poll in `characterStore` (`pollForNewReports`) — which only runs when `autoWatchReports` is enabled and no-ops without an active character. The poll imports via `import_latest_report_for_character` / `import_latest_inventory_for_character` and refreshes store state directly; `game-state-updated` domain notifications are the separate live path (the coordinator's auto-import emits them), not what drives the poll. The inventory latest-import poll also emits `game-state-updated ["item_quantity_history"]` only when it actually wrote item history (fresh import or duplicate history repair); complete duplicate polls emit nothing.

### Stream: `"game-state-updated"`

**Source:** chat dispatch + `GameStateManager` (active character/session) — see [`game-state.md`](game-state.md)

Not a raw event stream — this is a **domain notification**. When chat dispatch persists changes to the database, it accumulates which domains were updated and emits them as a single array (e.g., `["skills", "inventory"]`). Frontend stores use this to know when to refresh their data from the DB.

Full details: [`game-state.md`](game-state.md)

### Stream: `"survey-tracker-*"` (retired — never emitted)

**Source:** [`SurveySessionAggregator`](../../src-tauri/src/survey/aggregator.rs) driven by chat loot gains (`attribute_chat_gain`) and manual sessions.

Downstream consumer of chat loot gains. The aggregator is **stateful** — it tracks survey sessions and stitches survey attribution (persisted to DB). It emits **no Tauri events**: a backend-wide grep for `survey-tracker-*` finds zero emitters, so the former `session-started/ended` and `use-recorded/completed` listeners were removed. The frontend reads survey state through Tauri commands (`survey_tracker_status` and friends).

Full details: [`economics-surveying.md`](../features/screens/economics/economics-surveying.md)

### Other signals

| Event | Source | Purpose |
|---|---|---|
| `"character-login"` | Both logs | Character name detected |
| `"server-detected"` | Chat.log login line | Server name + timezone offset |
| `"area-transition"` | Player.log `LOADING LEVEL` | Area change |
| `"damage-on-player"` | Chat.log `[Combat]` (live drain only) | Incoming non-fatal damage on the active player (transient Combat view only) |
| `"chat-messages-inserted"` | Chat.log | New messages persisted to DB (payload carries per-row filter metadata) |
| `"watch-rule-triggered"` | Chat.log | User-defined watch rule matched |
| `"loot-receipt-updated"` | Chat.log JSON `AddItem` receipt | JSON receipt inserted a ledger row or stamped its English twin (unit payload); summary panel reloads |
| `"coordinator-status"` | Coordinator | Watcher started/stopped |

`"loot-receipt-updated"` is a unit (`()`) event emitted only when a JSON `AddItem` receipt changed the ledger: it inserted a new JSON row (`JsonReceiptWrite::Inserted`) or stamped/enriched an existing English twin in place (`Stamped`), including a sourced English-first twin second. Both producers gate the emit on `DispatchOutcome.loot_receipt_updated` — the live drain ([`coordinator.rs`](../../src-tauri/src/coordinator.rs)) and scan dispatch ([`chat_commands.rs`](../../src-tauri/src/chat_commands.rs)). Replays, legacy unsourced collisions, retention skips, and write failures return `Unchanged` and emit nothing (no-op suppression, so listeners need no replay-envelope filter). The consumer is [`CombatSessionSummaryPanel.vue`](../../src/components/Combat/CombatSessionSummaryPanel.vue), whose listener calls `requestReload()`.

`"chat-messages-inserted"` carries `ChatMessagesInsertedPayload` (`{ count, messages }`, mirrored in `src/types/chatEvents.ts`): `count` is the number of rows actually inserted, and `messages` holds one `{ channel, sender, timestamp, message, itemNames }` entry per inserted row. Chat views match that metadata against their visible query/day/rule before bumping insert epochs, arming pending gates or adding pending-pill counts; `coordinatorStore` adds `count` to its unread badge. Consumers keep an eager retrying subscription (capped exponential backoff) so a transient `listen()` registration failure never leaves a view deaf for the session.

## Subscribing to Events (Frontend)

All events use Tauri's event system. `ChatStatusEvent` uses `#[serde(tag = "kind")]`, so its payload includes a `kind` field for discriminating variants; `game-state-updated` carries a plain string array of changed domain names.
+
`"chat-status-event"` also carries replay-preview payloads: `replay_chat_log` re-emits parsed status events on the live channel wrapped as `ReplayChatStatusEnvelope` (`{ is_replay: true, event }`, `src-tauri/src/replay.rs`). The envelope has no top-level `kind`, so always narrow the union and return early on `is_replay` before touching live state — `gameStateStore.handleChatStatusEvent` (`src/stores/gameStateStore.ts`) does exactly this via `isReplayChatStatusEvent`. Kind-switching consumers without the explicit guard stay safe by shape: the `startupStore` XP forwarder (`src/stores/startupStore.ts`) and the `HoplologyWidget` `ItemStudied` refresh (`src/components/Dashboard/widgets/HoplologyWidget.vue`) match on `payload.kind`, which is absent on the envelope, so replay payloads fall through.

```typescript
import { listen } from '@tauri-apps/api/event'
import type { UnlistenFn } from '@tauri-apps/api/event'
import type { ChatStatusEvent, ReplayChatStatusEnvelope } from '@/stores/gameStateStore'

// Listen to chat status events (live gains + replay-preview envelopes)
const unlistenStatus: UnlistenFn = await listen<ChatStatusEvent | ReplayChatStatusEnvelope>(
  'chat-status-event',
  (event) => {
    const p = event.payload
    if ('is_replay' in p && p.is_replay === true) return // replay preview, not live
    const e: ChatStatusEvent = p
    switch (e.kind) {
      case 'ItemGained':
        console.log(`Got ${e.quantity}x ${e.item_name}`)
        break
      case 'XpGained':
        console.log(`+${e.amount} XP in ${e.skill}`)
        break
    }
  },
)

// Listen to domain refresh notifications
const unlistenState: UnlistenFn = await listen<string[]>('game-state-updated', (event) => {
  const domains = event.payload
  if (domains.includes('inventory')) {
    // Reload inventory from DB
    await refreshInventory()
  }
})
```

### Choosing which stream to use

| You need... | Subscribe to... | Why |
|---|---|---|
| Item quantities for new stacks | `"chat-status-event"` (`ItemGained`) | Chat Status has the actual stack size |
| Per-action XP deltas | `"chat-status-event"` (`XpGained`) | Only available in Status channel |
| Coin/council economy | `"chat-status-event"` (`CoinsLooted`, `CouncilsChanged`) | Only in Status channel |
| Survey triangulation | `"chat-status-event"` (`TreasureDistance`) | Only in Status channel |
| Level-up notifications | `"chat-status-event"` (`LevelUp`) | Only in Status channel |
| Non-fatal incoming damage taken by the player | `"damage-on-player"` | Live-only Combat stream; no DB history (fatal killing blows are `PlayerDeath`) |
| Refreshing a view after DB changes | `"game-state-updated"` | Signals which domains changed |

### Combining streams

Some data appears in both streams with different levels of detail. The pattern is: **Player.log is residual** (identity + area only — `CharacterLogin` / `ChatLogPath` / `AreaTransition`), **Chat Status carries the gains** (quantities, deltas, human-readable names), and **report snapshots carry the structure** (authoritative quantities per slice). Features don't deduplicate — they use different fields from each.

#### Backend cross-stream correlation

Report imports (`Reports/*_items_*.json` via `import_inventory_report`) replace the whole inventory slice for the character/server (`DELETE … WHERE source IN ('snapshot','log')` + re-insert with `source = 'snapshot'`); those quantities are authoritative, and legacy Player.log-era placeholder rows do not survive an import. Chat.log `[Status] Item x5 added to inventory.` gains write to the `item_transactions` ledger only — there is no inventory stack-correction path (the former placeholder-patching was removed with its writer).

Chat gains also write to the `item_transactions` ledger table with `source = 'chat_status'`. When the coordinator attributes a gain to a survey use it stamps `source_kind = 'survey_chat'` plus `survey_use_id` in `source_details` — the `source` stays `'chat_status'`, so a query filtering `source = 'player_log'` misses these rows. The survey tracker does not write its own `source = 'player_log'` rows: the manual path inserts session/use rows and tags `chat_status` rows, so no `player_log`-sourced row producer exists on that path.

#### Frontend cross-stream example

```typescript
// Example: track items with correct quantities
listen<string[]>('game-state-updated', async (event) => {
  if (event.payload.includes('inventory')) {
    // Reload item rows from the DB — quantities already corrected
    await refreshInventory()
  }
})

listen<ChatStatusEvent | ReplayChatStatusEnvelope>('chat-status-event', (event) => {
  const p = event.payload
  if ('is_replay' in p && p.is_replay === true) return // replay preview, not live
  if (p.kind === 'ItemGained' && p.quantity > 1) {
    // Correct the quantity using the name-matched item
    updateItemQuantity(p.item_name, p.quantity)
  }
})
```

## Adding Persistence (Rust-side)

When a feature needs to persist events to the database, add a handler in the coordinator. Follow the existing patterns:

### For LogEvent persistence

`process_player_events` handles session signals only (`CharacterLogin`,
`ChatLogPath`, `AreaTransition` in `coordinator.rs`); `LogEvent` carries no
generic item/XP arm. Player.log is not a persistence surface for new
features — add chat-status or report-based persistence instead.

### For ChatStatusEvent persistence

Same pattern, in the chat side:

```rust
// In coordinator.rs, inside the ChatMessage match arm:
LogEvent::ChatMessage(msg) => {
    if let Some(status_event) = parse_status_message(&msg) {
        self.economy_tracker.process_event(&status_event, &self.db_pool);
        self.app_handle.emit("chat-status-event", &status_event).ok();
    }
    messages.push(msg);
}
```

## Timestamps

All timestamps are **UTC internally**. The frontend converts to local time for display.

| Source | Raw Format | How it becomes UTC |
|---|---|---|
| Player.log | `[HH:MM:SS]` (already UTC, no date) | Dated by [`to_utc_datetime_with_base`](../../src-tauri/src/parsers.rs) in [`parsers.rs`](../../src-tauri/src/parsers.rs) — an explicit base date for replay / solo reparse, else the session date from the log's own login line ([`parse_player_log_login_line`](../../src-tauri/src/parsers.rs)), else the clock with a one-day rollback when the line's time of day is ahead of it |
| Chat.log | `YY-MM-DD HH:MM:SS` (player's local time) | Converted to UTC via `chat_local_to_utc()` in [`parsers.rs`](../../src-tauri/src/parsers.rs) using the detected timezone offset |
| Timezone offset | `Timezone Offset -07:00:00` in chat login line | Parsed by `parse_timezone_offset()` in [`chat_parser.rs`](../../src-tauri/src/chat_parser.rs), stored in settings, used for Chat.log timestamp conversion |

### Frontend display

Use the shared [`useTimestamp.ts`](../../src/composables/useTimestamp.ts) composable to convert UTC timestamps to local time:

```typescript
import { formatTimeShort, formatDateTimeShort } from '@/composables/useTimestamp'

// "3:12 PM"
formatTimeShort('2026-03-27 22:12:48')

// "Mar 27, 3:12 PM"
formatDateTimeShort('2026-03-27 22:12:48')
```

## Extending the Parsers

### Adding a new ChatStatusEvent variant

1. Add a variant to `ChatStatusEvent` in [`chat_status_parser.rs`](../../src-tauri/src/chat_status_parser.rs)
2. Add a `try_xxx` function with string matching logic
3. Chain it into `parse_status_message()` via `.or_else()`
4. Add tests using the `status_msg()` helper
5. Update this doc's event table

Both parsers use manual string operations (`starts_with`, `ends_with`, `find`, `parse`) — no regex. Follow existing parse functions as templates.

### Known Status patterns not yet parsed

Add these as features need them:

| Pattern | Proposed Variant |
|---|---|
| `X was distilled into Y xN` | `Distilled` |
| `X was decomposed into Y xN and Z xN` | `Decomposed` |
| `Your friend X is now online/offline` | `FriendPresence` |
| `X joined/left the hunting party` | `PartyChange` |
| `Your actions have caused you to gain Favor with NPC!` | `FavorGained` |
| `You lost N.N favor with NPC` | `FavorLost` |
| `Stowed N items across N storages` | `BulkStowed` |

### Future: `[Combat]` channel parser

The `[Combat]` channel contains damage, healing, and kill events. A future `CombatParser` would follow the same pattern as `ChatStatusParser` — a new module that receives `ChatMessage`s where `channel == "Combat"`, parses them into `CombatEvent` variants, and emits them via the coordinator. The `excluded_channels` setting would not gate this parsing, same as with Status.

## Channel Exclusion

The `excluded_channels` setting in `AppSettings` controls what the **chat log feature** persists to the `chat_messages` database table. It does **not** affect parsing or event routing.

```text
Chat.log line arrives
    |
    v
ChatLogWatcher parses ALL channels (no exclusions)
    |
    v
Coordinator receives LogEvent::ChatMessage
    |
    +-- ChatStatusParser sees it (if Status channel)     <-- always runs
    +-- Watch rules evaluate it                          <-- always runs
    +-- insert_chat_messages() filters by excluded_channels  <-- only place exclusions apply
```

This means features like the ChatStatusParser and future CombatParser always receive their data, even if the user has excluded those channels from their chat log display.

## Testing

```bash
cd src-tauri

# All tests
cargo test

# Chat status parser tests
cargo test chat_status_parser

# Survey tracker tests (aggregator, persistence, commands)
cargo test --lib survey::

# Chat parser tests (line parsing, login detection)
cargo test chat_parser

# Log watcher tests (watcher integration)
cargo test log_watchers
```
