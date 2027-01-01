# Frontend-to-Rust Analysis

Analysis of the largest TypeScript logic stores/composables and which parts should move
behind Rust commands, following the existing thin-store pattern.

Status: analysis only (no migration in this ticket). Evidence is from the current
worktree (`feature/fe-to-rust-analysis`).

## Target pattern (in-tree)

`compute_ability_build_stats` (`src-tauri/src/cdn_commands.rs:3174`, registered in
`src-tauri/src/lib.rs:57,926`) is the reference shape:

- **Rust owns domain computation.** The command reads CDN/game data from `GameDataState`,
  resolves mod/item effects, applies formula logic, and returns `AbilityBuildStats`.
- **TS owns invocation + UI state.** `src/composables/useAbilityBuildStats.ts` calls
  `gameData.computeAbilityBuildStats(...)` (`src/stores/gameDataStore.ts:610`), caches by
  ability id, invalidates on build inputs, and exposes a reactive accessor.
- **Contract is typed.** Result/type mirrored in `src/types/abilityStats.ts` (and
  specta-generated shapes where applicable).

The same direction already exists in build planner persistence:
`save_preset_full` is a registered Tauri command (`src-tauri/src/db/build_planner_commands.rs`,
imported `src-tauri/src/lib.rs:182`, registered `lib.rs:1136`) that delegates to
internal `validate_preset_rows` (`db/build_planner_commands.rs:357`) for save/import
validation, while `src/stores/buildPlannerStore.ts` orchestrates UI state, sequencing,
and prompts.

## Scope / evidence

Named candidates (current line counts):

| File | Lines | Role |
| --- | ---: | --- |
| `src/stores/craftingStore.ts` | 1871 | Crafting projects, recursive ingredient resolution, material/stock checks, project-needs index |
| `src/stores/buildPlannerStore.ts` | 2580 | Build preset session state, identity resolution, write sequencing, validation/computed derivations |
| `src/stores/gameStateStore.ts` | 1825 | Live game-state cache, event routing/accumulation, thin fetch wrappers |
| `src/composables/useStorageConsolidation.ts` | 625 | Storage consolidation composable over loaded vault data (planner in `storageConsolidationLogic.ts`, 567 lines) |

Rust commands/data already used by these areas (non-exhaustive): crafting project CRUD +
`check_material_availability` (`src-tauri/src/db/crafting_commands.rs`,
`lib.rs:1109-1122`), CDN/recipe lookups (`resolve_recipe`, `resolve_recipes_batch`,
registered at `lib.rs:863-864`, and `get_recipes_for_item` at `lib.rs:886`), build planner
`save_preset_full`/identity resolution (`src-tauri/src/db/build_planner_commands.rs`;
`save_preset_full` registered `lib.rs:182,1136`).

## Candidate moves

### 1. `craftingStore.ts` — move recipe-tree resolution and project-needs computation to Rust (recommended first)

#### What moves

- A Rust command that resolves a project/recipe material plan in one call: expand
  recipe ingredients recursively, apply craft-count/chance/buffer math, consume
  intermediate stock, flatten leaves, collect intermediates, and return the resolved
  tree + flattened materials + intermediates + currency totals.
- A Rust command (or same family) for "project needs for item" / project-needs index:
  compute which projects need an item (concrete, intermediate, keyword-slot match with
  disabled-keyword rules) from DB project rows + CDN recipe/item data.
- Keep TS-side dynamic-item preference reads/writes and UI selection state; pass the
  relevant disabled-keyword / stock-target inputs into the Rust command.

#### Why

- This is the exact "recursive ingredient tree + per-node IPC" hotspot named in the
  backlog. `resolveRecipeIngredients` (`craftingStore.ts:403`) walks the recipe graph and
  on cache miss calls `getCachedRecipesForItem` (`:84`) per node, which resolves through
  game-data invokes. `resolveStockTargets` (`:964`) resolves recipes per entry then
  invokes `check_material_availability`. `buildProjectNeedsIndex` (`:1060`) loops all
  projects, loads each project (`get_crafting_project`), resolves stock targets, then
  resolves every entry's tree and flattens/intermediate-collects it.
