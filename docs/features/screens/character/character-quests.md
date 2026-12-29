# Character Quests Screen

## Overview

The Quests screen is a snapshot-driven quest reference that cross-references CDN quest data against the player's selected character report snapshot. It answers "What quests do I have active?", "Which work orders are done or still todo?", "What requirements or rewards does this quest have?", and "Which of these can I hand in with the items I already hold?"

Turn-in readiness is material-only: active ordinary quests and accepted work orders are marked turn-in-ready when every item objective is covered by the active character's inventory and storage. Quests share one stock ledger, evaluated in key order with active quests first, so a stack claimed by one ready quest is unavailable to a later one; a ready quest without a resolvable turn-in zone does not commit its claim. Objectives glogger cannot check are listed as unverified rather than silently passed, missing quantities are shown, and a ready quest with a resolvable turn-in location can be routed there. Readiness is suppressed with a switch-character prompt when the selected snapshot belongs to another character.

Character state comes from the selected snapshot; quest details come from the CDN quest list. Requirement checks and work-order skill scoping read live game state (`gameStateStore`), so those results can change without a new snapshot. Tab membership stays pinned to the snapshot, except the Uncompleted WOs backlog, whose membership also depends on live skill levels.

## Layout

```text
┌─────────────────────────────────────────────────────────────────┐
│  CharacterName · ServerName                                      │
│  [Active (12)] [Turn-in planner (21)] [Work Orders (8)]          │
│  [Uncompleted WOs (214)] [Uncompleted (3,102)] [Repeatables (376)]│
│  [Completed (45)]                                                │
├──────────────────────────────────┬──────────────────────────────┤
│  QUEST LIST (w-80)               │  QUEST DETAIL PANEL          │
│  Filter: [________]              │                              │
│  [By Area ▾] [Name ▾]  142 shown │  Kill Aberrant Spiders       │
│                                  │  [Eligible]                  │
│  ▼ Serbule (28)                  │  KillAberrantSpiders · Lv 30 │
│    Kill Rats     Lv 5   [Active]  │  Eltibule                    │
│    Bring Bones   Lv 8   [Active]  │                              │
│    Find Herbs    Lv 10  [Active]  │  "These spiders have been..."│
│    ...                           │                              │
│                                  │  ── Quest Info ──            │
│  ▼ Eltibule (15)                 │  Favor NPC: Joeh             │
│    Kill Spiders  Lv 30  [Active]  │  Cancellable: Yes            │
│    ...                           │  Reuse Time: 1h              │
└──────────────────────────────────┴──────────────────────────────┘
```

- Active, Uncompleted, and Completed use the generic quest-list + detail layout; Repeatables uses its own list + detail layout; Work Orders, Uncompleted WOs and Turn-in planner each render a dedicated full-width panel.
- Empty state when no snapshot is selected: import a character report to see quests.
- Loading state while the CDN quest list is still empty for a selected snapshot.
- Hint banner on the Completed, Uncompleted and Repeatables tabs when `completedKeys` is empty (older game clients omit the completed-quest arrays — re-export in-game via Export Character as JSON in Settings → VIP; a newer export whose character genuinely completed nothing shows the same banner and needs no re-export).
- A turn-in readiness banner lists active quests and accepted work orders whose item objectives are covered; a failed readiness lookup appears inline as an error instead of an empty list.
- The quest list marks turn-in-ready rows and can order them first; the detail panel shows per-objective owned/required counts, missing quantities, unverified objectives, and a plan-trip action with the resulting route.

## Data Sources

