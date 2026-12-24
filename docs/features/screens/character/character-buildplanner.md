# Character Build Planner

## Overview

The build planner is a **"plan what you want"** tool for designing combat builds. In Project Gorgon, the real power of a build comes from treasure effects (mods) on gear -- picking the right mods for your skill pair across all equipment slots is the core optimization loop for endgame players.

The planner lets you pick two combat skills, set a target level/rarity, and then browse and assign treasure effects to each equipment slot. It also supports ability bar planning (primary, secondary, and sidebar), crafting point budget tracking across augments/shamanic infusion/crafting enhancements, and saving multiple named builds per character.

## Game Mechanics Reference

### Rarity and Mod Distribution

Items have a "main" skill (whichever ends up with more mods) and an "auxiliary" skill. Which skill is main vs auxiliary is determined dynamically by what the player puts on the item — the first skill to claim more slots becomes main.

Rarity only decides **how many** mod slots an item has. The distribution rules are:

- **Any one combat skill can claim at most 3 slots** (`MAX_MODS_PER_SKILL`) — same cap for either skill on the item, at every rarity.
- **At most two combat skills** per item.
- **Generic mods (including endurance) are unconstrained filler** — they take any slot a skill mod doesn't. This is why crafted items routinely come out as 3 shield + 2 generic, 2 shield + 2 generic, or all generic.

| Rarity | Total Mods | Valid Configurations (main + aux + generic) |
|--------|-----------|---------------------|
| Common | 0 | — |
| Uncommon | 3 | 3+0+0, 2+1+0, 2+0+1, 1+1+1, 1+0+2, 0+0+3 |
| Rare | 3 | 3+0+0, 2+1+0, 2+0+1, 1+1+1, 1+0+2, 0+0+3 |
| Exceptional | 3 | 3+0+0, 2+1+0, 2+0+1, 1+1+1, 1+0+2, 0+0+3 |
| Epic | 4 | 3+1+0, 3+0+1, 2+2+0, 2+1+1, 2+0+2, 1+1+2, 1+0+3, 0+0+4 |
| Legendary | 5 | 3+2+0, 3+1+1, 3+0+2, 2+2+1, 2+1+2, 2+0+3, 1+1+3, 1+0+4, 0+0+5 |

`RARITY_CONFIGS` is derived (`buildRarityConfigs` enumerates every split satisfying the cap and `aux <= main`, skill-heavy first) rather than hand-listed.

The planner uses a **constraint solver** (`computeSlotConstraints` in `buildPlanner.ts`) that tracks which configurations are still reachable as mods are added. Empty slots dynamically show what types of mods can fill them (e.g., "Ice Magic, Knife Fighting, or Generic" or "Ice Magic only").

- **Augmentation** adds one extra mod to any item (except belts). Costs 100 CP from the item's budget.
- **Mods are unique per item** -- no duplicates of the same power on one piece of gear.
- **Mastercrafted/Foretold** items follow legendary distribution with 160 CP.
- **Crafting points**: Crafted items have 120 CP, dropped items have 100 CP, mastercrafted/foretold legendaries have 160 CP.
- **Armor types**: Armor pieces have a material type (Cloth, Leather, Metal, Organic). Equipping 3+ pieces of the same type grants a set bonus.
- **Belts**: Common has 0 mod slots and Uncommon has exactly **1** mod slot (slot-specific capacity: `getSlotModCapacity` in TS / `slot_mod_capacity` in Rust; `RARITY_DEFS` Uncommon stays 3 for other slots). Belt mod eligibility is the game's **Waist-slot filter**: only CDN powers whose `Slots` include `Waist` are eligible (available examples include generic AnySkill powers such as `ArmorRepairBoost`; belt-specific powers such as `HammerBuckleHealChance` with `Unknown` skill are Waist-eligible but currently `IsUnavailable`-filtered from pickers; any other Waist-eligible power is also allowed). The existing availability/obsolete check (`IsUnavailable`) keeps unavailable and obsolete entries filtered out. Belts have no CP budget and no augment slot; augments and CP recipes are rejected (including zero-cost `cp_recipes` rows; pre-existing legacy Belt CP rows are tolerated on save and stay visible/removable in the Craft Points section). `docs/CDN-full-examples/tsysclientinfo.json` is authoritative for allowed powers; see the [List of Treasure Effects: By Slot](https://wiki.projectgorgon.com/wiki/List_of_Treasure_Effects:By_Slot) Waist column.

### Crafting Point Budget

Three systems consume CP from an item's budget:

1. **Augmentation** (100 CP) -- adds one TSys power from any skill. Max 1 per item. Not available on belts.
2. **Shamanic Infusion** (100 CP) -- adds fixed effects like +Armor, +Sprint Speed. Uses `AddItemTSysPower()` recipe effects. Max 1 per item.
3. **Crafting Enhancements** (5-20 CP) -- adds armor, pockets, or elemental damage via Tailoring/Blacksmithing recipes. Uses `CraftingEnhanceItem*()` recipe effects. Can stack multiple of the same recipe as long as CP remains. Filtered by slot body part.

