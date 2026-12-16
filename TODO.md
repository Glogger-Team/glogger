# TODO

Small tasks and notes that don't belong in a dedicated plan. Open backlog only — not a merge log: shipped items close as `[x] FIXED + PR ref` on their own entry (original text preserved), then age out — closed entries are pruned in a later pass and not kept forever (git history is the permanent record). Do not add completed-slices narration lines (pre-2026-11-23 headers removed with this rule; git history holds the record). TODO.md is the official backlog tracker: all AI work follow-ups go here, not as GitHub issues (issues are for user and non-contributor reports).

> **Signal contract (2026-11-03):** the 10/21 client removed verbose `LocalPlayer:` events from Player.log — that stream is dark and not coming back. Replacements for the dark stream arrive via richer character-report exports (Chat.log and game-written `Books/` files, e.g. `Books/PlayerShopLog_*.txt`, remain supported sources — the `hired` action below arrives that way). Entries below say *report-only* where they wait on a new report field, and *dropped* where the only source was the log. The 10/21-10/28 triage history (`Player.log game-event outage triage`, per-tracker casualty verdicts) is in git history, not repeated here.
> **Table census (drift pin for `scripts/check-grid-standards.py`):** Table sweep done — **42 instances across 33 files** (raw `<table>` 14 in 9 files, 9 documented exemptions). This is a measured census, not an open task; the heading/color sweep is finished.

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
  - **Worn-heuristic precedent (verified 2026-12-08):** `get_equipped_gear_candidates` in
    `src-tauri/src/db/build_planner_commands.rs` infers worn from `durability.is_some()`; the storage
    report carries no equipped flag. The view still waits on an export field.
  - **Mitigation shipped:** the picker remembers the user's confirmed slot→item choices per character
    and applies them automatically only to newly created presets; cleared/edited presets are never
    restored automatically. Worn identity itself still waits on an export field.
- [ ] Build planner: import currently set skills from skill bars / sidebar — **report-gated.** The
  Character export carries skill levels and known abilities, but no active-skill pair and no bar or
  sidebar slot assignments. The old `ProcessSetActiveSkills` / `ProcessLoadAbilities` `LocalPlayer:`
  lines are dark since the 10/21 client, and `AbilityBarContents[]` was opaque even when live. Do not
  fabricate bars from known abilities or `CurrentStats.BOOST_SKILL_*`.
  - **Unblocks when:** the Character export carries active-skill IDs and bar/sidebar slot assignments.
    **Effort: unknown (game-side) + Medium | Impact: Medium**
  - **Verified 2026-12-09:** live `Player.log` (37k lines) and `Player-prev.log` (515k lines) have zero
    `ProcessSetEquippedItems` / `ProcessSetActiveSkills` / `ProcessLoadAbilities` lines; current reports
    have no equip, active-skill, or bar fields.