| Source | When Available | What It Provides |
|--------|---------------|-------------------|
| `characterStore.selectedSnapshot` + `activeQuests` (`get_snapshot_active_quests`) | After a character report import and snapshot selection | Quest keys grouped by snapshot category (see below) |
| `gameDataStore.allQuestsCache` (CDN, via `loadAllQuests` once status is `ready`) | After CDN load | Full quest details plus the pool the Uncompleted tabs are derived from |
| `gameStateStore.skillsByName` (live/report) | After login/full skill list or Character report import | Player skill levels for requirement checking and work-order skill scoping |
| `gameStateStore.favorByNpc` (live/report) | After login/favor events or Character report import | NPC favor tiers for requirement checking |
| `gameDataStore.getQuestSources()` (CDN) | On quest selection | Items that bestow the selected quest |
| `gameStateStore.ownedItemStock` (inventory plus storage) | After inventory/vault data loads | Aggregated held quantities used for readiness and pickup stops |
| Backend `get_quest_turn_in_statuses` | When the CDN quest list is ready and quest keys are known | Per-objective covered/missing counts, unverified entries plus the hand-in step description, turn-in zone, and the turn-in-ready flag |
| Backend `plan_quest_trip` | On the quest detail's plan action | Pickup stops plus the turn-in stop for an ordinary quest |
| Backend `get_quest_craftable_statuses` | Whenever turn-in candidates load | Best-effort hint from one producing recipe, skill level and owned ingredients; selection does not depend on it |
| Backend `plan_turn_in_batch` | On the Turn-in planner's batch action | Shared-ledger pickup/production and turn-in stops for quests and work orders |

**Requirement evaluation** (detail panel only):

- `MinSkillLevel` — compares player skill level (including bonus levels) against the required level.
- `MinFavorLevel` — compares NPC favor tier via `isTierAtOrAbove()` from `useFavorTiers`.
- `ActiveCombatSkill` — checks whether the player has the skill at any level.
- All other requirement types (`QuestCompleted`, `Race`, `TimeOfDay`, etc.) — shown as unknown; the data to evaluate them is unavailable.

## Snapshot Categories

Per-snapshot rows live in `character_active_quests` (`snapshot_id`, `quest_key`, `category`), written at import from the `/outputcharacter` arrays (`ActiveQuests`, `ActiveWorkOrders`, `CompletedWorkOrders`, `CompletedQuests`). The TypeScript mirror is `SnapshotActiveQuest` (`src/types/database.ts`):

| Category | Source array | Meaning |
|----------|-------------|---------|
| `active` | `ActiveQuests` | Quest is currently active |
| `work_order` | `ActiveWorkOrders` | Work order currently accepted |
| `completed_work_order` | `CompletedWorkOrders` | Work order turned in before |
| `completed` | `CompletedQuests` | Non-work-order quest completed; only newer VIP exports include it |

A repeatable work order can appear in both the active and completed export arrays. `QuestsScreen` dedupes by key and prefers the `work_order` state so the order shows as available rather than done.

## Tabs

| Tab | Key | Contents |
|-----|-----|----------|
| Active | `active` | Snapshot rows with category `active`, resolved to CDN details |
| Turn-in planner | `turn_ins` | Dedicated batch panel with Ready, Recipe hint, Skill too low, Missing ingredients, Hint unavailable and No recipe groups (not-routable candidates are hidden and counted below the list); shared `useTurnInBatch` selection and `plan_turn_in_batch` route |
| Work Orders | `work_orders` | Merged Crafting panel (`WorkOrdersPanel`): snapshot active/completed orders plus optional inventory scrolls, with ACTIVE/SCROLL/done status, item/recipe/rewards, board grouping (By Board default, No Grouping), status filter (Open default, plus Completed and All), and Create Project; full-width panel, not the generic two-panel layout. Crafting → Work Orders was removed. |
| Uncompleted WOs | `work_orders_todo` | Computed backlog rendered by `WorkOrdersTodoPanel` (no quest list/detail panels) |
| Uncompleted | `uncompleted` | Every CDN non-work-order quest that is not active, minus permanently completed quests (see `isRepeatable`) |
| Repeatables | `repeatables` | CDN repeatable quests with their own list + detail layout |
| Completed | `completed` | Snapshot rows with category `completed`, resolved to CDN details |

Per-tab category map (`currentTabQuests` / `currentTabCategories`):

- Active maps each key to `active`; Completed maps each key to `completed`.
- Uncompleted maps each quest to `repeatable` when `isRepeatable` is true, else `available`.
- Switching tabs clears the selected quest when the selection is absent from the new tab.

Readiness covers the Active tab and accepted work orders in the Work Orders backlog. Inventory-scroll-only orders stay out; the Work Orders tab keeps its own full-width panel and status filter. Unverified objectives are collected objectives with no item identifier, non-item objectives, and collected objectives with no quantity; they never count as covered.