- The store already carries IPC-amortizing caches (`recipesForItemCache`,
  `itemInfoCache`, `ingredientTreeCache`, project-needs TTL cache) to compensate; a Rust
  command can compute over in-process `GameDataState` + DB in one request.
- Pure domain logic (deterministic tree math) fits the `compute_ability_build_stats`
  shape and is easier to unit test in Rust than through store-level async orchestration.

#### Risks / costs

- Contract surface grows: resolved-tree / material-need DTOs must be mirrored in TS (or
  specta-generated) and kept stable.
- Dynamic-item preference semantics (keyword disable set lives in settings/view prefs) and
  stock-target selection rules must be specified as command inputs so behavior does not
  drift.
- Need parity fixtures for chance-to-consume buffer, cycle detection (`visited`),
  intermediate stock consumption, slot-pinned recipes, and keyword-slot matching.

**Effort**: Medium-Large (largest structural payoff [INFERENCE — no runtime benchmark; based on IPC/tree-walk fan-out evidence], but touches core crafting UX).

### 2. `craftingStore.ts` — consolidate material-availability orchestration behind one Rust command

#### What moves

- Fold the multi-step `checkMaterialAvailability` orchestration (`:695`) into one Rust
  command that accepts concrete + dynamic-keyword material requests and returns
  `MaterialNeed[]` (inventory/storage totals, vault breakdown, vendor/price fields,
  dynamic breakdown) using DB availability + CDN item/vendor data.

#### Why

- Today TS fans out to `check_material_availability`, `get_vendor_purchasable_item_ids`,
  and `resolveItemsBatch`, then merges results client-side. The data sources are already
  Rust-side; one command removes IPC chatter and centralizes the join.

#### Risks / costs

- Price/estimate rules currently use frontend helpers (`getItemPrice`/`getEstimatedPrice`
  in store scope) and settings; those rules must stay identical or be passed in.
- Lower algorithmic risk than tree resolution, but touches many UI-visible fields.

**Effort**: Medium.

### 3. `buildPlannerStore.ts` — keep orchestration in TS; extract only pure domain derivations

#### What moves (selective)

- Pure derivations that encode game/domain rules and are easy to drift: armor-type/set
  counting, slot mod-capacity/CP-used summaries, mod-skill/slot resolution helpers used
  for validation previews, and any duplicated preset-validation preview logic that can
  share a Rust validator path.
- Optional: a single "resolve build planner view" command for derived summaries if/when a
  UI path needs them in bulk (not required now).

#### What should not move

- Write sequencing and correctness guards in `commitFull` (`:606`), generation/select
  sequencing, `writeChain`, prompt/report sessions, and loading/error state. These are
  UI/session orchestration concerns (reactive store lifecycle), not domain computations.
- Identity resolution flow is already partly Rust-backed
  (`resolve_build_planner_character_identity`); keep TS as the coordinator.

#### Why

- The store is large (2580 lines) but much of it is state-machine/orchestration, not
  heavy computation. The high-value domain logic (full-save validation/persistence) is
  already in Rust (`save_preset_full` command plus internal `validate_preset_rows` validator,
  `db/build_planner_commands.rs`). Moving orchestration would fight the Pinia model and
  add IPC without reducing complexity.

#### Risks / costs

- Over-moving creates chatty command calls for reactive UI state. Validation parity is the
  main drift risk; prefer shared Rust validation over duplicating rules.

**Effort**: Small-Medium for selective extractions; Large/poor ROI for orchestration moves.

### 4. `storageConsolidationLogic.ts` — optional single Rust planning command

#### What moves

- A pure `compute_storage_consolidation_plan` command taking owned-storage rows, vault
  capacities/metadata, bank designation, and item metadata (stack sizes/keywords/type),
  returning the `ConsolidationPlan` (`moves`, `blockedItems`, zone stops/stats).

#### Why

- The planner is deterministic and algorithmic (`planConsolidation` in `storageConsolidationLogic.ts`, `:210-567`, 358 lines):
  grouping/duplicate detection, capacity-aware move selection, zone
  pickup/dropoff/local classification, and stats. It is a good fit for a Rust unit-tested
  pure function/command.

#### Why not first

