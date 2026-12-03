# TODO

Small tasks and notes that don't belong in a dedicated plan. Open backlog only — not a merge log: shipped items close as `[x] FIXED + PR ref` on their own entry (original text preserved), then age out — closed entries are pruned in a later pass and not kept forever (git history is the permanent record). Do not add completed-slices narration lines (pre-2026-11-23 headers removed with this rule; git history holds the record). TODO.md is the official backlog tracker: all AI work follow-ups go here, not as GitHub issues (issues are for user and non-contributor reports).

> **Signal contract (2026-11-03):** the 10/21 client removed verbose `LocalPlayer:` events from Player.log — that stream is dark and not coming back. Replacements for the dark stream arrive via richer character-report exports (Chat.log and game-written `Books/` files, e.g. `Books/PlayerShopLog_*.txt`, remain supported sources — the `hired` action below arrives that way). Entries below say *report-only* where they wait on a new report field, and *dropped* where the only source was the log. The 10/21-10/28 triage history (`Player.log game-event outage triage`, per-tracker casualty verdicts) is in git history, not repeated here.

## CodeRabbit C-round backlog (branch `feature/vip-json-logging`, 2026-11-17 — refuted as fix-now with evidence, or accepted hardening; no review round needed)

- [ ] Survey-map craft exclusion gated on VIP survey logs (P2, D-round PR #202, DORMANT — revisit when VIP survey logs land): `attribute_chat_gain` excludes a gain on CDN map identity OR (empty catalog AND "survey" display signal). With a populated catalog and an unresolvable internal name, a crafted-map gain ("Serbule Blue Mineral Survey") falls through to Basic-window attribution and counts the craft as loot. Proposed: trust the display signal unconditionally (no genuine loot item carries "survey" in its game-given name). Deferred: the triggering emission is unobserved in the current game — fixing an unexercisable path risks regressions for zero confirmable benefit. Revisit with a live crafted-map arrival once VIP survey logs exist.
  - **Suspects:** `src-tauri/src/survey/aggregator.rs` (`attribute_chat_gain` map-exclusion gate).
- [ ] Summon JSON-twin double-count (P2, CONDITIONAL — no observed trigger): if the game ever emits a `[JSON:AddItem]` twin for a summon, the JSON guard hardcodes `context = 'loot'` while the English row is `context = 'summoned'` → two rows, two staged gains, and the coordinator treats the JSON twin as survey-eligible loot. No fixture shows such a twin (twin table: AddItem↔ItemGained only) and the JSON protocol carries no summon marker, so no code fix is possible until observed. If observed: carry a summon marker or match the English `summoned` row.
  - **Suspects:** `src-tauri/src/chat_status_dispatch.rs` (`insert_json_receipt_guarded` guard + INSERT), `src-tauri/src/coordinator.rs` (`is_loot` check).

---

## Product decisions (decided 2026-11-03 — in git history, pruned 2026-11-08)

Rename-orphan move, stall-hired surfacing, No-Resell drop, angling drop: all decided + built in history. Live caveat: rename leaves game-written `Reports/Character_<Old>_*.json` files in place; re-export or remove old files after renaming (surfaced in the rename success copy).

## Character-scoped work (report-backed — landed, pruned 2026-11-08)

WO-completion tooltips + dropped-field persistence (v74/v81) shipped in history. Live caveats: `IngredientItemTypeIds` stays unpersisted (deliberate — brewing scans `raw_json`); "Hide unlearned abilities" (`AbilityPickerDialog.vue:52`) is a `level <= skill level` proxy; "My abilities" (`ModBrowser.vue:16`) is scoped to assigned bars.

## Blocked on VIP export fields (game writes the export, we import it)

- [ ] Current gear display — **report-gated, not log-gated.** The `ProcessUpdateItemCode` appearance-key path is dead, but the replacement is an export field, not a parser: per-slot equipped item identity in the Character export. Report already carries full inventory; only worn-vs-carried is missing. Appearance-only view built and reverted.
  - **Unblocks when:** a per-slot equipped-item field lands in the Character export. **Effort: unknown (game-side) + Small (import + view) | Impact: Medium**
  - **Status 2026-11-28 (todo-prune-4 re-validation):** still gated — but a worn-heuristic precedent now exists in-tree (`get_equipped_gear_candidates`, `build_planner_commands.rs:612-736`, `is_worn` from `durability.is_some()`; the storage report itself carries no equipped flag). The appearance/gear view still waits on the export field; entry stays open.
- [ ] Gardening helper Phase 1 (plot tracker) — see `docs/plans/gardening-helper.md:52-56`. `EntityDescriptionUpdated` log path is dead, but the feature is plot *state*, which an export field can carry. Plan written, garden almanac (Phase 0) complete. Missing: a `garden_plots` source, `get_garden_plots` command, widget tab.
  - **Unblocks when:** the Character export (or another report) gains garden-plot state (area, crop, growth stage per plot). Phase 0 almanac stays. **Effort: Medium | Impact: High**
  - **Status 2026-11-26 (#394):** garden ALMANAC WIDGET registered on dashboard (`garden-almanac` / "Gardening Almanac", after `harvest-almanac`; renders live per Closeout) — Phase 1 (`garden_plots` source, `get_garden_plots` command, widget tab) still open; entry stays open.
  - **Status 2026-11-27 (#402):** `garden_almanac_history` dropped (v102, dead surface, Closeout clean) + expire-at-read shipped for both widgets (stale-current demotion + honest empty states, live-smoke verified) — Phase 1 (`garden_plots` source, `get_garden_plots` command, widget tab) still open; entry stays open.
  - **Status 2026-11-27 (#407):** single book-stale banner + per-row overdue notes shipped for both almanac widgets (B SHIP, zero findings) — Phase 1 (`garden_plots` source, `get_garden_plots` command, widget tab) still open; entry stays open.
- [ ] Nightmare cave challenge door tracker — **report-gated.** The `ProcessAddEffects`/`ProcessRemoveEffects`/`ProcessUpdateEffectName` log path is dead, but the replacement is a static identifier, not a stream: a challenge-door ID in fixtures, CDN, or a report. Effect/CDN fixture research stays actionable (`effect_12602-12608` Spawn-Premonition family, `effects.json`); Letters of Authority via inventory reports.
  - **Unblocks when:** a challenge-door identifier appears in fixtures, CDN, or a report. **Effort: Large (research + implementation) | Impact: Medium (niche but useful)**

## Dropped with the log (no report path — dead unless the game re-emits)

- Per-attacker damage on a specific monster (other players' outgoing attacks were never logged: 215 own / 1 pet / 0 other). Reverted build is the template if a source ever appears.
- Angling Perfect Catches (decided above — no signal ever captured).
- Log-based quest parsing, log-based completion signals, live door-identifier capture (folded into the report-only entries above).
- Session mining-yield stats (needs `ProcessStartInteraction` + `ProcessDoDelayLoop` mining labels + `ProcessAddItem`, all `LocalPlayer:`; node identity is positional, no export field could carry it). Session survey yield survives via chat-backed attribution (`survey_chat` rows from Status `ItemGained` lines).
- Kill-loot denominators for new kills: corpse-search rows are dead. FATALITY→`enemy_kills` recorder shipped (`record_enemy_kill`, rescan-safe) + receipt→kill link (`insert_json_receipt_guarded` + `link_kill_loot`, covered by `json_receipt_links_loot_to_kill`); group kills emit no FATALITY for us, player-death veto available (`character_deaths` live). Existing rows stand.
- Inventory miscount causes (1)–(3) (chat-correlation ±2s window, `pending_deletes` reorder, catch-up stack-correction ordering) and gamestate login-batch residual (inventory dump flag): fixture-replay-only value, no live effect. Cause (4) already fixed (live tailing clears the inventory family on login, `game_state.rs:176-201`). Keep the Critical Resources warning text as-is.
- Collection routes (farming/gathering routing on the `LocalPlayer:` stream): scoped 2026-11-09, rejected as a slice — 4000+ dead production lines + 4000+ test lines across parser/enum/game_state/coordinator/watcher/replay/frontend, against a stream the game no longer emits. Revives only on a live-log census or a position-carrying export field; the report-backed routing work (WO stops, quest turn-in) is the live path, not this one (WO-stop half shipped #391; quest-turn-in correlation still missing).

## Cross-cutting

- [ ] Ingestion architecture: no shared schema contract for Tauri event payloads (no specta/ts-rs/typeshare). Coordinator is a manual dispatch hub; history tables exist per-domain except `game_state_*`. Future re-source designs belong here.
  - **Effort: Medium | Impact: Medium (reliability)**
  - **Suspects:** `src-tauri/src/coordinator.rs` (dispatch hub), `src/types/` (hand-mirrored payloads), `src/stores/gameStateStore.ts` (`game-state-updated` handler).
  - **Status 2026-11-26:** pilot landed #380 (specta derives on words_of_power payloads + checked-in wordsOfPower.specta.ts + freshness pin); full-domain rollout landed #384 + importer swap landed #390 (both B/Red-team/Closeout clean, importer backlog DONE and entry closed) — entry stays open ONLY for the game_state_* history-table gap.
  - **Status 2026-11-27 (#410):** plan landed (`docs/plans/timeseries-history-plan.md`, B clean) — all 8 domains dispositioned point-in-time, councils ledger designed with the wealth view as trigger; entry stays open ONLY for future breakout.

- [ ] UI/UX standardization: Table sweep done — **42 instances across 33 files** (`ux-standards.md` checklist owns it; was 36 — kill-only ledger removed the Farming Sources report. Batch-1 removed the MarketView stall-observations table and the orphan LiveInventoryTab table; stall inventory rework removed the Recently Sold Out table; +3 Combat view tables; +3 Arena widget record/tips tables; +1 StatehelmView gift-planner table; +3 TimeboxedPanel window tables). Remaining: heading-class standardization (`typography-audit.md`); color Tier 3 leftovers DONE 2026-11-09 except the `text-[10px]` scale decision — chart tooltip chrome reads theme tokens at runtime now (phase 1), so this is static-audit residue on inline color styles.
  - **Effort: Medium (iterative) | Impact: Medium**
  - **Suspects:** `docs/architecture/ux-standards.md` (checklist), `src/composables/useChartTheme.ts`, `scripts/check-grid-standards.py`.
  - **Status 2026-11-26:** 1 migration landed #379 (5d060a91); heading-class sweep landed #385 per user picks (A→section-heading, B→panel-label, C→new dialog-title identical, D→screen-title, E→new display-title identical, F→panel-label, G→h1-brand ×3 with StartupSplash text-3xl + PoemsView h1s + dev-panel h1 deliberately left) — entry stays open, residue tracked below; #389 folded HelpOverlay gold h2 to display-title (zero visual change).
  - **Status 2026-11-27 (#415):** residue folds shipped per user picks (sm→dialog-title, xs→section-heading, gold→display-title, spans + Experimental warning, DevPanel h1; verified MERGED) — entry stays open for the residue remainder below + the `text-[10px]` scale decision.
  - **Status 2026-11-27 (#418):** remainder folds shipped per user picks (AggregateView h2→display-title resolves the open pick); text-[10px] near-misses deliberately left (tokens mismatched, no valid fold — micro-label only on token match); entry stays open for whatever standardization remainder the user scopes next.

---

## Analytical features (report/chat-backed)

- [ ] Vendor purchase receipts — **report-gated.** The `source_kind='vendor_browsing'` ledger path is dead with the log (stamp needs `ProcessVendorScreen` + `ProcessAddItem`, both `LocalPlayer:`). Revives if the Character export gains a purchase log (item, qty, price, timestamp per buy). Until then the surviving signal is the per-NPC `councils_spent_at_vendor` snapshot anchor (`character_npc_favor`, `character_commands.rs:331`) — a point-in-time balance, already shipped.
  - **Effort: Medium | Impact: Medium**
- **Suspects:** `src-tauri/src/db/character_commands.rs:331` (`councils_spent_at_vendor`), `player_event_parser.rs` (deleted with the Player.log pipeline — `ProcessVendorScreen` zero hits in Rust code; docs retain only historical references).

- [ ] Gorgonzola community API pulls (gorgonzola-monitor audit 2026-11-27 — read-only GETs, never post; separate integration decision, not log parsing): things no log can ever carry. (a) `/api/bets` fighter win/loss records → arena predictor fuel (local-only stats stay thin); (b) community drop tables (their mob-drop reports paused until new lines seen — revisit when resumed) → the only path to real denominators now our corpse path is dead; (c) cross-zone weather/garden/blood/warden per-server endpoints → travelers get nothing today (we only see the player's zone); (d) community barter layer (player-reported exchanges beyond CDN); (e) Qatik/moon computed locally instead (no API needed — Eastern-math precedent exists). Scope when scheduled: pull client + merge rules (community never overrides curated/local observed) + per-feature consumers; town-crier discipline (public world knowledge only, same as the monitor's model).
  - **Effort: Medium (client + per-feature wiring) | Impact: Medium-High (replaces the lost corpse path; enriches predictor)**
  - **Suspects:** new pull module (no precedent — zero hits for spellboundtavern/gorgonzola in tree), `arena_commands.rs` (predictor), `DatabaseTab.vue` (drop denominators), `docs/plans/` (new plan when scheduled)
  - **Before implementing:** get explicit permission from the Gorgonzola maintainer (Spellbound Tavern) — their API is a community resource, not a public utility; confirm acceptable use/rate before writing the pull client.
  - **Status 2026-11-27 (todo-prune-3 re-validation):** "zero hits" premise narrowed — 5 comment-only hits now (`arena_commands.rs:110,292,311,408` doc comments referencing the gorgonzola monitor's parse patterns, mirrored once in generated `arena.specta.ts:84`; carried by #421) — still no pull client or network precedent; entry stays open.
  - **Status 2026-11-28 (todo-prune-4 re-validation):** hit count grew — `arena_commands.rs` doc comments now reference the monitor's parse patterns in several places (`_FIGHTERS` alias map, hot-tip key, `BLOOD_SEASON_RE`, warden-alert parsing; mirrored in generated `arena.specta.ts`; carried by #421) — still comment-only, no pull client or network precedent; entry stays open.

---

## Larger Efforts / Research Needed

- [ ] Quest tracking system (work orders, repeatables, Statehelm, active quests)
  - **See `docs/plans/quest-tracking.md`** — consolidated plan covering quest event parsing, repeatable cooldown tracking, work order cooldowns, Statehelm quest tracking, and active quest browsing. Prerequisite (report-era): Character-export quest-completion records — the plan's log-parsing steps (§1/§3) are dead.
  - **Audit: re-scoped — four features across three states, two already shipped (pins refreshed 2026-11-24).** (a) **Work orders — shipped**, but from character export, not the log (`get_work_orders_from_snapshot`, `crafting_commands.rs:852`; `QuestsScreen.vue:183-213`). (b) **Active quests — shipped**, also from export (`character_active_quests`, `migrations.rs:3752`; `QuestsScreen.vue:256`). (c) **Repeatables — partial**: a `isRepeatable()` flag from `ReuseTime_Minutes/_Days` (`QuestsScreen.vue:158`), no completion timestamps, so no cooldown state. (d) **Statehelm quests + report-based parsing — not started**: plan §1/§3 log-parsing steps dead; rewrite against the report when completion records land. Screen doc refreshed to the 6-tab snapshot model 2026-11-08 (PR #153; Repeatables tab added #388).
  - **Effort: Large | Impact: High**
  - **Report-gated remainder:** (c) repeatable completion timestamps + (d) Statehelm quests wait on Character-export completion records (see "Blocked on VIP export fields"). Work orders + active quests shipped from exports. Plan §1/§3 log-parsing steps are dead — rewrite against the report when fields land.
  - **Suspects:** `src-tauri/src/db/crafting_commands.rs:852` (`get_work_orders_from_snapshot`), `src/components/Character/QuestsScreen.vue`, `docs/plans/quest-tracking.md`.
  - **Status 2026-11-26 (#388):** repeatables-cooldown foundation shipped (Repeatables tab lists non-work-order CDN quests carrying a reuse timer with static CDN durations + honest gated-state banner; Done badges reflect export `completed` records only; no new commands) — entry stays open: (c) repeatable completion timestamps + (d) Statehelm still gated on Character-export completion records.
  - **Status 2026-11-27 (#420):** quest accepts ship live (`quest_accepts` v104 ledger + CDN/fallback name resolution + `quests` domain; verified MERGED) — entry stays open: completions still report-gated; repeatable completion timestamps + Statehelm still gated.
  - **Status 2026-11-27 (todo-prune-3 re-validation):** "log-parsing steps are dead" premise narrowed — §1 accepts now parse live from chat JSON (`[JSON:StartQuest]` → `quest_accepts`, #420 MERGED, writer `chat_status_dispatch.rs:1646`) — the dead half is completions/progress (§3 + report-gated remainder above); entry stays open for completions, repeatable timestamps, Statehelm.

- [ ] Interactive zone maps — see `docs/plans/interactive-maps.md`
  - No code exists yet (no map dependency, component, or assets); the plan is an unstarted spec. Point at an external branch/PR if one exists.
  - **Suspects:** `docs/plans/interactive-maps.md` (spec; no code exists yet).
  - **Effort: Large (mostly frontend) | Impact: High**

> See "UI backlog": Gift-planner quality floor entry — FIXED #454 (re-scoped 2026-12-02; six-tier floor live); re-validated 2026-11-24 as a wiring task (vault rows seeded from exports; planner consumed nothing then), no longer report-gated.

- [ ] Trip zone-graph edge coverage vs live game data (slice handoff 2026-11-26, #391): zone adjacency edges spot-checked vs CDN samples with pins, but full edge coverage still needs live game verification.
  - **Effort: Small | Impact: Low-Medium (routing correctness)**
  - **Suspects:** `src-tauri/src/zone_graph.rs` (`OVERWORLD_EDGES`), `docs/features/trip-routing.md`.

- [ ] Quest turn-in helper
  - Looks at storage/inventory and active quests to find completable quests. Suggests pickup and turn-in routes using route planner. Depends on quest tracking system.
  - **Audit: verified open (pins refreshed 2026-11-24).** Nothing correlates quest objectives against storage/inventory; TurnIn has its first caller (`plan_work_order_trip` builds TurnIn stops for work orders, #391 — `trip_router.rs:719`) but the quest-correlation half (objectives vs storage/inventory) is still missing. Only the Active/Uncompleted lists (`QuestsScreen.vue:256,263-275`) are in place.
  - **Effort: Large | Impact: High (cross-system planning)**
  - **Suspects:** `src/components/Character/QuestsScreen.vue` (`Active`/`Uncompleted` lists), `src-tauri/src/trip_router.rs` (`StopPurpose::TurnIn`; `plan_work_order_trip` TurnIn stops at `:719`), `src/stores/gameStateStore.ts` (storage/inventory readers).

- [ ] Track total owned quantity changes over time
  - Start with currencies, expand to other items. Currencies may be in character JSON, inventory JSON, or both. PG doesn't overwrite inventory reports in the reports folder — could backfill historical data from old reports. Character JSONs are overwritten on export though. **Infrastructure gap:** database supports point-in-time reports only (`character_item_snapshots`). `sales_history` tracks vendor transactions but no time-series quantity tracking exists. Needs: new tables for quantity history, periodic delta recording (event-driven or report-based), UI for time-range queries and charts.
  - **Audit: re-scoped — prose corrected.** The gap is real (0 hits for `quantity_history`), but "point-in-time reports only" is wrong: the ledger/series family already exists — `item_transactions`, `sales_history`, per-import `character_currencies` (`migrations.rs:3740-3748`), `character_item_snapshots`+`character_snapshot_items` (`import_date` indexed), plus the per-domain history tables. Also wrong: currencies are **character-export-only** (no inventory path) — the plan's own "Currency Data (Resolved)" section says so. `currency_estimate` (v56) is an anchor+delta estimate, not a history series. Both plan docs (`owned-quantity-tracking.md`, `quantity-tracking-over-time.md`) have no corresponding code.
  - **Effort: Large (new infrastructure) | Impact: High (trend data is very valuable)**
  - **Suspects:** `src-tauri/src/db/migrations.rs` (`character_item_snapshots`, `item_transactions`, `sales_history`, `character_currencies`), `docs/plans/owned-quantity-tracking.md`.
  - **Data collections 2026-11-09 (user-confirmed):** (1) all frequent GOLD chat shapes parse (`try_councils_misc` + `try_councils_changed` + `try_coins_looted`; only Live Event Credits unparsed — non-GOLD, no feature needs it); (2) auto-export ON (character-only, fires on zone change + logout) + 1–2 manual exports/session (both files) — currency anchors dense, chat accrual only bridges minutes-to-hours; (3) Reports holds 7 `*_items_*.json` (Nov 4→today, append-only — item backfill viable) + 2 overwritten `Character_*.json`; note `Character__Dreva.json` (empty character name, 2026-11-09) — possible unnamed-anchor edge if a gap ever appears.
  - **Status 2026-11-28 (todo-prune-4 re-validation):** currency-event half narrowed — v103 `council_events` ledger (per-event timestamped deltas, `migrations.rs:2083-2115`) now answers "councils in window W"; remainder is item-quantity history + trend UI (both plan docs still codeless). Entry stays open for that remainder.

- [ ] Write 'how to use' docs for each screen
  - Even brief docs for each screen would help users understand features. Could be in-app help or docs folder.
  - Need to have some standard place in the panel layout for a button or something, perhaps, that explains how to use it. maybe top right of the panel view? we will need a way to turn it off/on (not all panel layout consumers will want it) and then how to define what it contains.
  - **Audit: re-scoped into two halves (pins refreshed 2026-11-24).** (a) *Docs folder*: **70** markdown files exist under `docs/features/screens/`, but they are developer/architecture references (0 hits for a usage/how-to heading), so the end-user half is untouched — decide whether that counts. (b) *In-app affordance*: specified in `docs/plans/in-app-help.md` (PaneLayout `helpKey` prop + `src/components/Shared/ScreenHelpPanel.vue` + `useScreenHelp.ts` + a `src/help/` registry) and **does not exist** (0 hits for `helpKey`/`ScreenHelp`; `PaneLayout.vue:49` takes only `screenKey`). App-level help does exist (`components/Help/*`, `?` button at `MenuBar.vue:83-84`).
  - **Effort: Large (breadth) | Impact: Medium (onboarding/discoverability)**
  - **Suspects:** `docs/features/screens/` (70 dev-reference files), `src/components/Shared/PaneLayout.vue`, `src/components/Help/`, `docs/plans/in-app-help.md`.

- [ ] Reevaluate test suite
  - Think about what tests make sense, what isn't giving value, and how to harden against future failures.
  - need to figure out if we can build some sample data or something that makes sense for tests.
  - **Audit: re-scoped — the sample-data ask is done; only hardening remains (census refreshed 2026-11-27).** The `surveyLogs/` replay datasets were retired with the Player.log pipeline (PR #202): `survey/replay_tests.rs` deleted (dual-pipeline interleave un-portable; chat-only harness dropped — the map-use signal lived in Player.log, so rebuilding it would be synthesis, not replay), `test_data/surveyLogs/` removed, `survey-test` script removed. Census (fresh on `main` @ `3b2b3195`): **963 `#[test]` across 79 files, 3 `#[ignore]`** (chat-log backfill, character-report import, read-time-join live-smoke); no integration dir, no JS tests.
  - **Effort: Large | Impact: Medium (reliability/confidence)**
  - **Suspects:** `src-tauri/src/db/migrations.rs` (v74/v81 test patterns).

- [ ] Analyze what should move from frontend to Rust
  - Some frontend logic may be better served on the Rust backend. Needs analysis to identify candidates.
  - **Audit: verified open — but the candidate list is now identifiable (counts refreshed 2026-11-27).** Largest TS logic: `craftingStore.ts` (1758 lines — recursive ingredient tree + material aggregation with per-node IPC and hand-rolled caches), `gameStateStore.ts` (1616), `buildPlannerStore.ts` (951), `useStorageConsolidation.ts` (944 — cross-alt vault math), `useRecipeCost.ts` (268 — per-ingredient recursion + IPC). The target pattern already exists in-tree: `aggregateStore.ts` (thin IPC shim) and `useAbilityBuildStats.ts` ("the math lives in the Rust `compute_ability_build_stats` command").
  - **Effort: Large (research) | Impact: Medium (performance/architecture)**
  - **Suspects:** `src/stores/craftingStore.ts`, `src/stores/gameStateStore.ts`, `src/stores/buildPlannerStore.ts`, `src/composables/useStorageConsolidation.ts`, `src-tauri/src/cdn_commands.rs` (`compute_ability_build_stats` pattern).

## UI backlog

- [x] FIXED #454 — Gift planner gear-quality floor is live: six tiers (default Epic), rarity carried through v105 storage + backfill and both import writers, matcher filters/splits mixed-rarity stacks.
  - **Original text (2026-12-02 re-scope):** - [ ] Gift-planner quality floor — **re-scoped 2026-12-02: in-repo projection gap, not blocked.** Rarity arrives in the Character export and is persisted at `character_snapshot_items.rarity` (`src-tauri/src/db/migrations.rs:3781`, `src-tauri/src/db/inventory_commands.rs:341,369`), but is dropped when rows are seeded into `game_state_storage` (`src-tauri/src/db/migrations.rs:4116-4129`; writers `src-tauri/src/db/inventory_commands.rs:407-429`, `src-tauri/src/db/character_commands.rs:1053-1085`) — the only table the matcher reads. Work: carry rarity through the storage column and both writers, into `StorageRow`/`StatehelmGiftMatch` and the matcher `GROUP BY` (`src-tauri/src/cdn_commands.rs:6505-6512,6492-6503,6663-6678`), regenerate specta bindings, then restore the floor select (`src/components/Character/StatehelmView.vue:193-199`). CDN item records carry no rarity (`src-tauri/src/game_data/items.rs:44-68`); the DB export data is the source, never client-side invention.
    - **Original text (2026-11-17):** - [ ] Gift-planner quality floor needs per-item rarity in matcher output (gift-rank handoff #403 — BLOCKED on backend shape, no trigger): the Planner tab carries a disabled gear-quality select (Epic default) that cannot filter because `StatehelmGiftMatch` rows carry no rarity — rarity exists only as a per-inventory-instance field (`inventory.specta.ts`), and the matcher works off vault rows. Wiring it needs a backend change (carry rarity through match output or join at render). Do NOT invent rarity client-side. Revisit when the matcher can provide it.
      - **Effort: Small-Medium | Impact: Medium (weekly gift value — avoids wasting the 5 slots on low-value turn-ins)**
      - **Suspects:** `src-tauri/src/cdn_commands.rs` (`match_storage_gifts`, `StatehelmGiftMatch`), `src/components/Character/StatehelmView.vue` (disabled floor select)
    - **Effort: Medium | Impact: Medium (weekly gift value — avoids wasting the 5 slots on low-value turn-ins)**
    - **Suspects:** `src-tauri/src/db/migrations.rs:3781,4116`, `src-tauri/src/db/inventory_commands.rs:341,369,407-429`, `src-tauri/src/db/character_commands.rs:1053-1085`, `src-tauri/src/cdn_commands.rs:6505-6512,6663-6678`, `src/components/Character/StatehelmView.vue:193-199`, `src/composables/useStatehelmPlanner.ts:9-19`, `src/types/cdn.specta.ts`
- [ ] Windows-GNU test binaries still unmanifested (no in-tree trigger — residual from #298): the committed embed is MSVC-gated (`/MANIFESTINPUT` is link.exe syntax), so GNU test binaries keep the old v5-fallback shape. Unchanged behavior (already unmanifested pre-fix); needs a GNU trigger (a GNU test run hitting comctl) before touching.
  - **Suspects:** `src-tauri/build.rs` (`is_windows_msvc` gate).

- [x] FIXED #451, #452 — ItemCostCalculator now reloads when the analytics cache is replaced and on manual Refresh's swallowed-IPC failure path.
  - **Original text:** - [ ] ItemCostCalculator auto-refresh on data change (Closeout observation #435 P2, deferred — manual recovery via AnalyticsTab refresh exists): `ItemCostCalculator.vue:232` loads once on mount (`loadData`) with `expose reload`, and the parent only calls it on manual refresh — under Economics keep-alive the calculator goes stale while sibling analytics auto-updates on record/use/delete. Fix: auto-refresh on the same store signals (or wire parent to call reload on those paths); verify the manual-refresh path keeps working.
    - **Effort: Small | Impact: Low-Medium (stale calculator until manual refresh)**
    - **Suspects:** `src/components/Surveying/ItemCostCalculator.vue:232`, `src/components/Surveying/AnalyticsTab.vue:145-149` (manual calcRef.reload path)
- [ ] CharacterView build-planner tab needs visited+v-show keep-alive — watcher half shipped in #457 (multi-source identity watcher, clear/reload on mount and watch, generation guards); remaining: convert the inner v-if/v-else-if chain in CharacterView.vue to independent v-if="visited.has('id')" v-show="activeTab === 'id'" lines with a reactive visited set, per the CraftingView.vue/EconomicsView.vue precedent, then live tab-switch smoke.
  - **Original text (2026-12-03, pre-#457):** - [ ] CharacterView build-planner presets need watcher-first keep-alive (B audit #438, reported-not-fixed): `BuildPlannerScreen.vue:71-78` mount-loads per-character presets via `store.loadPresets` (settings-derived `characterId`; derivation lives in the store); no watcher in the view, the store, or the switch paths (`CharacterPicker.switchTo`, `character-login` handler never touch the planner store). Converting CharacterView inner tabs to visited+v-show today would freeze presets stale — build the identity watcher + clear-then-reload first (same HistoryTab #425 pattern), then keep alive in a follow-up.
    - **Effort: Small-Medium (watcher + keep-alive) | Impact: Low-Medium (stale presets + tab-switch flash on the planner view)**
    - **Suspects:** `src/components/Character/BuildPlanner/BuildPlannerScreen.vue:71-78`, `src/stores/buildPlannerStore.ts:57-60,227-229`
  - **Effort: Small (shell conversion + live tab-switch smoke) | Impact: Low-Medium (tab-switch flash on the planner view)**
  - **Suspects:** `src/components/Character/CharacterView.vue:5-141` (v-if chain), `src/components/Crafting/CraftingView.vue:12-20` (precedent), `src/components/Character/BuildPlanner/BuildPlannerScreen.vue:73-92` (watcher), `src/stores/buildPlannerStore.ts:55-61,230-246` (identity guards)

- [x] FIXED in tree (verified 2026-12-01) — auto badge now uses backend `auto_generated` provenance instead of the rule-name prefix.
  - **Original text:** - [ ] Watch alert `auto` badge should come from rule provenance (Closeout P3, cosmetic — no wrong alert identity): the recent-alerts list infers the badge from `ruleName.startsWith('Skillbook: ')`, so a manual rule manually named `Skillbook: …` is mislabeled as auto. Proper fix carries provenance on `WatchRuleTriggered` (backend knows `source: auto_skillbook`) and uses it in `WatchAlert`; requires chat specta regeneration and the list consumer. Deferred: badge-only, no routing/notification impact.
  - **Suspects:** `src-tauri/src/watch_rules.rs` (`WatchRuleTriggered`), `src/stores/watchwordAlertStore.ts` (`WatchAlert`), `src/components/Chat/WatchwordsView.vue` (badge).