All three consumers are gated at entry, re-checked at intent run time (`addModIntent`, `addCpRecipeIntent`), and enforced by the backend aggregate validator. A slot with no base item (including a placeholder row with `item_id` 0, created when per-slot item skills are edited before selecting an item), a Belt, or a Racial slot has a 0 CP budget; over-budget, negative-cost, and multiple-shamanic-infusion writes are rejected, and any Belt CP recipe row is rejected (`cp-recipe-on-belt`, even when `cp_cost` is 0). Legacy negative-cost rows are tracked only as `negative-cp-cost` reject issues and excluded from every used/remaining CP sum (`slotCpUsed`, `getSlotCpUsed`, TS/Rust validators), so they cannot credit budget; Belt CP rows short-circuit to `cp-recipe-on-belt` before the negative-cost check, so a negative-cost Belt row emits only `cp-recipe-on-belt`.

### Equipment Slots

- **Head, Chest, Legs, Hands, Feet** -- armor slots (participate in armor set bonuses)
- **Main Hand** -- weapon (Sword, Staff, Hammer, etc.)
- **Off Hand** -- shield, orb, bow, claw, etc.
- **Ring, Necklace** -- jewelry
- **Belt** -- Common 0 / Uncommon 1 mod slot, Waist-slot power filter (any Waist-eligible power: generic, belt-specific, or skill-specific), no CP, no augments, mapped to CDN's "Waist" slot

### Ability System

- **Primary skill bar**: 6 ability slots
- **Secondary skill bar**: 6 ability slots
- **Sidebar**: Configurable 6-12 slots (default 6) for sidebar skills (First Aid, Armor Patching, Survival Instincts)

Abilities are assigned per-slot (discrete positions matching the in-game bar). Only one tier of each ability family can be on a bar at a time. Mods often boost specific abilities by name, creating a link between mod and ability selection.

### References

- <https://wiki.projectgorgon.com/wiki/Items>
- <https://wiki.projectgorgon.com/wiki/Augmentation>
- <https://wiki.projectgorgon.com/wiki/Treasure_Effects>
- <https://wiki.projectgorgon.com/wiki/Shamanic_Infusion>
- <https://wiki.projectgorgon.com/wiki/Belt>
- <https://wiki.projectgorgon.com/wiki/List_of_Treasure_Effects:By_Slot>
- <https://wiki.projectgorgon.com/wiki/Combat>
- <https://wiki.projectgorgon.com/wiki/Armor>
- <https://www.gorgonexplorer.com/>

---

## Architecture

### Layout

Three-panel PaneLayout with resizable/collapsible panes:

- **Header**: Build completeness indicator
- **Left pane** ("Equipment"): Paper doll layout with build selector, default settings (rarity/level), two-column equipment grid, aggregated stats, and ability bar summaries with inline skill selectors
- **Center**: Slot detail panel (item card + mod slots on left, tabbed mod browser / CP recipes on right) or global mod search
- **Right pane** ("Build Summary", 550px default, up to 900px): Tabbed effect views (By Skill, Effect Totals, By Ability)
- **Popups**: Ability picker dialog (per-slot), item picker dialog (with preview panel)

### Files

| Layer | File | Purpose |
|-------|------|---------|
| Backend | `src-tauri/src/db/build_planner_commands.rs` | Persistence: presets, mods, slot items, abilities, CP recipes; aggregate constraint validator shared by save/import/apply |
| Backend | `src-tauri/src/cdn_commands.rs` | CDN queries: combat skills, TSys powers, power info, CP recipes for slot, item search with effect resolution, batch TSys↔ability lookup |
| Backend | `src-tauri/src/game_data/mod.rs` | GameData struct with precomputed TSys↔Ability index, constraint solver data |
| Backend | `src-tauri/src/db/migrations.rs` | v5: build tables, v6: slot items, v7: abilities, v8-v9: per-slot props, v21: CP recipes |
| Store | `src/stores/buildPlannerStore.ts` | Pinia store: backend projection, CRUD orchestration, aggregate writes through one serialized `save_preset_full` queue |
| Composable | `src/composables/buildPlannerIntents.ts` | Pure intent builders: derive the complete desired preset state; no IPC or local mutation; shared TS validator mirror (`validatePresetInput`) and runtime gates |
| Types | `src/types/buildPlanner.ts` | Interfaces, constants, rarity configs (`RARITY_CONFIGS`), constraint solver (`computeSlotConstraints`), helper functions |
| Composable | `src/composables/useBuildCrossRef.ts` | Mod↔ability cross-referencing via precomputed backend index (single batch call) |
| Composable | `src/composables/useBuildStats.ts` | Shared item attribute aggregation, CP budget totals |

### TSys ↔ Ability Cross-Reference

A precomputed bidirectional index built once at CDN load time (`build_tsys_ability_index` in `game_data/mod.rs`). Uses three matching strategies:

1. **Attribute token matching** (most reliable): Extracts `{TOKEN}` keys from TSys effect descriptions, matches against ability combat stats (`attributes_that_delta_damage`, `attributes_that_mod_base_damage`, etc., including DoT sub-arrays)
2. **Icon ID matching**: Checks if an ability's `icon_id` appears in `<icon=NNNN>` tags in TSys text effect descriptions
3. **Text name matching** (fallback): Searches for ability display names in text effect descriptions, with prefix disambiguation to avoid "Pound" matching "Pound To Slag" (longer names get priority, only names 4+ chars)

Stored as two `HashMap`s in `GameData`:

