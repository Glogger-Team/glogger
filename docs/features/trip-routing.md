# Trip Routing

## Overview

A reusable multi-zone route planner for Project: Gorgon. Given a set of stops (zone + purpose), produces an ordered trip plan that accounts for the player's available travel methods (walking, bind recall, mushroom circle recall, TP machine).

The solver is a backend service — frontend features feed stops into it. Routing is exposed directly by the Trip Planner widget, Turn-in Planner widget, Turn-in planner tab, Inventory Consolidation, the Statehelm pickup planner, and from a selected quest's detail panel; every consumer renders steps through one shared route-step display and uses the same zone-key map and travel-config loader. `plan_work_order_trip` remains registered for compatibility but has no frontend caller; work orders route through `plan_turn_in_batch`.

## Architecture

```text
Frontend feature           Tauri command       Rust solver
(Trip Planner, Turn-in Planner, Turn-in planner tab, Consolidation, Statehelm, quest detail) → plan_trip() / plan_quest_trip() / plan_turn_in_batch() ─→ trip_router::plan_route(); plan_work_order_trip() is backend-only legacy
                                                  │
                                            zone_graph::ZoneGraph
                                            (static adjacency + BFS)
```

**Key files:**

| File | Purpose |
|------|---------|
| [src-tauri/src/zone_graph.rs](../../src-tauri/src/zone_graph.rs) | Zone connectivity graph, BFS distance matrix, sub-zone resolution, friendly name resolution |
| [src-tauri/src/trip_router.rs](../../src-tauri/src/trip_router.rs) | Route solver, travel method selection, Tauri command |
| [src-tauri/src/db/migrations.rs](../../src-tauri/src/db/migrations.rs) | v39: `game_state_teleportation` table |
| [src-tauri/src/coordinator.rs](../../src-tauri/src/coordinator.rs) | `ingest_teleportation_binds(at, …)` — parses bind locations from SkillReport books; `captured_at` recency gate drops stale replays |
| [src-tauri/src/db/game_state_commands.rs](../../src-tauri/src/db/game_state_commands.rs) | `get_teleportation_binds`, `set_mushroom_circles` commands |

## Zone Connectivity Graph

The zone adjacency graph is **hardcoded** in `zone_graph.rs` as a static edge list, verified against the live CDN `areas.json` `AdjacentAreas` lists (a live snapshot is pinned at `docs/CDN-full-examples/areas.json` and enforced by `test_live_adjacent_areas_overworld_coverage`) plus:

- <https://wiki.projectgorgon.com/wiki/Zones>
- <https://wiki.projectgorgon.com/wiki/Dungeons>
- Live `landmarks.json` portal descriptions for portal-only routes

### Overworld Zones (16 nodes, 19 edges)

```text
Anagoge Island ─── Serbule ─── Serbule Hills
                      │
                      ├── Phantom Ilmari Desert (Wake Up portal)
                      ├── Sun Vale ─── Winter Nexus (AreaPlanes) ─── Fae Realm
                      │
                      Eltibule ─── Red Wing Casino ─┬─ Rahu
                      │                             └─ Statehelm
                      │
                      Kur Mountains ─── Ilmari ─── Rahu
                      │
                      Gazluk ─── Vidaria ─── Statehelm
                      │          │
                      └── Povus ─┘
                            │
                           Rahu
```

`Red Wing Casino` connects to Rahu only during major moon phases and to Statehelm during crescent/gibbous phases (as in `OVERWORLD_EDGES`); the `Winter Nexus (AreaPlanes)` links to Sun Vale and Fae Realm are portal-derived. The live `AreaPlanes` <-> Statehelm edge is intentionally unmodeled while `AreaPlanes` doubles as the Winter Nexus proxy — bridging it would fabricate 2-hop Statehelm <-> Sun Vale/Fae Realm routes (see Known edge gaps).

The graph is defined in `OVERWORLD_EDGES` — each entry is a bidirectional `(zone_a, zone_b)` tuple using CDN area key constants (e.g., `AREA_SERBULE = "AreaSerbule"`). The live `AdjacentAreas` audit added the direct Gazluk↔Vidaria edge and corrected Phantom Ilmari to connect to Serbule (not Ilmari); the Sun Vale/AreaPlanes/Fae Realm links remain portal-derived because live `AdjacentAreas` instead lists `AreaCave2` for Fae Realm, and the live `AreaPlanes`↔Statehelm adjacency is deliberately excluded while the proxy collision below is unresolved (see Known edge gaps below).

