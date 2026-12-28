# Quest Tracking

Track active quests, completions, and repeatable quest cooldowns across characters.

## Live Sources

- **Quest accepts (Chat JSON):** `StartQuest` is parsed from Chat.log and recorded in `quest_accepts` (v104, migration + `chat_status_dispatch.rs`). It is the live accept signal; the Player.log quest stream is dead.
- **Quest completions (Chat JSON):** `CompleteQuest` is parsed from Chat.log and recorded in `quest_completions` (v113, migration + `chat_status_dispatch.rs`). Each row stores `character_name`, `server_name`, `completed_at` (naive UTC), `quest_id`, `quest_name`, and `source_line_id`.
- **Active / completed / work-order state (Character export):** `character_snapshots.raw_json` carries `ActiveWorkOrders` / `CompletedWorkOrders` and active/completed quest keys. The Quests screen and Work Orders screen read these snapshot rows.
- **Quest definitions (CDN):** `quests.json` provides names, requirements, rewards, and repeat cadence (`ReuseTime_Days` / `ReuseTime_Hours` / `ReuseTime_Minutes`). The app resolves quest ids through `quest_<id>` keys (`quest_names.rs`).

## What Exists

- Quest accept ledger: `quest_accepts` (v104) with replay-guard dedupe.
- Quest completion ledger: `quest_completions` (v113) with replay-guard dedupe.
- Quest read path: `get_quest_last_completions(character_name, server_name)` returns the latest completion per quest id, with CDN `internal_name` resolved for UI joins.
- Quests screen: active/completed/uncompleted/work-order views from character-export state; repeatables tab shows CDN reuse time plus last completion timestamp and cooldown status (ready / on cooldown / no recorded completion) from `quest_completions`.
- Quest detail panel: shows reuse time, last completed timestamp, and cooldown status for repeatable quests.
- Work orders: tracked from character export (`WorkOrdersPanel`, `WorkOrdersTodoPanel`); no separate work-order completion ledger.

## Remaining Gaps

- **Cooldown accuracy depends on observed completions.** Gaps from before glogger recorded a completion have no timestamp, so cooldown state is unknown until the next observed completion.
- **Statehelm quest tracking / turn-in planner.** `StatehelmView.vue` has no quest API; Statehelm turn-in planning remains open (`TODO.md`).
- **No backfill.** Pre-existing completions/accepts are unrecoverable line identities (same accepted limit as the other chat ledgers).

## Technical Notes

- Repeatable cooldown = CDN reuse duration (`ReuseTime_Days` / `ReuseTime_Hours` / `ReuseTime_Minutes`) added to the latest `quest_completions.completed_at` for the character/server.
- Quest ids in Chat JSON are numeric; CDN quest keys are `quest_<id>` and UI identity is `InternalName`.
- `QuestInline` / quest browser / quest source lookups already exist for CDN quest display and navigation.