### `isRepeatableQuest` / `formatReuseTime`

```text
total(q) = (q.raw?.ReuseTime_Days ?? 0) * 1440
         + (q.raw?.ReuseTime_Hours ?? 0) * 60
         + (q.raw?.ReuseTime_Minutes ?? 0)
reuseTimeMinutes(q) = total(q) > 0 ? total(q) : null
isRepeatableQuest(q) = reuseTimeMinutes(q) != null
```

Any quest with a positive `ReuseTime_Days`, `ReuseTime_Hours`, or `ReuseTime_Minutes` CDN field counts as repeatable. It drives two behaviors: completed repeatable quests reappear in the Uncompleted tab (permanently completed non-repeatables are hidden), and the Uncompleted tab badges them `Repeatable` instead of `Available`. `NpcQuestsSection` and `QuestBrowser` use the shared helpers from `src/utils/questDisplay.ts` for their repeat marker and reuse-time label.

Completion history loads asynchronously per character/server. While the request is in flight, the Repeatables tab and quest detail panel show `Loading completion history...` instead of `No completion recorded`; a load error takes precedence and suppresses completion claims until a retry succeeds.

## Components

### QuestsScreen (`src/components/Character/QuestsScreen.vue`)

Top-level screen. Gates on `hasSnapshot` (selected snapshot) and the CDN quest cache, builds the tab lists above, and renders `WorkOrdersPanel` (Work Orders), `WorkOrdersTodoPanel` (Uncompleted WOs), the dedicated Turn-in planner panel (`turn_ins`), or the quest list + detail panels (other tabs).

### QuestListPanel (`src/components/Character/QuestListPanel.vue`)

Left sidebar (w-80) showing the current tab's quests with a category badge per row and a turn-in-ready badge when the shared status marks the quest ready.

Grouping options (default By Area):

- **By Type** — snapshot/derived category in `CATEGORY_ORDER`: Active, Work Order, Done (`completed_work_order`), Completed, Available, Repeatable.
- **By Area** — groups by `DisplayedLocation`.
- **By Board** — for work orders, groups by the turn-in location parsed from the quest description; non-work-order quests fall into `No Board` (sorted last).
- **By NPC** — groups by the quest's `FavorNpc`.
- **By Level** — 10-level buckets (1-10, 11-20, ..., 71-80, 80+).
- **By Keyword** — groups by first keyword.
- **No Grouping** — flat list.

Sorting options (default Name):

- **Name** (alphabetical).
- **Level** (ascending, nulls last).
- **Turn-in-ready first** (ready rows first, then alphabetical).

Text filter matches quest name, area, favor NPC, first keyword, internal name, or category label. Each row shows the display name, a level badge when the quest has a level, the area (small, truncated), and the category badge. Groups are collapsible with sticky headers showing group name and count. Sort and grouping choices persist per screen via `useViewPrefs` (`quests-list`). Rows are keyboard-operable with a roving tabindex (`useRovingList`); group headers are native buttons. `skillsByName` / `favorByNpc` are accepted for requirement context; row badges are category-driven, and eligibility evaluation lives in the detail panel.

### Turn-in planner tab

Full-width panel for the Turn-in planner tab, driven by `useTurnInBatch`. Shared `TurnInPlannerControls` (also used by the dashboard widget) own the start zone (+ Current), the three-way `Turn in now` / `Add craftable` / `Plan everything` mode with per-mode counts, the `Skip gather stops` option and the quest/order scope; all of it persists via `useTurnInPlannerPrefs`. Candidates without a turn-in location are hidden from the list and counted in one line below it; the rest are grouped into Ready, Recipe hint, Skill too low, Missing ingredients, Hint unavailable and No recipe, each with a one-line meaning. Row notes list unverified objectives other than the Scripted hand-in step (shown as `Not checked: …`); clicking a row opens the full quest detail in a popup (plan action hidden there), while the quest detail outside the planner keeps the full unverified list, hand-in step included. `Turn in now` uses owned stock only; `Add craftable` also selects one-recipe hints; `Plan everything` selects every remaining candidate, and the backend adds Craft/Gather stops for missing objectives - `Skip gather stops` drops gather lines but keeps turn-ins. `Select all planable` and `Clear` act on the filtered list (the former selects only rows the current mode can plan); a mode or scope switch drops selections that are no longer planable and reports the count, and the plan button counts the intersection. The one-recipe check decides which quests Add craftable offers; it checks that recipe's skill requirement and ingredient quantities, but it is one recipe and does not prove multi-step production. List and banner readiness is material-only; planner Ready also requires a resolvable turn-in zone. Quests and work orders can be selected together; the plan action calls `plan_turn_in_batch` and renders the route in the shared route-step panel, which starts with a production summary when the plan includes production. A failed readiness lookup leaves an inline error instead of stale candidates.