### Sub-Zone Resolution

Dungeons and caves are mapped to their parent overworld zone via `SUBZONE_PARENTS`. When a player is in "Caves Beneath Gazluk" (`AreaGazlukCaves`), the router treats them as being in Gazluk (`AreaGazluk`).

Live `areas.json` also corrected three sub-zone parents: `AreaTomb1` ("Underneath Serbule", adjacent Serbule/Eltibule) now resolves to Serbule instead of Kur Mountains; `AreaGuildHall1` (adjacent Casino) resolves to Red Wing Casino; `AreaApartment1` resolves to Statehelm per its live landmark exit ("Return to Statehelm"), since `AdjacentAreas` is empty for instanced zones. Event/staging areas (`AreaEvent1`, `AreaStaging`, empty `AdjacentAreas`) are excluded from routing.

This means routing doesn't care about dungeon-to-dungeon paths — it only routes between the 16 overworld zones.

### Known Edge Gaps (live-data discrepancies)

- **Winter Nexus internal-area mismatch** — live `areas.json` names `AreaPlanes` "Existential Planes" (adjacent only Statehelm) and `AreaCave2` "Caves Beneath Kur Mountains", but Winter Nexus NPCs/quests (Corey the Croaker, Fazzi) load from `AreaCave2`, the Fae Realm "Nexus Portal" landmark targets Winter Nexus, and `AreaCave2` landmarks list exits to Kur, Eltibule, Sun Vale, Serbule, and a fairy/one-way connection. The graph keeps the historical `AREA_WINTER_NEXUS = "AreaPlanes"` proxy with wiki/teleport-code Sun Vale↔AreaPlanes↔Fae Realm edges. The live `AreaPlanes`↔Statehelm adjacency is intentionally omitted: adding it to this proxy would fabricate 2-hop Statehelm↔Sun Vale/Fae Realm walk routes and divert Serbule↔Statehelm through the proxy when Casino↔Statehelm is excluded. The coverage test records `AreaPlanes`→Statehelm as the known unmodeled gap; resolving whether Winter Nexus should be `AreaCave2` (and whether its hub exits are bidirectional overworld edges) is tracked in TODO.
- **Dungeon-hub portal shortcuts** — live `AreaCave2` landmarks list exits to Eltibule, Sun Vale, Serbule, and Kur, and `AreaFaeRealm1` adjacency includes `AreaCave2`; the routing model collapses dungeons to one parent zone and does not model these dungeon shortcuts as overworld edges.
- **Unstable/return portals on `AreaPlanes`** — landmarks include "Return to Serbule", "Unstable Serbule Portal", "Unstable Rahu Portal", and "Unstable Random Portal"; none are modeled, and the live `AdjacentAreas` Statehelm link is deferred with the proxy split above.
- **`AreaApartment1`** — live `AdjacentAreas` is empty; its Statehelm parent is inferred from the "Return to Statehelm" landmark exit.

### Casino Portal (Moonphase-Dependent)

The Red Wing Casino has two portal exits. Which one is active depends on the moon phase:

| Moon Phase | Portal Destination |
|-----------|-------------------|
| New Moon, Quarter Moon, Full Moon, Last Quarter | Rahu |
| Waxing Crescent, Waning Crescent, Waxing Gibbous, Waning Gibbous | Statehelm |

Both edges (Casino↔Rahu and Casino↔Statehelm) are in the static graph. Every route command filters edges by the current moon phase via `TravelConfig.casino_portal` (matched case-insensitively; anything unrecognized keeps both edges, optimistic): `"rahu"` excludes the Casino↔Statehelm edge, `"statehelm"` excludes Casino↔Rahu. The shared travel-config loader maps `get_current_moon_phase` with the same phase table as `ContextBar.vue`, and every command builds its graph through `graph_for_config`, which calls `ZoneGraph::new_excluding` when an edge must be removed before BFS runs.

### Friendly Name Resolution