- `tsys_to_abilities: HashMap<String, Vec<u32>>` — TSys key → all ability IDs (all tiers of matched families)
- `ability_to_tsys: HashMap<u32, Vec<String>>` — ability ID → TSys keys

Frontend access via `get_tsys_ability_map` Tauri command (batch lookup, O(1) per key). `useBuildCrossRef.ts` makes one batch call when slot powers change, caches the result, and provides `isAbilityRelated()` / `getAbilitiesForPower()` as pure in-memory lookups.

### Components and Composables

Components live in `src/components/Character/BuildPlanner/`; the build-planner composables are in `src/composables/`:

| Component / composable | Purpose |
|-------------------------|---------|
| `BuildPlannerScreen.vue` | Top-level: PaneLayout with left/center/right panels |
| `BuildCompleteness.vue` | "X/10 slots, X/Y mods, X/3 bars" progress in header |
| `PaperDollLayout.vue` | Left pane: build selector, defaults (rarity/level), paper doll grid, ability bars |
| `PaperDollSlot.vue` | Compact slot indicator in the paper doll grid |
| `PaperDollStats.vue` | Center stats column: aggregated item attributes, armor set bonuses |
| `SlotDetailPanel.vue` | Center pane: slot header, item card, skill overrides, two-column mod/CP layout |
| `ModSlotList.vue` | Left column: mod slots with constraint-based labels, augment slot, CP bar + assigned recipes (grouped with counters), "Slot Rules" tooltip |
| `ModSlotBar.vue` | Single mod slot: filled (with effects/tier/remove) or empty (shows allowed mod types) |
| `ModBrowser.vue` | Right column (Mods tab): skill filter (defaults to build skills + generic), ability filter, text search, compact mode. Click-to-add with constraint validation |
| `ModBrowserItem.vue` | Mod card: icon, skill badge, effects, equip slot chips, tier selector, "+ Mod" and "+ Aug" buttons, ability cross-reference labels |
| `CpRecipePanel.vue` | Right column (Craft Points tab): available CP recipes for the slot |
| `CpRecipeOption.vue` | Available CP recipe: name, cost, effect description. Disabled when insufficient CP |
| `CpProgressBar.vue` | Visual progress bar for crafting points |
| `ItemPickerDialog.vue` | Large modal: two-panel item browser (search/filter on left, item preview with full stats on right, "Select" button) |
| `SlotItemPicker.vue` | Item search with name, skill, armor type, resolved effect text search, and level filters. Preview mode for dialog |
| `AbilityPickerDialog.vue` | Modal popup: per-slot ability selection, search, tier constraint toggles, two-column family-grouped browser. Closes on selection |
| `AbilityBarSummary.vue` | Per-bar cards with inline skill selector dropdown, fixed-position ability grid, clickable slots, tooltip on hover, configurable sidebar slots |
| `AbilityFamilyOption.vue` | Clickable ability family card: icon, base name, tier selector buttons, selected tier stats, mod boost count |
| `BuildSummary.vue` | Right pane: tabbed effect views (By Skill, Effect Totals, By Ability). Uses precomputed TSys↔Ability index for "By Ability" tab |
| `AbilityDamageCard.vue` | Per-ability effect card with aggregated mod effects and source labels |
| `EffectLine.vue` | Color-coded effect (green positive, red negative), raw string or structured |
| `TierSelector.vue` | Segmented control (<=5 tiers) or StyledSelect dropdown (>5 tiers) |
| `GlobalModSearch.vue` | Cross-slot search of all assigned mods |
| `useGearImportFlow.ts` | `src/composables/`: prompt/picker state machine for remembered-gear review and manual imports (unmount-guarded async continuations) |

### Database Tables

| Table | Migration | Purpose |
|-------|-----------|---------|
| `build_presets` | v5, v111 | Build definitions: name, skills, target level/rarity, notes. v111 rewrites every non-canonical raw key (legacy `Name@Unknown`, whitespace-padded server scopes) to the canonical resolved identity |
| `build_preset_mods` | v5 | Assigned treasure mods per slot (power_name, tier, is_augment) |
| `build_preset_slot_items` | v6, v8, v9 | Base item per slot with per-slot level, rarity, crafted, masterwork, skill overrides |
| `build_preset_abilities` | v7 | Ability bar assignments (bar, slot_position, ability_id). Slot positions are preserved |
| `build_preset_cp_recipes` | v21 | CP-consuming recipe assignments. Crafting-enhancement recipes can appear multiple times (stackable); shamanic infusion is max 1 per slot |
| `build_remembered_gear` | v110, v111 | Last confirmed slot→item choice per character (type id + name + rarity + mod signature sorted by Unicode code point; level and crafted flag are not encoded), used to disambiguate owned copies and pre-fill new presets. v111 clears pre-existing rows once, enforces non-empty fingerprints, and adds the user-confirmed `augment_power` override (NULL = infer from report); its shared normalizer canonicalizes every raw planner key alongside presets, and runtime identity discovery or canonical saves re-key fallback/legacy aliases onto the resolved real server |

### Data Flow

```text
CDN (tsysclientinfo, tsysprofiles, abilities, skills, recipes)
  | parsed at startup
GameData (Rust, in-memory)
  | builds precomputed indices including TSys↔Ability cross-reference
  | queried via Tauri commands (batch lookups, O(1) per key)
buildPlannerStore (Pinia)
  | reactive state
BuildPlanner components (Vue)
  | user edits
Tauri commands -> SQLite (6 tables; 5 preset tables cascade, remembered gear cleaned explicitly)
```