### WorkOrdersPanel (`src/components/Character/WorkOrdersPanel.vue`)

Full-width panel for the Work Orders tab, moved here from Crafting. Loads active and completed snapshot orders plus optional inventory scrolls via `craftingStore.getWorkOrders`, enriched with item, recipe, rewards, board location/NPC. Skill pills, inventory-scroll toggle, ACTIVE/SCROLL/done badges, multi-select with Create Project, and Industry XP/gold totals are preserved. The `Unknown` work-order skill is displayed as `Gathering` in the skill pills and order rows. Grouping options: By Board (default) and No Grouping; sticky headers show per-group counts. The status filter defaults to `Open` (active orders plus inventory scrolls, including completed work orders whose scroll is still in inventory); `Completed` and `All` are one click away, and selecting a status clears row selection. Crafting → Work Orders was removed.

### WorkOrdersTodoPanel (`src/components/Character/WorkOrdersTodoPanel.vue`)

Backlog layout for the Uncompleted WOs tab. Props: `orders: WorkOrderTodo[]` with `quest_key`, `name`, `craft_skill`, `item_internal_name`, `quantity`, `industry_xp`, `gold_reward`, `is_active`, `board_npc`, and `board_location`.

Backlog construction (`workOrderTodos` in `QuestsScreen`):

- Every CDN quest with a `WorkOrderSkill` outside `Unknown` (Fitz-the-Boatman gathering turn-ins are excluded) for a crafting skill the player has at level 1+.
- Minus quests already in the `completed_work_order` set.
- `is_active` marks keys also present in the `work_order` set.
- Industry XP comes from `SkillXp` / `Industry` rewards; gold from `WorkOrderCurrency` / `Gold` rewards.
- Turn-in board (1 of 9 fixed boards) is parsed per quest: the NPC from the Scripted "Deliver to X" objective and the location from the flavor Description ("…to X in/on/at \<Location\>").

Panel features:

- Text filter (item, name, board), board dropdown, and per-skill filter pills.
- Sort: active first, then by name.
- Checkbox multi-select with select-all/clear, plus `Create Project` (disabled with nothing selected) which calls `craftingStore.createProjectFromWorkOrders` and reports added/skipped counts.
- Rows show an ACTIVE marker when active, the item (rich `ItemInline` with icon + tooltip when 250 or fewer rows are shown, otherwise a plain label to keep the ~1,000-row backlog snappy) with quantity, board location, craft skill, Industry XP, and gold.
- Totals footer with shown count, summed Industry XP, summed gold, and active count.

### QuestDetailPanel (`src/components/Character/QuestDetailPanel.vue`)

Right panel composing the header and three section sub-components. Sections displayed:

- **Header** — Quest name, eligibility badge (shown when the quest has requirements), internal name, level, area (via `AreaInline`).
- **Description** — Italic quest description text.
- **Quest Giver Dialog** — Preface text in a styled quote block.
- **Quest Info** — Grid with favor NPC (via `NpcInline`), cancellable, reuse time, work order skill (via `SkillInline`).
- **Requirements** — `QuestRequirementsSection`.
- **Objectives** — `QuestObjectivesSection`.
- **Rewards** — `QuestRewardsSection`.
- **Completion Dialog** — Success text in a styled quote block.
- **Sources** — `SourcesPanel` showing items that bestow the quest.
- **Keywords** — Tag pills.

### Turn-in readiness (quest detail)