Bind locations from the game use friendly names ("Red Wing Casino", "Caves Beneath Gazluk", "Dungeons Beneath Eltibule") while the graph uses CDN area keys. `ZoneGraph::resolve_friendly_name()` handles the mapping. Supported names include all overworld zones (including Phantom Ilmari Desert / `AreaDesert2`) plus common sub-zone names that appear in teleportation status reports.

Unrecognized names in `TravelConfig` are kept as-is and logged (`eprintln!`) at resolution; the solver then fails the plan with an "Unknown zone" error naming the zone rather than silently dropping the stop.

## How to Modify the Zone Graph

### Adding a new zone

1. Add a CDN key constant in `zone_graph.rs`:

   ```rust
   pub const AREA_NEW_ZONE: &str = "AreaNewZone";
   ```

2. Add edges to `OVERWORLD_EDGES`:

   ```rust
   (AREA_EXISTING_ZONE, AREA_NEW_ZONE),
   ```

3. Add a friendly name mapping in `resolve_friendly_name()`:

   ```rust
   "New Zone" | "New Zone Name" => AREA_NEW_ZONE,
   ```

4. Add a display name in `trip_router.rs` `friendly_zone_name()`:

   ```rust
   "AreaNewZone" => "New Zone",
   ```

5. Update the `test_graph_builds` assertion for the new zone count.

### Adding a new dungeon / sub-zone

Add an entry to `SUBZONE_PARENTS`:

```rust
(AREA_NEW_DUNGEON, AREA_PARENT_ZONE),
```

No edge needed — dungeons route through their parent.

### Changing an edge

Edit or remove entries in `OVERWORLD_EDGES`. All edges are bidirectional. One-way edges would require changes to `ZoneGraph::new()` (currently adds both directions).

## Travel Methods

The solver evaluates four travel methods for each zone-to-zone transition and picks the cheapest:

| Method | Cost (hops) | When available |
|--------|-------------|----------------|
| **Walk** | BFS distance (1+ hops) | Always |
| **Bind recall** | 1 | Player has a bind pad at the destination zone |
| **Mushroom circle** | 1 | Player has an attuned circle at the destination zone |
| **TP machine** | 2 | Player has a bind at Gazluk Caves + `use_tp_machine` enabled |

Selection logic is in `best_travel_method()`. Walking is only used when it's cheaper than any available teleport option.

### Teleportation Data Sources

**Bind pad locations** are auto-parsed when the player opens their Teleportation skill info page in-game — from the live JSON `Book` event or a `SkillReport_*` book file in `<game_data>/Books/`:

```text
[JSON:Book] {"Title":"Skill Info","Body":"Primary Bind Location: Red Wing Casino\nSecondary Bind Location: ..."}
```

The coordinator extracts "Primary Bind Location" and "Secondary Bind Location" on the live JSON `Book` arm (and the Books-watcher backfill mirrors it), and persists them to the `game_state_teleportation` table.

**Mushroom circle attunements** cannot be parsed from logs. They must be manually configured by the user via the `set_mushroom_circles` command. The table supports two circle slots.

**TP machine access** is inferred: if either bind location resolves to `AreaGazlukCaves` (Caves Beneath Gazluk), the player has TP machine access. The `use_tp_machine` flag in `TravelConfig` lets the user/feature toggle this.

## Solver Algorithm

1. **Resolve zones** — all stop zones and the start zone are resolved to overworld parents via `resolve_overworld()`.
2. **Group stops by zone** — stops in the same overworld zone are bucketed together.
3. **Greedy nearest-neighbor** — from the current zone, pick the unvisited zone group with the lowest effective travel cost (considering teleports). Repeat until all groups are ordered.
4. **Within-zone ordering** — stops in the same zone are sorted by execution rank: Pickup → VendorBuy → Craft → Gather → TurnIn → Deposit (from StopPurpose::rank; discriminants stay stable with Gather = 5 appended).
5. **Travel step insertion** — between zone transitions, insert the appropriate travel step(s) based on the selected method (one step for walk/recall, two steps for TP machine).