Every edit builds a complete `SavePresetFullInput` from the current aggregate;
the store runs its TS validator mirror and calls `save_preset_full` (one write
per edit; a composite gesture such as a skill change may issue more than one
edit). The backend validates the aggregate **before** touching rows, replaces
all child tables and the base fields in one `BEGIN IMMEDIATE` transaction, and
returns the resulting aggregate; the store assigns children only from that
response. `import_build_preset` and `apply_remembered_gear` use the same
backend validator on their write paths. `get_build_preset_full` is the read
path, and `apply_remembered_gear` stays a specialised create-flow operation
because it reports per-slot skips.

Each serialized write returns an explicit outcome — committed, failed
(validation rejection, runtime intent rejection, or backend error),
landed-but-discarded (the backend write landed, but a preset/character switch
discarded its response before touching the active projection), or non-error
discarded (preset/character supersession before the write or queued reload
drop). Current-preset failures and blocked edits are recorded in a store-level
`writeError` banner rendered at the top of the planner (dismissible); a
successful write, preset/character switch, active-preset delete, or dismiss
clears a build error, and stale or discarded writes never overwrite a newer
message. A preset-list refresh failure uses the same banner with a null preset
id: the last good list stays rendered, preset selection preserves it, and it
clears on a successful list refresh, a newer successful write, character
switch, dismiss, or an active-preset delete reset. A picker-confirmed gear
apply that lands after a same-character preset switch still remembers its
choices for the captured character and reports that the previous build was
imported without altering the newly active build; a character switch unmounts
the planner, so
that local status message is not shown there. The create-flow
`apply_remembered_gear` write runs under a per-preset edit gate: the target
preset blocks edits and drops queued replace-all writes from the pre-apply
projection until the backend apply and its post-apply refresh finish, while a
different active preset stays editable. Switching away from the applying preset
and back during the apply cannot accept a stale pre-apply edit. A mid-create
character switch (identity/generation change) abandons the remembered-gear
apply—no backend apply, refresh, or prompt is left for the switched-to
character; a same-character preset switch still lets the apply finish for its
new build.

---

## Feature Details

### Build Management