When a turn-in status is available for the selected quest, the detail panel shows a turn-in-ready or not-ready label, the resolved turn-in location when known, and one row per item objective with owned/required and missing counts. Objectives without an item identifier, non-item objectives, and Collect objectives with no quantity appear under "Not verified" and never count as covered. A **Plan turn-in trip** action is offered for turn-in-ready quests with a resolvable turn-in location (hidden with `planAction=false` when embedded in the turn-in planner, which owns batch planning); its route renders through the shared route-steps panel, and planning failures appear inline. This is a material check, not a claim that every objective is satisfied.

### QuestRequirementsSection (`src/components/Character/QuestDetailSections/QuestRequirementsSection.vue`)

Shows each requirement with a met/unmet/unknown status icon:

- **Met** (green checkmark) — Player meets this requirement.
- **Unmet** (red cross) — Player does not meet this requirement, with specifics (e.g., "Sword 32/50").
- **Unknown** (gray ?) — Cannot evaluate (quest completion, race, time-of-day, etc.).

Uses inline components: `SkillInline` for skill requirements, `NpcInline` for favor requirements, `QuestInline` for quest prerequisites.

### QuestObjectivesSection (`src/components/Character/QuestDetailSections/QuestObjectivesSection.vue`)

Lists quest objectives with type label, description, and count. Uses `ItemInline` for objectives that reference items.

### QuestRewardsSection (`src/components/Character/QuestDetailSections/QuestRewardsSection.vue`)

Shows all quest rewards with inline components:

- Favor rewards with `NpcInline` for the favor NPC.
- Skill XP rewards with `SkillInline`.
- Item rewards with `ItemInline`.
- Currency amounts and loot profile references.

## Shared Utilities

### Quest Display Helpers (`src/utils/questDisplay.ts`)

Pure functions for quest data formatting, shared between the Character Quests screen and the Data Browser Quest Browser:

- `getQuestDisplayName()`, `getQuestLevel()`, `getQuestArea()` — basic field extraction.
- `getObjectiveTypeDisplay()` — maps objective type codes to readable labels.
- `getRewardTypeDisplay()` — formats reward entries as readable strings.
- `getRequirementDisplay()` — plain-text requirement description.
- `formatReuseTime()` — formats reuse time from minutes/days.
- `extractNpcKeyFromFavorPath()` — parses `"AreaName/NPC_Foo"` to CDN key `"NPC_Foo"`.
- `extractNpcDisplayFromFavorPath()` — parses to display name `"Foo"`.

### Quest Requirements Composable (`src/composables/useQuestRequirements.ts`)

Core personalization logic for evaluating quest requirements against player data:

- `evaluateRequirement(req, skillsByName, favorByNpc)` — evaluates a single requirement.
- `evaluateQuestEligibility(quest, skillsByName, favorByNpc)` — aggregates all requirements into an overall eligibility status.
- `eligibilityLabel()`, `eligibilityClasses()` — display helpers for eligibility badges.
- `eligibilitySort()` — sort comparator for eligibility ordering.
- `requirementStatusIcon()`, `requirementStatusColor()` — per-requirement status display.

All functions are pure (no reactive state) — callers pass in store values, keeping the logic testable and reusable.

## Eligibility Logic

A quest's overall eligibility is computed from its individual requirements:

| Requirements | Result |
|-------------|--------|
| No requirements | `eligible` |
| All met | `eligible` |
| Some met, some unmet | `partial` |
| None met, some unmet | `ineligible` |
| All met + some unknown | `partial` |
| All unknown | `unknown` |

## Data We Cannot Show (Yet)

Some player questions can't be answered with currently available data:

- **Quest objective progress** — Snapshots record quest keys, not per-objective progress. Turn-in readiness reports which item objectives are covered by held stock and which are missing or unverified; it does not claim completion of non-item objectives.
- **Quest chains** — While prerequisite quests are listed, we can't show a visual chain without quest completion tracking.
- **Exact favor requirements** — `MinFavorLevel` uses tier names ("Friends", "CloseFriends") but doesn't specify exact favor points within a tier.
- **Many requirement types** — Race, TimeOfDay, InteractionFlags, HangOutCompleted, and dozens of other requirement types can't be evaluated against current player data.
- **Old exports lack completed quests** — `CompletedQuests` is only recorded by newer game clients; older exports show an empty Completed tab and an over-full Uncompleted tab until the character is re-exported.

These will become available as the player event parser is extended and new game state domains are implemented.