The greedy algorithm is not globally optimal (it doesn't look ahead), but for 3-8 stops across a 16-node graph it produces good-enough results.

## Tauri Commands

### `plan_trip`

Plan a multi-zone route.

```typescript
invoke('plan_trip', {
  startZone: 'AreaSerbule',         // CDN area key or friendly name
  stops: [
    { zone: 'AreaRahu', purpose: 'pickup', details: 'Get Iron Filament x20 from vault' },
    { zone: 'AreaEltibule', purpose: 'craft', details: 'Craft Iron Sword x5' },
    { zone: 'AreaRahu', purpose: 'turn_in', details: 'Turn in WO to Himhi' },
  ],
  travelConfig: {                    // optional — omit for walking-only
    primaryBind: 'Red Wing Casino',  // friendly name or CDN key
    secondaryBind: 'Caves Beneath Gazluk',
    mushroomCircle1: null,
    mushroomCircle2: null,
    useTpMachine: true,
  }
})
```

**Response:**

```typescript
{
  steps: [
    { zone: 'AreaEltibule', action: 'travel', details: 'Walk to Eltibule' },
    { zone: 'AreaEltibule', action: 'craft', details: 'Craft Iron Sword x5' },
    { zone: 'AreaCasino', action: 'travel', details: 'Walk to Red Wing Casino' },
    { zone: 'AreaRahu', action: 'travel', details: 'Walk to Rahu' },
    { zone: 'AreaRahu', action: 'pickup', details: 'Get Iron Filament x20 from vault' },
    { zone: 'AreaRahu', action: 'turn_in', details: 'Turn in WO to Himhi' },
  ],
  totalHops: 3
}
```

### `plan_work_order_trip` (legacy, backend-only)

Legacy command kept for compatibility; no frontend caller. Work orders route through `plan_turn_in_batch`.

Plan a work-order route from CDN quest data and owned inventory/storage. Each order becomes one leg: when every Collect objective is fully owned by the consolidated stock ledger, the leg emits `Pickup` stops for the vaults holding each required stack before its `TurnIn`; a partially covered order picks up the covered objectives, plans production for the rest, and claims only the units it picks up. Stock is consumed across orders, so at most one pickup is emitted per vault and required stack; an order depleted by an earlier order plans production instead of reusing that stock (`test_two_orders_sharing_a_stack_claim_it_once`). Each leg runs through `plan_route` in two phases (all pickups, then the board), so crossed pickup/turn-in zones never hand an order in before its items are collected. Wildcard-area vaults (`"Area": "*"` in `storagevaults.json`) count as carried stock and emit no Pickup stop.

### `get_quest_turn_in_statuses`

Reports turn-in readiness for resolvable ordinary quests and accepted work orders from one consolidated inventory/storage stock ledger; unknown quest keys are skipped. Each status carries the quest key, ready flag, per-objective item name/required/owned/missing counts, an unverified list for non-Collect objectives, objectives without an item identifier, and Collect objectives with no quantity, the description of the Scripted hand-in step used to resolve the turn-in NPC (`turn_in_objective`, which also stays in the unverified list), plus an optional turn-in zone. Objective names resolve internal-name first and held item names through the shared item resolver; canonical identity is compared first with a case-insensitive raw-name fallback. Only fully covered quests with a resolvable turn-in zone commit their claims, so stock is consumed across quest keys in input order and a stack shared by two ready quests is claimed once; a ready quest without a zone does not reserve stock. Unrecognised area names fall back to `AreaSerbule` in the consumers. `ready` is a material-only claim; it never asserts that non-item objectives are satisfied. This replaces the earlier stock-only readiness command, which is no longer registered.

### `plan_quest_trip`

Plans a route for a turn-in-ready ordinary quest from its quest key, start zone, owned stock and travel config, returning the same planned-route shape as the other commands. Required items still in vaults become one `Pickup` stop per vault and required stack; inventory-only items add no stop, and one `TurnIn` stop targets the quest's turn-in area after all pickups. Ordinary quests choose the Scripted "Talk to" objective matching `FavorNpc`, falling back to the last "Talk to" objective; work orders use "Deliver to". The chosen NPC resolves to its CDN area name (overworld or sub-zone), and routing maps sub-zones to their overworld parent. When no Scripted turn-in NPC resolves, the command returns a clear error and no route.

### `plan_turn_in_batch`

Plans one trip for several ordinary quests and work orders against a single shared stock ledger. `includeProduction: false` accepts only turn-in-ready items and errors if any selection is short; this backs the Turn in now mode. `includeProduction: true` emits a `Craft` or `Gather` stop for each missing objective but performs no skill or ingredient check; this backs the Add craftable and Plan everything modes, whose difference is client-side selection only (the former offers ready plus one-recipe hints, the latter every routable candidate). `includeGather: false` keeps Craft stops and turn-ins but drops Gather stops (and their summary lines). The returned `PlannedRoute.production` groups the Craft/Gather needs by action, item and station with summed quantities and the quest names that need them; every other route command returns an empty list. The UI's best-effort hint comes from `get_quest_craftable_statuses` and adds no ingredient-pickup stops. The Turn-in planner tab and Turn-in Planner widget expose the same controls, with all pickups/production planned before all turn-ins.

### `get_quest_craftable_statuses`

Best-effort hint behind the **Add craftable** mode. For each missing objective it checks one producing recipe, that recipe's skill requirement against the player's skill level, and ingredient quantities scaled to the objective's full required amount against the shared owned-stock pool, matching the production stop. Covered units are reserved first. It returns a `CraftableStatus` per quest - `craftable`, `not_routable`, `no_item_objective`, `no_recipe`, `skill_too_low` or `missing_ingredients` - so the UI can say why a row is not craftable. It does not prove a multi-step production chain; it decides which quests that scope offers, and the backend still performs no ingredient or skill check for a selected quest.

### `get_teleportation_binds`

Query the player's known bind locations.

```typescript
invoke('get_teleportation_binds', { character: 'MyChar', server: 'Dreva' })
// → { primaryBind, secondaryBind, mushroomCircle1, mushroomCircle2, lastUpdated }
```

### `set_mushroom_circles`

Manually set mushroom circle attunements (can't be auto-detected).

```typescript
invoke('set_mushroom_circles', {
  character: 'MyChar',
  server: 'Dreva',
  circle1: 'Serbule',
  circle2: 'Rahu'
})
```

## Database

### `game_state_teleportation` (migration v39)

| Column | Type | Description |
|--------|------|-------------|
| `character_name` | TEXT | PK (with server_name) |
| `server_name` | TEXT | PK (with character_name) |
| `primary_bind` | TEXT | Friendly name of primary bind location |
| `secondary_bind` | TEXT | Friendly name of secondary bind location |
| `mushroom_circle_1` | TEXT | Manually configured circle zone |
| `mushroom_circle_2` | TEXT | Manually configured circle zone |
| `last_updated` | TEXT | ISO 8601 timestamp |

Bind locations are upserted when the coordinator sees a Teleportation SkillReport. Mushroom circles are only written via the manual `set_mushroom_circles` command.

## Tests

Rust tests cover the graph and router behaviour directly; no test count is pinned here because the suites grow with each slice.

**zone_graph:** graph construction, zone count, self-distance, adjacent and multi-hop distance, sub-zone resolution, shortest path, unknown zones, symmetry, full reachability, neighbors, casino edges, friendly name resolution, live `AdjacentAreas` overworld/sub-zone coverage pinned against `docs/CDN-full-examples/areas.json`, and a regression pin that the unmodeled AreaPlanes↔Statehelm gap cannot fabricate routes through the Winter Nexus proxy.

**trip_router:** empty and single-stop routes, within-zone ordering, multi-zone routes, greedy ordering, travel-method selection and recall shortcuts, friendly name resolution in config, work-order craft/gather/turn-in stops, station hints, board fallback, unknown quest/zone errors, whole-objective pickups (single and multiple vaults, crossed orders, wildcard-area vaults), inventory-only and partial ownership, all-objective coverage and canonical/fallback item identity, unverified objectives, stock claimed once across keys and orders, Scripted turn-in NPC resolution and its unresolvable error, and specta binding freshness.

## Future Work

### Consumer integration

Batch turn-in routes (`plan_turn_in_batch`) and the Trip Planner, Turn-in Planner, Turn-in planner tab, Inventory Consolidation, Statehelm and quest-detail route panels are the consumers of this solver. `plan_work_order_trip` is a backend-only legacy command with no current frontend caller. Every active consumer shares the route-step display, zone-key map and travel-config loader. Remaining consumer work:

- **Vendor buys and craft stations** — stops beyond the current pickup/turn-in and production stops; station detection still parses description text.
- **Crafting project pickup lists** — route-order the existing pickup list output by zone.
- **Per-objective progress** — gated on exports that record progress; turn-in readiness stays material-only until then.

### Crafting Station Awareness

Routing needs to know which zones have which crafting stations to direct "craft X" stops correctly. The CDN has **no structured station field** on recipes — requirements appear only in `Description` text using two patterns:

- `"Requires a <station>"` — mostly Cooking recipes
- `"Must be near a <station>"` — Armorsmithing, Leatherworking, etc.

**Stations explicitly mentioned in CDN descriptions (11 types):**

| Station | Skills Using It |
|---------|----------------|
| Forge | Armorsmithing, Blacksmithing, Toolcrafting |
| Forge consecrated to Norala | Armorsmithing |
| Forge consecrated to Tast | Armorsmithing |
| Forge consecrated to Umrad | Armorsmithing |
| Forge or kiln | Artistry, Glassblowing |
| Stove or fire pit | Cooking, Cheesemaking, Butchering, FireMagic, IceMagic, WeatherWitching |
| Tofu press | Cheesemaking |
| Tanning rack | Leatherworking, Tanning, Tailoring, Toolcrafting |
| Cotton gin | Textiles |
| Tack bench | Saddlery |
| Blood well | Vampirism |
| Teleportation platform | Teleportation |

**Skills with implicit station requirements (not mentioned in CDN descriptions):**

| Skill | Recipes | Likely Station | Notes |
|-------|---------|---------------|-------|
| Bladesmithing | 130 | Forge | Almost certainly needs a forge |
| CandleMaking | 78 | Candle making station | Confirmed by player |
| Carpentry | 202 | Workbench? | Needs verification |
| Brewing | 52 | Brewing equipment | Needs verification |
| Alchemy | 203 | Alchemy table? | Needs verification |
| SushiPreparation | 25 | Stove/fire pit? | Needs verification |

**Implementation strategy — hybrid approach, parse what we can, hardcode the rest:**

1. **At CDN import time:** Regex-extract station from recipe descriptions. Two patterns cover all cases:
   - `/[Rr]equires a ([^.)]+)/`
   - `/[Mm]ust be near a ([^.)]+)/`
   Store as a `station_required` field on the recipe record.

2. **Fallback skill→station table:** Small static map for skills where CDN descriptions are silent. Maintained manually, rarely changes.

3. **Zone→station lookup:** Which zones have which stations. This is a small static table — most zones have stoves, but specialized stations (consecrated forges, blood wells, tofu presses) are in specific locations. Needs to be manually curated from wiki/player knowledge.

### Edge Cost Weighting

Currently all zone transitions cost 1 hop. Some transitions are much longer in-game (Gazluk → Povus is a long run vs Serbule → Serbule Hills which is short). The solver structure supports weighted costs but they all default to 1.

### ~~Moonphase-Filtered Casino Edge~~ (Implemented)

The `casino_portal` field in `TravelConfig` controls which Casino edge is active. When set to `"rahu"`, the Casino↔Statehelm edge is excluded from the graph (and vice versa). The shared travel-config loader reads the current moon phase through `get_current_moon_phase` and maps it with the same phase table as `ContextBar.vue`; it also keeps the saved TP-machine setting. `plan_trip`, work-order trips, quest trips and batch turn-in trips all build their graph through `graph_for_config` before BFS runs, so the inactive edge is removed in every planner.

### Within-Zone Routing

Currently the solver treats a zone as a single point — "you're in Serbule, do these 4 things." If full map coordinate data becomes available in the future, we could order within-zone stops by NPC-to-NPC proximity. Not worth modeling until we have map data.

### Mushroom Circle Auto-Detection

Circle attunements can't currently be parsed from logs. If a parseable source is found in the future, the coordinator can auto-populate the `mushroom_circle_*` fields. Until then, users configure circles manually via `set_mushroom_circles`.

### Other Travel Methods Not Yet Modeled

- **Gazluk one-way teleport to Fae Realm** — niche, most players don't use it.
- **Skill-based teleports** (Druid grove recall, etc.) — too niche for the general solver.
- **NPC transport** (boatman in Serbule to Sun Vale/Anagoge) — already modeled as normal edges in the zone graph, so they work automatically.