- Multiple named builds per character, scoped by one canonical backend identity (`db::character_identity::CanonicalCharacterIdentity`): a real requested server wins, otherwise the latest snapshot's real server, otherwise the unique real server in `user_characters`; only when no single real server exists (none or ambiguous servers) does it fall back deterministically to `Name@Unknown`. Character and server names are trimmed on write boundaries (login, report import, manual save, `resolve`/`fallback`) and compared trimmed/deduped when resolving identities (SQL compares use the ASCII-whitespace trim set; the unreleased V112 normalizes legacy padded `user_characters`/`character_item_snapshots` rows by Rust-trimmed grouping). The frontend resolves this identity through `resolve_build_planner_character_identity` and never builds an alias itself; presets, remembered gear, picker, apply, store, and setup lifecycle all use the canonical `character_id`. When a character first gains a uniquely resolved real server (report import, login registration, or manual save), existing fallback-keyed presets and remembered rows move onto that canonical key without overwriting real-server rows or shared ambiguous fallbacks; reads also include visible fallback rows during the transition, and canonical writes rewrite legacy aliases. Planner writes accept identities backed by either `user_characters` or `character_item_snapshots` rows (including snapshot-only real identities and `Unknown` user rows with real snapshots). Planner writes refresh a cached fallback identity after backend reconciliation (best effort: a failed refresh leaves the cached identity stale instead of failing an already committed write). In-flight create/import/clone/load operations capture the settings scope and generation before resolving identity and are abandoned (before any backend mutation or preset read) if either changes, including when the new scope's own resolution completes first; fallback reuse after a rejected identity refresh only applies within the captured settings scope. Queued gear prompts/skip reports re-key and compare through the same canonical name+server rules so a fallback→real transition keeps the active prompt/notice.
- Character delete clears remembered gear for the deleted character's canonical identity and the legacy `Name@Unknown` fallback only when the deleted row was its name's last identity source across both `user_characters` and `character_item_snapshots` (deleting an `Unknown` or real row while a user or snapshot-only sibling server remains never clears that sibling's remembered gear). Rename resolves the source identity before moving rows and the destination identity after, then guards/moves the canonical key and destination-guards the requested, canonical, and fallback keys; literal `Unknown` server moves preserve shared fallback history owned by another same-name identity or by ambiguous multi-server siblings, and only a sole unambiguous literal-`Unknown` source owns/moves the fallback alias.
- Picker/apply snapshot lookup prefers the resolved real server's latest item snapshot, then falls back to the latest non-real/`Unknown`-server snapshot for that character (unique-user-server resolution with only legacy `Unknown` snapshots works); it never borrows another real server's snapshot.
- Create, rename, delete builds via modal dialogs
- Auto-selects first build on load
- Build-level settings: default target level (1-125), default target rarity

### Paper Doll Equipment Layout (Left Pane)

- Build selector (dropdown + New/Rename/Delete) at top of left pane
- Collapsible "Set Defaults" section for rarity and level defaults
- 10 slots arranged in a paper doll grid with two columns:
  - **Left column**: Armor slots (Head, Chest, Legs, Feet, Hands)
  - **Right column**: Non-armor slots (Main Hand, Off Hand, Necklace, Ring, Belt)
  - **Center**: Aggregated stat bonuses from base items, armor set bonus indicators
- Each slot indicator shows: item icon, slot name, mod fill count, completion status (border color)
- Clicking a slot opens it in the center panel
- Ability bar summaries always visible below the equipment grid (no tabs)
- "Import Equipped" picks candidate items from the latest Storage report; the report has no worn flag, so
  the user confirms. Item dropdowns show the regular mods' skill pair (e.g.
  `Lycanthropy/Unarmed`, or a single skill when all regular mods share one) from resolved power
  metadata (recomputed from the effective mods after an Augment choice). For an augmented selected
  item, the picker shows an **Augment** selector whose options are keyed by mod index (unique per
  candidate, so same-power regular+augment rows stay distinct), listing its powers with skill/effect
  labels and defaulted to the inferred augment; an ambiguous item is marked "⚠ review augment" and
  pre-selects the latest balanced guess; an item whose augment position could not be inferred at all
  is marked "⚠ augment unclear" (fallback last power, starts unselected). The user's choice flips
  only the chosen mod index and is applied and stored as the remembered `augment_power` override (a
  candidate copy adopts the override only when marking one same-power mod as augment reproduces the
  remembered fingerprint, so a confirmed choice survives later picker opens and auto-applies without
  rewriting alternate copies or same-power shapes).
  Confirmed slot→item choices are remembered per character with a fingerprint
  (item id + name + rarity + mod signature sorted by Unicode code point, matching the backend) so owned copies of one type stay distinct, and are
  applied automatically only to newly created presets from scratch (the picker still
  pre-selects an unambiguous, unflagged remembered match on later opens — matched by
  current fingerprint; a best guess otherwise, and augment-unclear picks stay unselected); reselecting
  a cleared or edited preset never restores gear automatically.
  Applying chosen slots replaces each slot's item and mods and clears that slot's CP recipes
  (the old recipes belonged to the replaced item). An applied slot whose mods fail validator
  rules is reported with skip reason `invalid-state` and left untouched. If the live gear
  apply succeeds but the separate best-effort remember step fails, the picker keeps the
  successful apply count and reports "Imported N slots, but could not remember gear choices:
  …" instead of the plain success message.
  Snapshot rows with missing or blank reported rarity infer candidate rarity from the mod shape
  (5+ regular mods → Legendary, 4 → Epic, ≤3 → Uncommon; Belt → Uncommon, Racial → Common)
  instead of defaulting to Epic, so imported Legendary gear keeps its 5 mod slots; explicit
  non-empty report rarity is preserved unchanged, while missing or blank rarity is inferred.
  Remembered choices require the current fingerprint identity. Migration v111 clears pre-existing
  remembered-gear rows once (pre-fingerprint and old-Epic-inferred rows are incompatible), so the
  user reconfirms the loadout once and later creates remember gear again. The same unreleased v111
  migration canonicalizes every distinct raw build-planner key (legacy `Name@Unknown` and
  whitespace-padded/non-canonical server scopes) through the canonical identity resolver (latest
  snapshot, then unique `user_characters` real server; unresolvable/ambiguous names keep the
  deterministic `Name@Unknown` fallback); presets follow in place, while remembered rows were just
  cleared and any surviving fixture rows merge with existing canonical/real-server rows winning on
  `(character_id, equip_slot)` conflicts. The same unreleased V112 also normalizes the identity
  source tables themselves: legacy whitespace-padded `user_characters`/`character_item_snapshots`
  rows merge onto their trimmed identity (blank/`???` trimmed names delete), which v111's
  planner-key canonicalization did not touch. At runtime, discovering a unique real server for a
  fallback-keyed character (report import, login registration, or manual save) re-keys those
  fallback presets and remembered rows onto the canonical real-server key without overwriting
  existing real-server rows or shared ambiguous fallbacks; canonical saves also rewrite legacy
  aliases, and reads expose fallback rows during the transition before a write reconciles them.
  Planner writes accept identities resolved from either `user_characters` or
  `character_item_snapshots`, including snapshot-only real identities and `Unknown` user rows with
  real snapshots. Missing optional identity-source tables in partial migration fixtures are
  tolerated by the resolver and skipped.
  Duplicate item types and flagged items are **not silently skipped**: auto-apply only reuses an
  unambiguous, unflagged remembered type. Slots the backend reports are listed with a reason, a concise
  notice lists the outstanding slots, and the pre-filled picker opens for review; a rejected gear
  report is reported the same way and the notice says the picker is unavailable if the retry cannot
  open it. Cancel closes the picker without applying anything. Slots with neither a candidate nor a
  remembered pick are left untouched and are not listed. The notice is session-scoped to its build:
  a concrete slot skip clears once that slot has an item, the synthetic apply-failed skip clears
  once the build's slot items are edited, and once every skip is satisfied the session ends
  permanently so clearing a slot later cannot resurrect the notice. The report/notice session lives
  in the build planner store, so it survives the planner view unmounting and remounting while that
  same build and character remain active; a character switch or deleting the build clears it
  permanently. Switching builds suppresses an outstanding notice without dismissing it; the
  picker-unavailable label stays session-scoped to its build and character: a fresh report for the
  same build/character preserves the current label (ignoring the incoming flag) until a picker load
  re-derives it, only a picker load for that same build/character updates it (a later successful
  load clears it), installing a report for a different build/character starts from that report's
  incoming flag instead of preserving the old label, and ending the session clears it.