- It currently computes over data already present in frontend stores (no per-node IPC).
  Benefit is mainly testability and isolation from Vue reactivity; [INFERENCE] it may
  also improve perf for large datasets, but it does not remove the same per-node IPC tax
  as crafting.

#### Risks / costs

- Input payload can be large (all owned storage + vault metadata). Needs stable DTOs and
  parity tests for bank preference, cross-character/account-vault rules, and zone ordering.

**Effort**: Medium.

### 5. `gameStateStore.ts` — keep as thin session cache; no large migration

#### What moves

- No broad move. Keep targeted fetches as thin invokes (current pattern) and keep
  session-only accumulators local unless a specific aggregation becomes shared/reused.

#### What should stay (explicit)

- Event handlers that maintain session feeds and transient UI/session semantics:
  `handleChatStatusEvent`, retained DARK `handleInventoryEvent`,
  XP-rate/ETA accumulation, clock ticks, and feed
  de-dupe/reset behavior. These depend on session timing (`startupComplete`, replay tags)
  and feed UI shape.
- Thin domain fetch wrappers (`fetchCombatWisdomMonsters`, `fetchArenaStats`, etc.) are
  already "thin store over Rust commands" in effect.

#### Why

- The file is large (~1800 lines) but mostly declarations + straightforward invoke/event
  wiring. Moving session-feed logic to Rust would add new state/event round-trips and
  couple backend state to UI-only feed semantics with little correctness gain.

#### Risks / costs

- Migration risk outweighs benefit; likely regression surface in live event handling.

**Effort**: N/A (defer). Small targeted extracts only if a concrete duplicated domain rule appears.

## Ordering (recommended)

1. **Crafting tree resolution command(s)** (candidate 1) — highest expected IPC/churn
   reduction [INFERENCE — structural, no runtime benchmark], pure domain logic, matches
   `compute_ability_build_stats` shape.
2. **Crafting material-availability consolidation** (candidate 2) — removes remaining
   multi-invoke fan-out and centralizes joins; can share DTOs with (1).
3. **Build planner selective derivation extraction** (candidate 3) — only where rules are
   duplicated/drifting; keep write/session orchestration in TS.
4. **Storage consolidation planner command** (candidate 4) — optional, after parity test
   fixtures exist; do when vault sizes or maintainability justify payload cost.
5. **GameStateStore** (candidate 5) — defer; revisit only for a specific shared rule.

## Recommended first slice

Implement candidate 1 as a single Rust command that resolves one recipe/project entry plan
for the crafting view:

- Input: recipe identity + desired quantity/craft-count mode + consume buffer +
  expand-item ids + pinned slot item ids + intermediate-stock snapshot + disabled dynamic
  keyword ids/preferences needed for the tree.
- Output: resolved ingredient tree + flattened materials + intermediates + currency totals.
- TS change: `craftingStore.resolveRecipeIngredients`/flatten/collect callers become a thin
  invoke + cache keyed by the same inputs; keep `checkMaterialAvailability` as a follow-up
  slice.

Rationale: smallest vertical slice that removes per-node IPC from the hottest path, has a
clear parity oracle (existing TS result), and follows the in-tree thin-command pattern.

## What should stay in TS

- Pinia store state, reactivity, component-facing computed/view models, and localStorage/
  view-preference UI state.
- UI/session orchestration: write queues/sequencing, generation/select guards, prompt
  flows, loading/error banners, and event-feed timing semantics.
- Settings/view preference ownership (`useSettingsStore`, dynamic-item disabled sets) unless
  a Rust command needs them as explicit inputs.
- Navigation/view composition and purely presentational transforms.

## Evidence notes

- Line counts measured with `wc -l` on the four named files in this worktree.
- Command/pattern references inspected: `src-tauri/src/cdn_commands.rs`,
  `src-tauri/src/lib.rs`, `src-tauri/src/db/crafting_commands.rs`,
  `src-tauri/src/db/build_planner_commands.rs`, `src/composables/useAbilityBuildStats.ts`,
  `src/stores/gameDataStore.ts`, `src/types/abilityStats.ts`, and the four named TS files.
- No runtime benchmark or profiler run was performed; performance claims are structural
  (IPC/fan-out/tree-walk shape) and marked by evidence above.