- [ ] Gardening helper Phase 1 (plot tracker) — see `docs/plans/gardening-helper.md:55-60`. `EntityDescriptionUpdated` log path is dead, but the feature is plot *state*, which an export field can carry. Plan written, garden almanac (Phase 0) complete. Missing: a `garden_plots` source, `get_garden_plots` command, widget tab.
  - **Unblocks when:** the Character export (or another report) gains garden-plot state (area, crop, growth stage per plot). Phase 0 almanac stays. **Effort: Medium | Impact: High**
  - **Phase 0 shipped (#394, #402, #407):** garden almanac registered on dashboard (`garden-almanac` after `harvest-almanac`); `garden_almanac_history` dropped (v102), expire-at-read + single book-stale banner/per-row overdue notes live. Phase 1 still open.
- [ ] Nightmare cave challenge door tracker — **report-gated.** The `ProcessAddEffects`/`ProcessRemoveEffects`/`ProcessUpdateEffectName` log path is dead, but the replacement is a static identifier, not a stream: a challenge-door ID in fixtures, CDN, or a report. Effect/CDN fixture research stays actionable (`effect_12602/12603/12605/12606/12607/12608/12609`, `SpawnPremonition`-keyworded, in `docs/CDN-full-examples/effects.json`); Letters of Authority via inventory reports.
  - **Unblocks when:** a challenge-door identifier appears in fixtures, CDN, or a report. **Effort: Large (research + implementation) | Impact: Medium (niche but useful)**

- [ ] Gift planner: exclude items marked as part of an in-game loadout — **report-gated.** The game marks gear belonging to a loadout, but no export carries that membership: all 30 Character/inventory report JSONs checked 2026-12-03 have 0 `loadout`/`outfit` markers; CDN `items.json` has no loadout or named-set id (8 prose `outfit` hits only). The current matcher filters by rarity floor and matches item name/keywords (`cdn_commands.rs:6541-6665`); armor material keywords (`ClothArmor`/`LeatherArmor`/`MetalArmor`/`OrganicArmor`, `src/types/buildPlanner.ts:346-354`) are a different concept and must NOT be used as a proxy.
  - **Unblocks when:** a loadout-membership field appears in the Character/inventory export (or CDN item data). Desired shape: a gift-planner toggle that excludes items marked as loadout gear.
  - **Effort: Small-Medium (toggle + matcher filter) + unknown (game-side) | Impact: Medium (avoids gifting gear the player wants to keep)**
  - **Suspects:** `src-tauri/src/cdn_commands.rs` (`match_storage_gifts`, `plan_statehelm_gifts`), `src/composables/useStatehelmPlanner.ts`, `src/components/Character/StatehelmView.vue`, `src/types/cdn.specta.ts` (`ItemInfo`, `StatehelmGiftMatch`).
  - **Decision (2026-12-03, still current):** WAIT over approximations (global armor-material skip or `build_preset_slot_items` exclusion) until the export carries a loadout marker.

## Dropped with the log (no report path — dead unless the game re-emits)

- Per-attacker damage on a specific monster (other players' outgoing attacks were never logged: 215 own / 1 pet / 0 other). Reverted build is the template if a source ever appears.
- Angling Perfect Catches (decided above — no signal ever captured).
- Log-based quest parsing, log-based completion signals, live door-identifier capture (folded into the report-only entries above).
- Session mining-yield stats (needs `ProcessStartInteraction` + `ProcessDoDelayLoop` mining labels + `ProcessAddItem`, all `LocalPlayer:`; node identity is positional, no export field could carry it). Session survey yield survives via chat-backed attribution (`survey_chat` rows from Status `ItemGained` lines).
- Kill-loot denominators for new kills: corpse-search rows are dead. FATALITY→`enemy_kills` recorder shipped (`record_enemy_kill`, rescan-safe) + receipt→kill link (`insert_json_receipt_guarded` + `link_kill_loot`, covered by `json_receipt_links_loot_to_kill`); group kills emit no FATALITY for us, player-death veto available (`character_deaths` live). Existing rows stand.
- Inventory miscount causes (1)–(3) (chat-correlation ±2s window, `pending_deletes` reorder, catch-up stack-correction ordering) and gamestate login-batch residual (inventory dump flag): fixture-replay-only value, no live effect. Cause (4) already fixed (live tailing clears the inventory family on login, `game_state.rs:176-201`). Keep the Critical Resources warning text as-is.
- Collection routes (farming/gathering routing on the `LocalPlayer:` stream): scoped 2026-11-09, rejected as a slice — 4000+ dead production lines + 4000+ test lines across parser/enum/game_state/coordinator/watcher/replay/frontend, against a stream the game no longer emits. Revives only on a live-log census or a position-carrying export field; the report-backed routing work (WO stops, quest turn-in) is the live path, not this one (WO-stop half shipped #391; quest-turn-in correlation still missing).

---

## Analytical features (report/chat-backed)

- [ ] Vendor purchase receipts — **report-gated.** The `source_kind='vendor_browsing'` ledger path is dead with the log (stamp needs `ProcessVendorScreen` + `ProcessAddItem`, both `LocalPlayer:`). Revives if the Character export gains a purchase log (item, qty, price, timestamp per buy). Until then the surviving signal is the per-NPC `councils_spent_at_vendor` snapshot anchor (`src-tauri/src/db/character_commands.rs:331`) — a point-in-time balance, already shipped.
  - **Effort: Medium | Impact: Medium**
  - **Suspects:** `src-tauri/src/db/character_commands.rs:331` (`councils_spent_at_vendor`), `player_event_parser.rs` (deleted with the Player.log pipeline — `ProcessVendorScreen` zero hits in Rust code; docs retain only historical references).

- [ ] Gorgonzola community API pulls (gorgonzola-monitor audit 2026-11-27 — read-only GETs, never post; separate integration decision, not log parsing): things no log can ever carry. (a) `/api/bets` fighter win/loss records → arena predictor fuel (local-only stats stay thin); (b) community drop tables (their mob-drop reports paused until new lines seen — revisit when resumed) → the only path to real denominators now our corpse path is dead; (c) cross-zone weather/garden/blood/warden per-server endpoints → travelers get nothing today (we only see the player's zone); (d) community barter layer (player-reported exchanges beyond CDN). Scope when scheduled: pull client + merge rules (community never overrides curated/local observed) + per-feature consumers; town-crier discipline (public world knowledge only, same as the monitor's model).
  - **Effort: Medium (client + per-feature wiring) | Impact: Medium-High (replaces the lost corpse path; enriches predictor)**
  - **Suspects:** new pull module (no precedent — 4 comment-only hits in `src-tauri/src/db/arena_commands.rs:110,292,311,408`, mirrored in `src/types/arena.specta.ts:84`), `arena_commands.rs` (predictor), `DatabaseTab.vue` (drop denominators), `docs/plans/` (new plan when scheduled)
  - **Before implementing:** get explicit permission from the Gorgonzola maintainer (Spellbound Tavern) — their API is a community resource, not a public utility; confirm acceptable use/rate before writing the pull client.
  - **Verified 2026-12-08:** those 4 comment-only hits are still the whole footprint; no pull client, network precedent, or permission from the maintainer. Entry stays open.

---

## Larger Efforts / Research Needed

- [ ] Quest tracking system (work orders, repeatables, Statehelm, active quests)
  - **See `docs/plans/quest-tracking.md`** — consolidated plan; §1 accepts are live from chat JSON, §3 completions still wait on Character-export completion records. The plan itself still names dead Player.log events and should be rewritten when scheduled.
  - **Audit (verified 2026-12-08):** (a) **Work orders — shipped** from character export (`get_work_orders_from_snapshot`, `src-tauri/src/db/crafting_commands.rs:852`; `QuestsScreen.vue:183-213`). (b) **Active quests — shipped** from export (`character_active_quests`, `src-tauri/src/db/migrations.rs:4099`; `QuestsScreen.vue:243-258`). (c) **Repeatables — partial**: `isRepeatable()` flag from `ReuseTime_Minutes/_Days` (`QuestsScreen.vue:161`), no completion timestamps, so no cooldown state. (d) **Statehelm quests — not started**: no quest API in `StatehelmView.vue`. Export now carries `completed_quests` keys but no timestamps.
  - **Effort: Large | Impact: High**
  - **Open remainder:** (c) repeatable completion timestamps, completion views, and (d) Statehelm quests. Work orders, active quests and chat accepts (`quest_accepts`, `src-tauri/src/chat_status_dispatch.rs:1646`) are shipped.
  - **Suspects:** `src-tauri/src/db/crafting_commands.rs:852` (`get_work_orders_from_snapshot`), `src/components/Character/QuestsScreen.vue`, `docs/plans/quest-tracking.md`.
  - **Verified 2026-12-08:** Repeatables tab, `quest_accepts` ledger and `completed_quests` keys are live; no completion timestamps are exposed, so the remainder above stands.

- [ ] Interactive zone maps — see `docs/plans/interactive-maps.md`
  - No code exists yet (no map dependency, component, or assets); the plan is an unstarted spec. Point at an external branch/PR if one exists.
  - **Suspects:** `docs/plans/interactive-maps.md` (spec; no code exists yet).
  - **Effort: Large (mostly frontend) | Impact: High**

- [ ] Trip zone-graph edge coverage vs live game data (slice handoff 2026-11-26, #391): zone adjacency edges spot-checked vs CDN samples with pins, but full edge coverage still needs live game verification.
  - **Effort: Small | Impact: Low-Medium (routing correctness)**
  - **Suspects:** `src-tauri/src/zone_graph.rs` (`OVERWORLD_EDGES`), `docs/features/trip-routing.md`.

- [x] FIXED + PR #492 — Work-order turn-in helper: whole-objective correlation and routes (ordinary quests were not covered by this slice). Original entry: "Quest turn-in helper — whole-objective correlation shipped; duplicate-vault/item readiness remains (branch `feature/quest-turnin-helper`, commits `5053f2bd`, `16598455`)".
  - **Shipped (verified 2026-12-08):** `completable_quest` (`src-tauri/src/trip_router.rs:737`) matches CDN Collect-objective internal names to game-state display names through the internal-name index and counts owned inventory + storage. `get_completable_quests` (`:825`) feeds the ready-to-turn-in banner in `src/components/Character/QuestsScreen.vue:54`/`:257`; `build_work_order_stops` (`:912`) emits Pickup (vault) + TurnIn for whole-objective-owned orders and keeps Craft/Gather otherwise; `plan_work_order_route` (`:452`) runs each order's pickups before its board, including crossed zones. `gameStateStore.ownedItemStock` (`src/stores/gameStateStore.ts:465`) produces the stock consumed by the QuestsScreen banner and Trip Planner widget. Wildcard-area vaults count as carried stock.
  - **Historical remainder (now tracked in the open entry below):** each work order was assessed independently, so an item spread across duplicate vaults/stacks could be ready for each order without one consolidated pickup plan; no export carries remaining counts, so partial progress stayed out of scope by design.
  - **Suspects:** `src-tauri/src/trip_router.rs` (`completable_quest`, `plan_work_order_route`), `src/stores/gameStateStore.ts` (`ownedItemStock`, `storageByVault`).

- [ ] Quest turn-in helper — ordinary quest turn-in readiness + routing and the shared primitive they depend on (branch `feature/quest-turn-in-helper`, B-frozen `e00478c4`)
  - **See `docs/plans/quest-turn-in-helper.md`** — seven-section spec; dependency-ordered local tickets in `.scratch/quest-turn-in-helper/issues/01..06`. Implemented and gated on this branch; feature docs describe branch behaviour. Final six-model adversarial rotation closed at `82c73516` with 0 fix-now; later commits `1dc019e02a`/`89c76d6bfa` were scoped backlog/copy fixes, gated locally. PR #497 is open; entry stays open until merge + docs closeout (ticket 06).
  - **Implemented:** backend status primitive covering every Collect objective with canonical item identity + case-insensitive raw fallback, unverified/no-quantity reporting, one consolidated stock ledger consumed in key order, and honest errors. Shared `RouteStepsPanel`, `useZoneKeys`, `useTravelConfig`, `useTurnInBatch`; ordinary active-quest turn-in NPC from Scripted Talk/Deliver; Ready/May-craft batch planning on the Quests tab and Turn-in Planner widget; work orders route through the same batch path with quantity overrides. May craft selects any routable candidate and only shows a one-recipe hint; backend adds Craft/Gather stops.
  - **Gates at B-frozen HEAD:** `vue-tsc` clean; frontend helpers 14 pass; `lint:markdown`/`lint:grids`/`lint:watchers` green; `cargo clippy --all-targets -- -D warnings` clean; `cargo test --lib trip_router` 63 pass; full `cargo test --lib` 1037 pass / 3 ignored. Earlier live CDP smoke verified widget/tab route parity, 0 console errors; no live smoke after the later TS-only copy/state fixes.
  - **Still out of scope by plan:** per-objective progress, cross-character readiness, vendor buys, craft stations, project pickup lists and interactive maps.
  - **Effort: Small (merge + docs closeout) | Impact: Medium**
  - **Suspects:** `src-tauri/src/trip_router.rs`, `src-tauri/src/lib.rs`, `src/composables/useTurnInBatch.ts`, `src/components/Character/QuestsScreen.vue`, `src/components/Character/QuestDetailPanel.vue`, `src/components/Dashboard/widgets/`, `docs/features/trip-routing.md`, `GLOSSARY.md`.

- [ ] Track total owned quantity changes over time
  - Start with currencies, expand to other items. Currencies come from the Character export; `*_items_*.json` reports are append-only (item backfill viable) while Character JSONs are overwritten. **Infrastructure gap:** no item-quantity history table; `sales_history` is vendor-only. Needs: new tables for quantity history, periodic delta recording (event-driven or report-based), UI for time-range queries and charts.
  - **Audit (verified 2026-12-08):** the gap is real (0 hits for `quantity_history` in `src-tauri/src`; the plan docs name proposed tables), but "point-in-time reports only" was wrong: the ledger/series family already exists — `item_transactions`, `sales_history`, per-snapshot `character_currencies` (`src-tauri/src/db/migrations.rs:4087-4095`), `character_item_snapshots`+`character_snapshot_items`, plus per-domain history tables. Currencies are Character-export-only (no inventory path); `currency_estimate` (v56) is an anchor+delta estimate, not a history series. Both plan docs still have no code.
  - **Effort: Large (new infrastructure) | Impact: High (trend data is very valuable)**
  - **Suspects:** `src-tauri/src/db/migrations.rs` (`character_item_snapshots`, `item_transactions`, `sales_history`, `character_currencies`), `docs/plans/owned-quantity-tracking.md`.
  - **Data collections 2026-11-09 (user-confirmed):** (1) all frequent GOLD chat shapes parse (`try_councils_misc` + `try_councils_changed` + `try_coins_looted`; only Live Event Credits unparsed — non-GOLD, no feature needs it); (2) auto-export ON (character-only, fires on zone change + logout) + 1–2 manual exports/session (both files) — currency anchors dense, chat accrual only bridges minutes-to-hours; (3) Reports holds 7 `*_items_*.json` (Nov 4→today, append-only — item backfill viable) + 2 overwritten `Character_*.json`; note `Character__Dreva.json` (empty character name, 2026-11-09) — possible unnamed-anchor edge if a gap ever appears.
  - **Verified 2026-12-08:** v103 `council_events` ledger (`src-tauri/src/db/migrations.rs:2129-2144`) answers "councils in window W"; the open remainder is item-quantity history + trend UI (both plan docs still codeless).

- [ ] Write 'how to use' docs for each screen
  - Even brief docs for each screen would help users understand features. Could be in-app help or docs folder.
  - Need to have some standard place in the panel layout for a button or something, perhaps, that explains how to use it. maybe top right of the panel view? we will need a way to turn it off/on (not all panel layout consumers will want it) and then how to define what it contains.
  - **Audit (verified 2026-12-08; updated for delivery):** (a) *Docs folder*: **69** markdown files under `docs/features/screens/`, all developer/architecture references (0 usage/how-to headings) — the end-user half is untouched. (b) *In-app affordance*: Phases 1-2 of `docs/plans/in-app-help.md` are delivered — PaneLayout `helpKey`, `ScreenHelpPanel.vue`, `useScreenHelp.ts`, `src/help/` registry, and Dashboard as the first wired screen (`src/components/Dashboard/DashboardView.vue:4`). The affordance remains absent from every other screen (plan Phases 3-5); app-level help is separate (`components/Help/*`, `?` button at `MenuBar.vue:82-83`).
  - **Effort: Large (breadth) | Impact: Medium (onboarding/discoverability)**
  - **Suspects:** `docs/features/screens/` (69 dev-reference files), `src/components/Shared/PaneLayout.vue`, `src/components/Help/`, `docs/plans/in-app-help.md`.

- [ ] Reevaluate test suite
  - Think about what tests make sense, what isn't giving value, and how to harden against future failures.
  - **Audit (verified 2026-12-08):** the sample-data ask is retired — `surveyLogs/`, `survey/replay_tests.rs` and the `survey-test` script were deleted with the Player.log pipeline (#202). Census: **80 files carry `#[test]`, 3 `#[ignore]`** (chat-log backfill, character-report import, read-time-join live-smoke); total test count not re-counted; one JS test file (`src/composables/statehelmPlannerLogic.test.ts`). Recent hardening: mutant-killing cursor tests (#487) and gate self-tests (#473); the broad "what tests make sense" review remains open.
  - **Effort: Large | Impact: Medium (reliability/confidence)**
  - **Suspects:** `src-tauri/src/db/migrations.rs` (v74/v81 test patterns).

- [ ] Analyze what should move from frontend to Rust
  - Some frontend logic may be better served on the Rust backend. Needs analysis to identify candidates.
  - **Audit (verified 2026-12-08):** largest TS logic — `craftingStore.ts` (1768 lines — recursive ingredient tree + material aggregation with per-node IPC and hand-rolled caches), `gameStateStore.ts` (1624), `buildPlannerStore.ts` (1016), `useStorageConsolidation.ts` (944 — cross-alt vault math), `useRecipeCost.ts` (268 — per-ingredient recursion + IPC). Target pattern exists in-tree: `aggregateStore.ts` (thin IPC shim) and `useAbilityBuildStats.ts` ("the math lives in the Rust `compute_ability_build_stats` command").
  - **Effort: Large (research) | Impact: Medium (performance/architecture)**
  - **Suspects:** `src/stores/craftingStore.ts`, `src/stores/gameStateStore.ts`, `src/stores/buildPlannerStore.ts`, `src/composables/useStorageConsolidation.ts`, `src-tauri/src/cdn_commands.rs` (`compute_ability_build_stats` pattern).

## UI backlog

- [x] FIXED #511 (4f968578) — Auto-watch skillbooks must not add rules for books the character cannot use yet (level gate, reported 2026-12-13): `SkillbookInfo` now carries `SkillbookRequirement` (`src-tauri/src/game_data/mod.rs:70`) from the item's `SkillReqs` value, and `suggest_inner` gates via `apply_level_gate` (`src-tauri/src/skillbook_watch.rs:218`, called at `:357` in the suggest path) against the character's current per-skill levels; explicit future picks still bypass the level comparison (documented choice, as this entry allowed). Closed by the 2026-12-15 backlog audit — #511's body left this entry parent-owned and it stayed open by oversight.
  - **Effort: Small | Impact: Medium (stops unusable-book alert noise)**
  - **Suspects:** `src-tauri/src/skillbook_watch.rs` (`apply_level_gate`, `suggest_inner`), `src-tauri/src/game_data/mod.rs` (`SkillbookRequirement`, `SkillbookInfo` index), `src/composables/useAutoSkillbookWatch.ts` (passes current levels).

- [ ] Windows-GNU test binaries still unmanifested (no in-tree trigger — residual from #298): the committed embed is MSVC-gated (`/MANIFESTINPUT` is link.exe syntax), so GNU test binaries keep the old v5-fallback shape. Unchanged behavior (already unmanifested pre-fix); needs a GNU trigger (a GNU test run hitting comctl) before touching.
  - **Suspects:** `src-tauri/build.rs` (`is_windows_msvc` gate).

## Tooling audit backlog (2026-12-05)

- [x] FIXED + verified locally (2026-12-05) — Flatpak `node22` → `node24//25.08` in `flatpak/io.github.cprivitere.glogger.yml` + `docs/flatpak-build.md`, matching `package.json` engines `>=24`. `flatpak/generated-node-sources.json` is CI-generated from `package-lock.json` (untracked), so no tracked source list needed a bump. Verified on the Linux box with CI's pinned builder container: offline sources generated, `flatpak-builder` built + installed, Xvfb launch reached the setup wizard and game-data-ready (v492). The release tag build remains the publishing-path check.
- [x] FIXED #473 — gate self-tests deepened: `setup-hooks.py --self-test` wired into `lint:authoring`; `release_notes.py --self-test` now uses synthetic commit records instead of `v1.11.0..HEAD`; `check-review-patterns.py` and `check-doc-orphans.py` gained red/green synthetic-tree probes for their main finding paths. All four exit 0 locally.
- [x] FIXED #473 — zizmor `artipacked` ignore moved from the line-anchored config entry to an inline `# zizmor: ignore[artipacked]` on `release.yml`'s checkout step; `zizmor -o --config .github/zizmor.yml --min-severity medium .github/workflows/` is clean, and `--no-ignores` still reports the finding.
- [x] FIXED #473 — `SECURITY.md:12` now links GitHub private vulnerability reporting; repo setting enabled and verified (`enabled:true`). Frozen review caught the dead-end contact and it was repaired before merge.

## Review backlog (A-D 2026-12-07)

- [x] FIXED #487 (commit `da333337`) — Harden cursor identity/rotation tests so they kill the mutants they name: use files larger than `LOOKBACK_BYTES + saved.position` with non-periodic first lines, and assert emitted bytes start with the replacement file's first line. The current 4-byte identity test and 10 KB periodic rotation test pass even when `identity_missing` / `rotated` are deleted.
  - **Suspects:** `src-tauri/src/db/backfill_cursors.rs` (`missing_identity_forces_full_rescan`, `cursor_skips_unchanged_restarts_on_shrink_and_rotation`, `read_window`).
- [x] FIXED #487 (commit `da333337`) — Add a lookback partial-line test: a long first line spanning `read_from` with `saved` mid-line, asserting the window starts at a complete line and excludes the boundary fragment. Current fixtures are line-aligned, so deleting `skip` would still pass.
  - **Suspects:** `src-tauri/src/db/backfill_cursors.rs` (`lookback_window_is_line_aligned_and_advances_only_the_new_bytes`, `read_window`).
- [x] FIXED (2026-12-15 batch): wizard Back buttons and inputs stay live while a save is in flight — Back during `SetupWatchersStep.next()` unmounts the step and the still-running `next()` then `goToPhase`s the user forward past where they navigated back to; edits during `SetupCharacterStep.finish()` are silently discarded (values snapshotted pre-await). Disable Back + inputs while busy (as `SetupPathStep` does) or token-guard post-await navigation.
  - **Suspects:** `src/components/Startup/SetupWatchersStep.vue`, `src/components/Startup/SetupCharacterStep.vue`.
- [x] FIXED (2026-12-15 batch): `CharacterPicker` delete settings-follow failure leaves the delete-confirm popup rendered for an already-deleted character (success path clears `deleteTarget`; the follow-failure catch does not), and re-clicking Delete re-invokes `delete_character` on a nonexistent identity. Clear `deleteTarget` and reload the list in the follow-failure branch.
  - **Suspects:** `src/components/CharacterPicker.vue` (`doDelete`, `handleFollowFailure`).
- [x] FIXED (2026-12-15 batch): `CharacterPicker.toggleDropdown` is the one picker path with no `prefsBusy` coverage — its `loadCharacters()` await leaves the trigger enabled, so a rapid second click is swallowed and an outside-click during the load is overridden when the call resumes and sets `open = true`. Hold `prefsBusy` around the load or check an open token before setting `open`.
  - **Suspects:** `src/components/CharacterPicker.vue` (`toggleDropdown`).
- [x] FIXED (2026-12-15 batch): Settings handlers with bare `await open()` / default-path invokes — `GeneralSettings.browseGameDataFolder`, `AdvancedSettings.pickChatLogForReplay`, and the `get_default_*_path_command` callers (`autoDetectGamePath`, `autoDetectPlayerLogPath`, `resetPaths`) catch nothing, so rejections are unhandled and `pathStatus` keeps stale text. Wrap like the `SetupPathStep` browse handler.
  - **Suspects:** `src/components/Settings/GeneralSettings.vue`, `src/components/Settings/AdvancedSettings.vue`.
- [x] FIXED (2026-12-15 batch): settings `saveError` clears are banner-string comparisons (`bannerAtStart` in `settingsStore` ×2, `useViewPrefs` ×1), so two writers failing with the identical message text can still erase each other's fresh banner (banner-only loss; callers still receive their failure). Needs a writer-token/sequence-stamped error ref if ever observed in practice.
  - **Suspects:** `src/stores/settingsStore.ts` (`updateViewPrefs`, `updateSettings`), `src/composables/useViewPrefs.ts` (`saveNow`).
- [x] FIXED (2026-12-15 batch): startup tail throws after `phase = "loading"` can dead-end invisibly on the wizard/select entries — `runStartupTasksBody` tail sites (`settingsStore.initialize(true)` forced re-read, `characterStore.startReportWatching()`, `useAutoSkillbookWatch().initAutoWatch()`) and the store-construction head segment sit outside any try, and the App.vue catch covers only the `initialize()` entry (1 of 3 `runStartupTasks` entries). No present-day thrower exists in the inspected callees (all catch internally or are sync-safe), so this is structural hardening: guard via the `runStartupTasks` wrapper catch into `startupStore.error` (banner via `errorMessage`; no per-task error marking).
  - **Suspects:** `src/stores/startupStore.ts` (runStartupTasksBody head/tail), `src/App.vue` (onMounted guard).
- [x] FIXED (2026-12-15 batch): `docs/architecture/settings-file.md` claims a corrupt `settings.json` "will fail to parse and fall back to defaults" / "the app will recreate it" — code propagates the parse error from `SettingsManager::new` and `lib.rs` `.expect(...)` panics at startup, so the app never starts (deleting the file remains the remedy). Same file's `:20-23` `com.glogger.dev` path identifier is likewise stale. Correct both claims.
  - **Suspects:** `docs/architecture/settings-file.md:226,237` (`:20-23` and `:232` paths), `src-tauri/src/settings.rs` (`SettingsManager::new` error propagation), `src-tauri/src/lib.rs` (settings init `.expect`).
- [ ] PR #509 backlog (HANDOFF accepted, 2026-12-15 audit): rename-follow retry affordance — after a `[settings-follow]` divergence the only recovery is re-running the backend op; the picker/startup warnings now say so, but there is no one-click retry of the original operation. Needs broader lifecycle work (deferred at `2013e4c7`, `723c9f54`).
  - **Suspects:** `src/components/CharacterPicker.vue` (`handleFollowFailure`, `retryRefresh`), `src/stores/startupStore.ts` (`setActiveCharacter` follow path), `src-tauri/src/setup_commands.rs` (`[settings-follow]` producers).
- [ ] PR #509 backlog (HANDOFF accepted, 2026-12-15 audit): cross-component save-error aggregation — one global `saveError` slot serves every writer; concurrent failures overwrite each other and success-clears are ownership-compared, but there is no per-component/per-key error surface. Needs broader lifecycle work (deferred at `6b58816e`, `8a1d9d6b`).
  - **Suspects:** `src/stores/settingsStore.ts` (`saveError`), `src/App.vue` (ready-phase banner), `src/composables/useViewPrefs.ts`.
- [ ] PR #509 backlog (HANDOFF accepted, 2026-12-15 audit): shared-prefs re-sync after initialize — `useViewPrefs` shared refs seeded before settings load re-seed once on `isLoaded`, but a second install (forced reload after catch-up) does not re-sync already-created shared instances. Needs broader lifecycle work (deferred at `2013e4c7`, `8a1d9d6b`, `723c9f54`).
  - **Suspects:** `src/composables/useViewPrefs.ts` (`_sharedRefs`, isLoaded re-seed watch), `src/stores/settingsStore.ts` (`initialize(force)`, `installIfNewer`).
- [x] FIXED (2026-12-15 batch): quit debounce window — view-prefs saves debounce 500ms; quitting inside the window loses the last change (pre-existing, deferred at `2013e4c7`).
  - **Suspects:** `src/composables/useViewPrefs.ts` (`update()` debounce timer; no flush-on-unmount/quit hook).
- [ ] PR #509 backlog (HANDOFF accepted, 2026-12-15 audit): per-identity cache growth — per-character/server caches are never evicted (HANDOFF-listed; audit needed to enumerate current holders at HEAD).
  - **Suspects:** per-identity caches in `src/stores/gameStateStore.ts` / coordinator-adjacent state, `src/stores/settingsStore.ts` (`viewPrefBaselines` per-key map).
- [ ] PR #509 backlog (HANDOFF accepted, 2026-12-15 audit): character-switch empty-state flash (+ focus polish, deferred at saga-era `b41b1a87`) — switching clears the widget/session synchronously and the reload lands debounced, flashing an empty state; focus handling around the flash is polish-level.
  - **Suspects:** `src/components/Dashboard/widgets/RecipeItemsWidget.vue` (`clearHiddenState` on identity watch), `src/components/CharacterPicker.vue` (`clearSessionForCharacter` in switch paths).
- [ ] PR #509 backlog (deferred at `b3dbf437`, 2026-12-15 audit): rapid-toggle revert — GeneralSettings `persist()` revert callbacks under rapid toggles (per-field sequencing covers the save; revert races on fast toggle-flip-flop remain).
  - **Suspects:** `src/components/Settings/GeneralSettings.vue` (`persist()` revert callback, per-field sequences).
- [ ] PR #509 backlog (deferred at `b3dbf437` + `df816d16`, 2026-12-15 audit): generic toggle errors — settings toggles whose saves fail surface the shared banner but their local optimistic state handling is generic/inconsistent across components.
  - **Suspects:** toggle handlers via `updateSettings` boolean across `src/components/Settings/*`, `src/stores/settingsStore.ts` (`saveError`).
- [ ] PR #509 backlog (deferred at `b3dbf437`, 2026-12-15 audit): savePath supersession — `updateGameDataPath`/`updateLogFilePath` carry no `isCurrent` generation guard (unlike generation-guarded view-prefs saves), so a superseded path save can land after a newer one. (Busy-disable half fixed in `f91d7598`.)
  - **Suspects:** `src/stores/settingsStore.ts` (`updateGameDataPath`, `updateLogFilePath` via `persistWithRebase` default `isCurrent`), `src/components/Settings/GeneralSettings.vue` (`savePath`), `src/components/Startup/SetupPathStep.vue` (`next()`).
- [ ] PR #509 backlog (deferred at `19c87445`, 2026-12-15 audit): `warningTarget` re-pinning — picker divergence warning target re-pin semantics across consecutive follow failures.
  - **Suspects:** `src/components/CharacterPicker.vue` (`warningTarget` assignments in `handleFollowFailure`/`switchTo`/`addCharacter`/`doDelete`).
- [ ] PR #509 backlog (deferred at `19c87445`, 2026-12-15 audit): ignored `installFromBackend` returns — several call sites ignore the installed/refused boolean (identity is re-read from the store afterwards, but a refused install (stale snapshot) is silent at those sites).
  - **Suspects:** `src/stores/startupStore.ts:274`, `src/components/CharacterPicker.vue:332,385,457`, `src/components/Settings/GeneralSettings.vue:893` (checked exemplar: `startupStore.ts:332` in `completeSetup`).
- [x] FIXED (2026-12-15 batch): load-error focus — widget load-failure Retry is reachable but focus management after a load failure (vs the save-failure `pendingFocus` path) was deferred.
  - **Suspects:** `src/components/Dashboard/widgets/RecipeItemsWidget.vue` (`loadError` block, `pendingFocus` watcher covers save-settle focus only).
- [ ] PR #509 backlog (deferred at `19c87445`, 2026-12-15 audit): HMR baseline map miss — `viewPrefBaselines` is a module-level Map; Vite HMR re-executes the settingsStore module and clears it, degrading later saves to the live-copy `baselineFor` fallback until the next install re-seeds.
  - **Suspects:** `src/stores/settingsStore.ts` (`viewPrefBaselines`, `seedViewPrefBaselines`, `baselineFor` fallback in `updateViewPrefs`).
- [x] FIXED (2026-12-15 batch): torn-file atomic writes — `settings.json` is written with a plain `std::fs::write`; a crash/power loss mid-write corrupts the file (see the corrupt-claim entry above for the startup consequence). Atomic write (temp-file + rename) not implemented.
  - **Suspects:** `src-tauri/src/settings.rs` (`update()` file write before memory publish).
- [ ] PR #509 backlog (deferred at `19c87445`, 2026-12-15 audit): revision saturation — settings `revision` bumps via `saturating_add(1)`; at `u64::MAX` the CAS would stop distinguishing writes (practically unreachable, recorded for completeness).
  - **Suspects:** `src-tauri/src/settings.rs` (`update()` revision increment, `update_with` same).
- [ ] PR #509 backlog (deferred at `df816d16`, 2026-12-15 audit): `save_settings` payload/revision coupling — the IPC payload is the whole settings object bound to its embedded revision; decoupling (partial payloads) was left as a broader redesign.
  - **Suspects:** `src-tauri/src/settings.rs` (`save_settings` command), `src/stores/settingsStore.ts` (`saveSettings`, `toBackendSettings`).
- [ ] PR #509 backlog (deferred at `df816d16` + `b41b1a87`, narrowed at 2026-12-15 B review): hidden-id item-range validation in the DB writer — identity existence (`user_characters` OR `game_state_inventory`) and negative ids are already validated inside the setter transaction (`recipe_items_commands.rs:50-67`); what remains is item-id validity: positive-but-nonexistent item ids are stored as-is.
  - **Suspects:** `src-tauri/src/db/recipe_items_commands.rs` (`set_hidden_recipe_item_ids`), `src-tauri/src/setup_commands.rs` (`SCOPED_TABLES` rename/delete carry).
- [ ] PR #509 backlog (deferred at `df816d16`, 2026-12-15 audit): per-field write gating — GeneralSettings per-field save sequencing is partial; fields outside `persist()`'s sequence guard can still race a slower earlier write.
  - **Suspects:** `src/components/Settings/GeneralSettings.vue` (`persist()` per-field sequences, `savePath` path sequence), `src/stores/settingsStore.ts` (`updateSettings` `isCurrent` threading).
- [ ] PR #509 backlog (deferred at `6b58816e` + `9eb3d348`, 2026-12-15 audit): widget `lastFailedOp` single slot — only the latest failed hide/restore keeps a Retry; older superseded failures are intentionally dropped (recorded trade-off, revisit if multi-failure retry is wanted).
  - **Suspects:** `src/components/Dashboard/widgets/RecipeItemsWidget.vue` (`lastFailedOp`, `retryHiddenSave`).
- [ ] PR #509 backlog (deferred at `6b58816e` + `9eb3d348`, 2026-12-15 audit): in-flight `persistWithRebase` generation token — the rebase loop itself carries no generation token; supersession depends entirely on caller-passed `isCurrent` (default always-true), so unguarded callers cannot be superseded once in flight.
  - **Suspects:** `src/stores/settingsStore.ts` (`persistWithRebase`, `updateSettings`/`updateLogFilePath`/`updateGameDataPath` default `isCurrent`).
- [x] VERIFIED (2026-12-15 audit, no code change): terminal retry failure console-only audit — every exhausted-retry terminal banners or is caught: `updateSettings`/`updateViewPrefs` terminals set `saveError`, `useViewPrefs` exhausted retries banner, and the only throwing terminals (`updateLogFilePath`/`updateGameDataPath`) have all callers caught (GeneralSettings `savePath` ×6, SetupPathStep). No console-only terminal remains.
  - **Suspects:** `src/stores/settingsStore.ts` (terminal throws from `persistWithRebase`), `src/composables/useViewPrefs.ts` (exhausted-retry arm).
- [ ] PR #509 backlog (deferred at `9eb3d348`, narrowed at 2026-12-15 B review): GeneralSettings saver paths share one `settingsError` ref — `persist()` and `savePath()` can overwrite each other's error text/status (install watchers do not write it; verified at HEAD).
  - **Suspects:** `src/components/Settings/GeneralSettings.vue` (`settingsError` single ref at :411; writers are the saver paths `surfaceSaveFailure`/`persist`/`savePath` only — install watchers sync locals and never write it).
- [ ] PR #509 backlog (deferred at `2013e4c7`, 2026-12-15 audit): fire-and-forget `updateSettings` callers — ~20 call sites at deferral time ignore the returned boolean; failures now banner via `saveError`, but optimistic local state at those sites is not reverted on failure (see also generic-toggle-errors entry).
  - **Suspects:** `updateSettings(` callers across `src/` (grep `updateSettings(`), `src/stores/settingsStore.ts` (`updateSettings` boolean + `saveError`).
- [ ] PR #509 backlog (deferred at `8a1d9d6b`, 2026-12-15 audit): per-key rebasing of unknown third-party whole-map callers — `updateSettings` whole-object writes (dev-panel or future callers) are not per-key rebased like `updateViewPrefs`; a whole-map writer can still revert a co-fired winner's key.
  - **Suspects:** `src/stores/settingsStore.ts` (`updateSettings` whole-object merge vs `updateViewPrefs` per-key contract), `src/dev-panel/` callers.
- [x] FIXED (2026-12-15 batch): block-list expansion is case-sensitive at resolve time — `apply_skill_block_list` lowercases both sides for comparison but expands each entry via `data.resolve_skill(entry)` with the raw text, and `resolve_skill` does exact-case index lookups, so a lowercase display-name block entry never expands to internal/numeric forms and can miss cross-form inputs. Fix inside `apply_skill_block_list` (case-folded resolve attempt) rather than changing `resolve_skill` semantics for all callers — the original deferral reason.
  - **Suspects:** `src-tauri/src/skillbook_watch.rs` (`apply_skill_block_list` at :154), `src-tauri/src/game_data/mod.rs` (`resolve_skill` at :475, `skill_by_name` / internal-name index).
- [ ] #511 referral (deferred in 4f968578 body; validity re-checked 2026-12-15, narrowed): frontend listener/level-mapping pin — the pure scheduler is pinned (`src/composables/autoSkillbookScheduler.test.ts`, node:test), but the `useAutoSkillbookWatch` adapter (skills-domain listener attach, level-map feeding) has no executed pin; no frontend test harness beyond vue-tsc exists.
  - **Suspects:** `src/composables/useAutoSkillbookWatch.ts` (`ensureSkillsListener`, skills listener, level inputs), `src/composables/autoSkillbookScheduler.ts` (pinned pure half).
- [ ] #511 referral (deferred in 4f968578 body; validity re-checked 2026-12-15, narrowed): remaining module-scope vars in `useAutoSkillbookWatch` (4 at HEAD: scheduler state + rebuild/listener timers) reset on HMR re-evaluation; `globalThis` install flags already prevent duplicate listeners/watchers, so moving them into the scheduler state object is churn-only hardening when next touched there.
  - **Suspects:** `src/composables/useAutoSkillbookWatch.ts:39-42`.
- [ ] PR #509 delta low (2026-12-15): silence-gate exemptions recognize only `invoke()`/`reloadFromBackend()` enclosures — a banner/resolveItem call nested inside a store-method `.then()` chain is still exempt even though the outer promise's failure is the catch's subject. No live victim (delta-5 census); widen the disqualifier to any preceding `.then(` in the receiver when next touching the gate.
  - **Suspects:** `scripts/check-review-patterns.py` (`console_only_invoke_catch_findings` exemption arms).
- [ ] PR #509 delta low (2026-12-15): silence-gate anchor lazy generic span can stop early when a generic contains a `>` followed by `(` (e.g. a function-type member `() => ("lit")`), capturing the literal as the "command" — no live shape in-tree (tree exit 0, TellsView nested trace unaffected); disqualifier sites are existence-only and unaffected. Revisit if a live false-negative appears.
  - **Suspects:** `scripts/check-review-patterns.py` (`_INVOKE_ANCHOR_RE` generic span).
- [ ] PR #509 adversarial low (2026-12-16): silence gate scans promise `.catch(` handlers only — console-only `try/catch` blocks are invisible to it. Extending the scan tree-wide was tried and reverted in the adversarial fix batch: ~66 pre-existing graceful-degradation catches (icon fetches, enrichment loads) are the codebase norm, so a gate would need a curated allowlist design first. The one user-facing victim found (ChatSearchView main search) is fixed product-side; revisit when touching the gate with an allowlist shape (decorative-icon + preset-fallback exemptions).
  - **Suspects:** `scripts/check-review-patterns.py` (`console_only_invoke_catch_findings`).
- [ ] PR #509 adversarial-batch low (2026-12-16): RecipeBrowser shares one `loading` ref between the All-mode Tauri search (`doSearch`) and the skill-filter list load (`loadSkillList` + skill watcher) with no generation ownership — a stale finally from either side can clear the other's spinner, and the unguarded skill watcher can install/clear `allRecipes` for the wrong skill on a fast A→B switch (cross-mode installs are computed-guarded, the A→B race is not). Split the flags or add a list generation when next touching those paths.
  - **Suspects:** `src/components/DataBrowser/RecipeBrowser.vue` (`loadSkillList`, skill watcher, `doSearch`).