- Deleting the active build clears all of that build's state and auto-selects the next remaining
  build (or its predecessor, or the first). With no build selected, the empty state offers both a
  build selector for existing builds and a "+ New Build" button; creating a build from that empty
  state selects and opens the newly created build.

### Slot Detail Panel (Center Panel)

When a slot is selected, the center panel shows:

**Header row**: Slot name, mod count badge, augment indicator

**Per-slot skill overrides**: Primary and secondary skill dropdowns that override the build defaults for this slot

**Two-column layout**:

**Left column** -- "What's on the item":

- **Item card**: Icon, name, level (editable inline), vendor value, rarity selector, crafted checkbox, masterwork/foretold checkbox (legendary only), resolved effect descriptions, change/clear buttons. Clicking "Change" opens the item picker dialog. Empty state shows "Select Base Item..." placeholder. Clicking Clear removes the base item plus that slot's augment and CP recipes (the budget-dependent rows), preserving the slot's regular mods and all other slots
- **Mod slots**: Vertical stack of 0-5 slots. Empty slots show what types of mods are allowed based on the constraint solver (e.g., "Ice Magic, Knife Fighting, or Generic", "Ice Magic only", "Generic / Endurance only"). "Slot Rules" hover tooltip shows the slot's valid configurations (using slot-specific capacity — Belt 0/1), current skill counts, and remaining slot allowances
- **Augment slot**: Single augment slot (100 CP). Not shown for belts
- **Craft Points**: CP progress bar, assigned CP recipes grouped with counters (e.g., "Enhance Add Pockets To Cloth Shirt 12 CP x3"), minus button to remove one at a time. Not shown for belts (legacy Belt CP rows, if present, stay listed with remove controls and no CP budget)

**Right column** -- "What's available" (tabbed):

- **Mods tab**: Skill filter dropdown (defaults to build skills + generic + endurance), text search, "My abilities" filter (uses precomputed TSys↔Ability index to show only ability-related mods), compact mode toggle. Click a mod row to add as regular mod; "+ Aug" button to add as augment (replaces existing). Each mod shows: icon, skill badge, display name, effects, equip slot chips, tier selector, ability boost labels
- **Craft Points tab**: Available CP recipes for this slot (shamanic infusions filtered by slot compatibility; crafting enhancements filtered by slot body part via recipe name matching). Recipes disabled when insufficient CP. Crafting-enhancement recipes can be added multiple times; shamanic infusion is max 1 per slot

### Mod Distribution Enforcement

The planner enforces valid mod configurations using a constraint solver:

- Each rarity has a set of valid configurations (`RARITY_CONFIGS` in `buildPlanner.ts`, derived from `MAX_MODS_PER_SKILL` — generic mods are free filler, any one skill is capped at 3)
- As mods are added, impossible configurations are eliminated
- The constraint solver (`computeSlotConstraints`) determines: which existing skills can grow, whether generic mods can be added, whether new skills can be introduced
- Empty slot labels update dynamically (e.g., after 3 Ice Magic + 1 Generic on Legendary, remaining slot shows "Knife Fighting only" if only one config remains valid)
- "Slot Rules" tooltip shows all remaining valid configurations (including Belt's 1-slot configs)

**Belt special handling**: Belts are capped at Uncommon and use slot-specific capacity — 1 mod slot at Uncommon, 0 at Common (`getSlotModCapacity`, Rust `slot_mod_capacity`), with no CP budget and no augment slot. Belt mod eligibility is the CDN Waist-slot filter: only powers whose `Slots` include `Waist` are offered and accepted (available generic AnySkill powers such as `ArmorRepairBoost`; belt-specific `HammerBuckleHealChance` with `Unknown` skill is Waist-eligible but currently `IsUnavailable`-filtered from pickers; any skill-specific Waist power is also allowed), while unavailable/obsolete powers stay filtered by the existing availability check. The old generic-only skill-name rejection and extra-slot capacity model are gone. The Slot Rules tooltip says "any Waist-eligible power" and shows the slot-capacity valid configurations. Legacy over-capacity Belt mods stay visible and removable in the mod slot list (capacity still gates adds), and the slot badge warns red instead of green when count exceeds capacity. Legacy Belt CP rows (any cost, including zero) are rejected as new writes (`cp-recipe-on-belt`) but tolerated when preserved on save and remain listed with remove controls.

**Aggregate constraint validation**: one backend validator (`validate_preset_rows`, shared by `save_preset_full`, `import_build_preset`, and `apply_remembered_gear`) is mirrored by the thin TS validator/runtime checks (`validatePresetInput`, `newValidationErrors`, and the intent builders; the store validates before every `save_preset_full` invoke).

- **Reject (provably invalid new writes)**: unknown slot/rarity; duplicate slot items; duplicate mod rows by natural key `(slot, power_name, is_augment)`; duplicate CP rows by `(slot, recipe_id, sort_order)`; duplicate or out-of-range abilities (also unknown bars); mods on fixed-effect Racial slots; more than one augment per slot; augment on Belt; CP recipes on Belt (`cp-recipe-on-belt`, including zero-cost rows); negative CP cost; over-budget CP (augment + recipes vs slot budget); more than one shamanic infusion per slot; more than two combat skills on one slot or more than three mods of one skill, classified by CDN power skill; Belt mods on powers whose CDN slots do not include `Waist` (`belt-non-waist-mod`; unresolved legacy powers absent from the catalog still only warn).
- **Warn (game-legit / legacy oddities allowed)**: regular mod count over the slot's capacity (uses the real Belt capacity 1/0; preserves deliberately flagged picker picks whose report shape does not match the planner heuristic), unresolved legacy powers absent from the CDN catalog, a power appearing as both a regular mod and an augment, tiers absent from a known power's CDN tier map, and slot rarity above the planner cap (Belt/Racial). The backend logs warnings; they do not block the write.
- **Legacy tolerance**: `save_preset_full` compares reject issues against the stored preset row set; a write that only repairs or preserves pre-existing reject issues (for example removing a non-Waist Belt mod, removing a legacy Belt CP row, or reducing an over-budget legacy CP total) is allowed, while a new or worsened reject is refused. Issue identity includes row-level keys where rows repeat (negative CP rows key by recipe id + sort order with magnitude as amount; out-of-range abilities key by bar + position + ability id; Belt CP rows key by recipe id + sort order), and pre-existing rejects are consumed as a multiset (one stored reject per current reject) so replacing a legacy row or adding further reject occurrences is refused. CP over-budget issues record the overage (`used - budget`), not raw spend, so lowering a slot's budget (toggling crafted off, clearing masterwork, or another budget reduction) worsens the overage and is rejected even when spend is unchanged. Import has no previous state and rejects any reject-level issue; remembered-gear apply validates only the slot rows it is about to write and skips an invalid candidate with `invalid-state`.
- **Skill resolution**: mod skill classification uses a power-name→skill lookup from CDN data (backend `GameData`, frontend `powerSkills` cache hydrated via `get_tsys_power_info_batch` plus the selected slot's loaded powers as fallback), not just the selected slot's `slotPowers` list — an existing mod absent from that list no longer defaults to generic. Unresolvable legacy power names warn instead of silently counting as a combat skill.
- **Generic skill classification**: `isGenericModSkill` in TS and `is_generic_skill_name` in Rust treat None/empty/`AnySkill`/`Endurance`/`Unknown` as generic filler for slot constraints, validators, and CDN slot-power sorting. Display grouping keeps `Endurance` separate: `isGenericModDisplaySkill` excludes Endurance from the mod-browser Generic badge/filter (mod-browser items/options show an Endurance badge, and `ModBrowser` offers separate Generic Only and Endurance Only filters) and from the `BuildSummary`/`GlobalModSearch` Generic groups. `BuildSummary` groups Endurance under the preset's primary or secondary skill when it is one of them and shows it in its own group only when it is neither; `GlobalModSearch` always groups Endurance separately from Generic.
- **Tier re-derivation**: catalog adds re-derive the default tier from the current slot level at run time via `defaultTierIdForLevel` (mirroring backend `select_default_tier_key`: highest `min_level` at or below target, else lowest), while an explicit non-default tier choice is preserved. Slot rarity does not change tier selection; CDN tier ranges decide the default.
- **CP recipe clearing**: picker apply (frontend `applyEquippedGearIntent`) and remembered-gear apply clear the replaced slot's CP recipes so a lower-budget item cannot inherit over-budget recipes. Clearing a slot's base item also drops that slot's budget-dependent rows (its augment and CP recipes) while preserving regular mods and other slots.

### Base Item Selection

- **Item Picker Dialog** (large modal popup, ~90vw wide, 85vh tall):
  - **Left panel**: Full search with name text, skill filter, armor type filter, level range, effect text search (backend resolves `{TOKEN}{VALUE}` format effects before matching)
  - **Right panel** (384px): Item preview showing full ItemTooltip (icon, name, price, description, keywords, resolved effects, vendors, stack size), skill requirements, armor type badge, CP info
  - Click an item in the list to preview it, then click "Select [name]" to confirm

- **Augment classification on import**: when no imbue field is present, an augmented item carries one
  power beyond its slot's base capacity (Belt uses slot capacity 1/0). The report has no explicit
  augment position (a post-augment transmute can leave a regular mod after the augment in
  `TSysPowers`), so the augment is inferred using the game's crafted two-skill split: prefer the latest
  power whose removal leaves a balanced regular distribution across two skill pools (3/2 Legendary,
  2/2 Epic, 2/1 three-mod rarities; AnySkill and Endurance count as pools), then the latest removal
  that satisfies validator skill caps (at most two skills, at most 3 regular mods per skill), and
  finally fall back to the last power flagged `augment_uncertain` ("augment unclear", starting
  unselected for manual review); when more than one removal yields a legal split the item is
  flagged `augment_ambiguous` ("review augment") while staying selectable, and the picker's selector
  lets the user confirm the in-game tooltip's AUGMENT section. Explicitly adjusting the augment
  selector clears the selected candidate's review/unclear warning and label immediately; when the
  batch power-label lookup fails, every candidate slot shows the raw-power-name notice, scoped to
  the currently displayed slots/report so a later report whose labels load clears the notice.
  Each picker open/report seed invalidates in-flight lookups via an epoch, and completions
  recompute the currently displayed keys and power-info cache so a stale completion from a prior
  report can neither arm nor clear the notice.
  Belt/Racial rows cannot represent an augment: with no explicit imbue, an augmented Belt keeps its
  reported TSys powers as regular mods (legacy over-capacity rows stay visible/removable) and is
  flagged uncertain, while a Racial row clears all reported mods (no mod slots) and is flagged
  uncertain; an explicit Belt imbue is stripped and flagged uncertain, and Racial still clears every
  mod. An explicit imbue power wins on normal slots; any mod list that does not fit either shape is
  flagged.

### Ability Bar Planning

- Three bars: Primary (6 slots), Secondary (6 slots), Sidebar (6-12 configurable slots, default 6)
- **Skill selector**: Each primary/secondary bar has a `StyledSelect` dropdown in the bar header (full width, shows full skill names). Fake combat skills (`IsFakeCombatSkill: true`) filtered out. Changing the skill clears all abilities on that bar only after the skill update lands; a failed/blocked save or a clear skipped while the build reloads leaves the bar intact and surfaces an error
- **Per-slot assignment**: Each grid position is a fixed slot. Click any slot (filled or empty) to open the ability picker for that specific position
- **Filled slots**: Show ability icon with tooltip on hover (EntityTooltipWrapper + AbilityTooltip). Click to open picker and replace
- **Empty slots**: Dashed outline with "+" icon. Click to open picker and fill
- **Ability Picker Dialog** (modal popup, opens for a specific slot):
  - Title shows bar name + slot number + current ability name (if replacing)
  - "Clear Slot" button to empty the slot, "Clear All" to reset the bar
  - Search filter for ability names
  - Toggle: "Hide unlearned abilities" -- hides tiers above the character's current skill level (default off)
  - Toggle: "Limit tier by skill level" -- auto-selects the highest tier the character can use (default off)
  - Shows character's current skill level when available
  - Two-column grid of ability families. Families already assigned to other slots are hidden
  - **Family cards**: Clickable — whole row is the button. Icon, base name, mod boost count. Multi-tier: tier selector buttons. Single-tier: add on click
  - Picking an ability sets it at the exact slot position and closes the dialog
  - Sidebar loads abilities from primary + secondary skills (sidebar-eligible only) plus FirstAid, ArmorPatching, SurvivalInstincts

### Build Summary (Right Pane)

Persistent right pane (550px default, resizable to 900px) with tabbed effect views:

- **By Skill**: Mods grouped by skill with resolved display names, slot labels, and color-coded effects
- **Effect Totals**: Aggregated effects across all mods, sorted by magnitude, with source counts
- **By Ability**: Uses the precomputed TSys↔Ability index (single batch call, no text matching). Groups all mod effects by the abilities they affect. Shows ability name, effect count, individual effects with sources

### Cross-Referencing (TSys ↔ Ability)

Built on the precomputed backend index (see Architecture section above):

- `useBuildCrossRef.ts` composable makes one `getTsysAbilityMap()` batch call when slot powers change, caches the result
- `isAbilityRelated()` and `getAbilitiesForPower()` are pure in-memory lookups after the initial call
- ModBrowserItem shows "boosts: X, Y" labels for ability-related mods
- "My abilities" checkbox filters the mod list to only show ability-related mods
- Build Summary "By Ability" tab uses the same precomputed index
- Global mod search: when no slot selected, center panel shows cross-slot search of all assigned mods

### Crafting Points Budget

Three CP consumers tracked per slot:

- **Augments** (100 CP, max 1) -- not available on belts
- **Shamanic Infusion** (100 CP, max 1) -- fixed effects, from recipe `ResultEffects: AddItemTSysPower()`
- **Crafting Enhancements** (5-20 CP, stackable) -- from recipe `ResultEffects: CraftingEnhanceItem*()`

Budget/type gates run at entry, at intent execution time (queued rapid clicks cannot exceed the budget), in the TS write validator, and in the backend aggregate validator.

Backend `get_cp_recipes_for_slot` parses recipe `ResultEffects` to find applicable recipes. Crafting enhancements filtered by slot body part (recipe name matching: "Pants"→Legs, "Shirt"→Chest, etc.). CP recipes shown in a tab on the right column; assigned recipes displayed as grouped counters with x-multiplier on the left. Belts have 0 CP regardless of crafted/masterwork status; legacy Belt CP rows remain listed for removal, but no new Belt CP recipe can be added.

---

## Not Yet Implemented

- Build notes field (exists in DB schema, not exposed in UI)
- Drag-and-drop for mods (native HTML5 DnD has issues in Tauri webview; click-to-add used instead)
- Drag-to-reorder abilities within a bar
- Validate `tsys_profile` -- confirm selected mods are possible on the chosen item type
- Show `skill_reqs` vs character's current skill levels with pass/fail indicators
- Build sharing (export as text/image/link, import from shared format)
- Current gear comparison (compare planned vs equipped gear, generate shopping list)
- Auto-import of the currently active skills / bar and sidebar positions — report-gated: the Character
  export has no active-skill pair or per-slot bar contents, and the `LocalPlayer:` log stream is dark
  since the 10/21 client. Ability assignment stays manual.
