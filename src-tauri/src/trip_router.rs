//! Trip routing solver for multi-zone travel planning.
//!
//! Given a set of stops (zone + purpose), produces an ordered trip plan.
//! Phase 1: walking only (zone graph BFS). Phase 2 will add teleportation.
//!
//! Multiple features feed stops into the solver: work order fulfillment,
//! crafting project pickup lists, delivery quests, inventory consolidation.

use crate::cdn_commands::GameDataState;
use crate::game_data::GameData;
use crate::zone_graph::ZoneGraph;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use tauri::State;

// ── Input types ─────────────────────────────────────────────────────────────

/// A stop the player needs to make during a trip.
#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct RouteStop {
    /// Area CDN key (e.g. "AreaSerbule") or sub-zone key.
    pub zone: String,
    /// What the player needs to do here.
    pub purpose: StopPurpose,
    /// Human-readable description (e.g. "Pick up Iron Filament x20 from vault").
    pub details: String,
}

/// The type of action at a stop, used for within-zone ordering (see `rank`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum StopPurpose {
    /// Pick up items from storage vault — do first.
    Pickup = 0,
    /// Buy items from an NPC vendor.
    VendorBuy = 1,
    /// Craft items at a station.
    Craft = 2,
    /// Turn in items to an NPC (work order, quest).
    TurnIn = 3,
    /// Deposit items into storage vault — do last.
    Deposit = 4,
    /// Gather items from the world (forage, harvest) — like Craft, before TurnIn.
    ///
    /// Appended after Deposit (not sorted between Craft and TurnIn) so adding
    /// it renumbers nothing: execution order comes from `rank`, never from
    /// declaration or discriminant order.
    Gather = 5,
}

impl StopPurpose {
    /// Within-zone execution order: pickup → vendor → craft → gather →
    /// turn-in → deposit. Separate from the discriminant order so a new
    /// variant never renumbers (and thereby never fake-removes) an existing
    /// one in doc-orphan scans.
    fn rank(self) -> u8 {
        match self {
            StopPurpose::Pickup => 0,
            StopPurpose::VendorBuy => 1,
            StopPurpose::Craft => 2,
            StopPurpose::Gather => 3,
            StopPurpose::TurnIn => 4,
            StopPurpose::Deposit => 5,
        }
    }
}

/// Configuration for available travel methods.
#[derive(Debug, Clone, Default, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TravelConfig {
    /// Primary bind pad location (friendly name, e.g. "Red Wing Casino").
    pub primary_bind: Option<String>,
    /// Secondary bind pad location (unlocked later in game).
    pub secondary_bind: Option<String>,
    /// First mushroom circle attunement (zone name or CDN key).
    pub mushroom_circle_1: Option<String>,
    /// Second mushroom circle attunement (unlocked later in game).
    pub mushroom_circle_2: Option<String>,
    /// Whether to consider TP machine shortcuts (requires a bind at Gazluk Caves).
    pub use_tp_machine: bool,
    /// Current casino portal destination: "rahu" or "statehelm".
    /// When set, the solver only uses the matching Casino edge.
    /// When absent, both edges are available (optimistic).
    pub casino_portal: Option<String>,
}

// ── Output types ────────────────────────────────────────────────────────────

/// A grouped production need summarized from a batch plan's Craft/Gather stops.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProductionLine {
    /// `Craft` or `Gather`.
    pub action: RouteAction,
    pub item_name: String,
    /// Summed units across every objective that needs this item.
    pub quantity: u32,
    /// Crafting station, when a Craft line knows one.
    pub station: Option<String>,
    /// Quest names that need this line, deduped in first-seen order.
    pub quests: Vec<String>,
}

/// A planned trip with ordered steps.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct PlannedRoute {
    pub steps: Vec<RouteStep>,
    pub total_hops: u32,
    /// Production needs behind the Craft/Gather stops. Populated by the
    /// turn-in batch planner only; every other route command returns empty.
    #[serde(default)]
    pub production: Vec<ProductionLine>,
}

/// A single step in a planned route.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct RouteStep {
    /// Overworld zone CDN key.
    pub zone: String,
    /// What to do at this step.
    pub action: RouteAction,
    /// Human-readable description.
    pub details: String,
}

/// The action type for a route step.
#[derive(Debug, Clone, Serialize, PartialEq, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum RouteAction {
    /// Travel to a zone (walking).
    Travel,
    /// Pick up items from vault.
    Pickup,
    /// Buy from vendor.
    VendorBuy,
    /// Craft items.
    Craft,
    /// Gather items from the world.
    Gather,
    /// Turn in items.
    TurnIn,
    /// Deposit items.
    Deposit,
}

// ── Travel method resolution ─────────────────────────────────────────────────

/// How to get from one zone to another.
#[derive(Debug, Clone)]
enum TravelMethod {
    /// Walk through the zone graph (may be multiple hops).
    Walk { hops: u32 },
    /// Use primary or secondary bind recall (instant, 1 effective hop).
    BindRecall { bind_name: String },
    /// Use mushroom circle recall (instant, 1 effective hop).
    MushroomRecall { circle_name: String },
    /// Use the TP machine: recall to Gazluk Caves, then TP out (2 effective hops).
    TpMachine,
}

impl TravelMethod {
    fn cost(&self) -> u32 {
        match self {
            TravelMethod::Walk { hops } => *hops,
            TravelMethod::BindRecall { .. } => 1,
            TravelMethod::MushroomRecall { .. } => 1,
            TravelMethod::TpMachine => 2,
        }
    }
}

/// The TP machine zone — "Caves Beneath Gazluk".
const TP_MACHINE_ZONE: &str = "AreaGazlukCaves";

/// Find the best travel method from `from` to `to` given the config.
fn best_travel_method(
    graph: &ZoneGraph,
    from: &str,
    to: &str,
    config: &TravelConfig,
) -> TravelMethod {
    let walk_dist = graph.distance(from, to).unwrap_or(u32::MAX);
    let mut best = TravelMethod::Walk { hops: walk_dist };

    // Check bind recalls — if a bind is in the destination zone, cost is 1.
    let to_resolved = graph.resolve_overworld(to).unwrap_or(to);
    for bind in [&config.primary_bind, &config.secondary_bind]
        .iter()
        .copied()
        .flatten()
    {
        if let Some(bind_zone) = graph.resolve_overworld(bind)
            && bind_zone == to_resolved
            && best.cost() > 1
        {
            best = TravelMethod::BindRecall {
                bind_name: bind.clone(),
            };
        }
    }

    // Check mushroom circles.
    for circle in [&config.mushroom_circle_1, &config.mushroom_circle_2]
        .iter()
        .copied()
        .flatten()
    {
        if let Some(circle_zone) = graph.resolve_overworld(circle)
            && circle_zone == to_resolved
            && best.cost() > 1
        {
            best = TravelMethod::MushroomRecall {
                circle_name: circle.clone(),
            };
        }
    }

    // Check TP machine — if the player has a bind at Gazluk Caves, any zone
    // is reachable in 2 hops (recall to caves + teleport out).
    if config.use_tp_machine && best.cost() > 2 {
        let has_tp_bind = [&config.primary_bind, &config.secondary_bind]
            .iter()
            .copied()
            .flatten()
            .any(|b| {
                graph
                    .resolve_overworld(b)
                    .map(|z| z == graph.resolve_overworld(TP_MACHINE_ZONE).unwrap_or(""))
                    .unwrap_or(false)
            });
        if has_tp_bind {
            best = TravelMethod::TpMachine;
        }
    }

    best
}

// ── Solver ───────────────────────────────────────────────────────────────────

/// Plan a route through the given stops, starting from `start_zone`.
///
/// Algorithm:
/// 1. Resolve all stop zones to overworld parents.
/// 2. Group stops by resolved zone.
/// 3. Greedy nearest-neighbor ordering using effective distance (considers recalls/TP).
///    Unreachable groups fail the plan with an error (never silently dropped).
/// 4. Within a zone, order stops by purpose (pickup → vendor → craft → gather → turn-in → deposit).
/// 5. Insert travel steps between zone transitions, picking the best method.
///    Unreachable legs fail the plan before any hop is counted.
pub fn plan_route(
    graph: &ZoneGraph,
    start_zone: &str,
    stops: &[RouteStop],
    travel_config: &TravelConfig,
) -> Result<PlannedRoute, String> {
    if stops.is_empty() {
        return Ok(PlannedRoute {
            steps: Vec::new(),
            total_hops: 0,
            production: Vec::new(),
        });
    }

    // Resolve start zone.
    let start_resolved = graph
        .resolve_overworld(start_zone)
        .ok_or_else(|| format!("Unknown start zone: {}", start_zone))?;

    // Group stops by resolved overworld zone.
    let mut zone_groups: Vec<(String, Vec<&RouteStop>)> = Vec::new();
    let mut zone_group_map: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();

    for stop in stops {
        let resolved = graph
            .resolve_overworld(&stop.zone)
            .ok_or_else(|| format!("Unknown zone in stop: {}", stop.zone))?;
        let resolved_str = resolved.to_string();

        if let Some(&idx) = zone_group_map.get(&resolved_str) {
            zone_groups[idx].1.push(stop);
        } else {
            let idx = zone_groups.len();
            zone_group_map.insert(resolved_str.clone(), idx);
            zone_groups.push((resolved_str, vec![stop]));
        }
    }

    // Greedy nearest-neighbor ordering using effective distance.
    let mut ordered_zones: Vec<(String, Vec<&RouteStop>)> = Vec::with_capacity(zone_groups.len());
    let mut remaining: Vec<bool> = vec![true; zone_groups.len()];
    let mut current_zone = start_resolved.to_string();

    for _ in 0..zone_groups.len() {
        let mut best_idx = None;
        let mut best_cost = u32::MAX;

        for (i, (zone, _)) in zone_groups.iter().enumerate() {
            if !remaining[i] {
                continue;
            }
            let method = best_travel_method(graph, &current_zone, zone, travel_config);
            let cost = method.cost();
            // Walk legs to unreachable zones report u32::MAX; those must not
            // win the greedy pick (and must not silently satisfy the loop).
            // Reachable legs always cost < MAX (walk hops, 1-hop recalls,
            // 2-hop TP), so `<` plus the reachability gate below keeps prior
            // behavior for all reachable graphs.
            if cost < best_cost && cost != u32::MAX {
                best_cost = cost;
                best_idx = Some(i);
            }
        }

        match best_idx {
            Some(idx) => {
                remaining[idx] = false;
                current_zone = zone_groups[idx].0.clone();
                ordered_zones.push(zone_groups[idx].clone());
            }
            // No remaining group is reachable from the current zone: stop so
            // the length check below reports which zone stranded the route
            // instead of silently returning a partial plan.
            None => break,
        }
    }

    if ordered_zones.len() != zone_groups.len() {
        let missing: Vec<&str> = zone_groups
            .iter()
            .enumerate()
            .filter(|(i, _)| remaining[*i])
            .map(|(_, (zone, _))| zone.as_str())
            .collect();
        return Err(format!(
            "No route to zone group(s): {} ({} of {} groups ordered)",
            missing.join(", "),
            ordered_zones.len(),
            zone_groups.len()
        ));
    }

    // Build the step list.
    let mut steps = Vec::new();
    let mut total_hops: u32 = 0;
    let mut current = start_resolved.to_string();

    for (zone, mut zone_stops) in ordered_zones {
        // Insert travel steps if we need to move zones.
        if zone != current {
            let method = best_travel_method(graph, &current, &zone, travel_config);
            // Reachability gate first: an unreachable leg must fail the
            // plan rather than add u32::MAX to the hop total and emit a
            // truncated step list. Recall/TP methods are reachable by
            // construction (they only win when their bind resolves); Walk
            // legs prove reachability via shortest_path below.
            let cost = method.cost();
            if cost == u32::MAX {
                return Err(format!(
                    "No route from {} to {}",
                    friendly_zone_name(&current),
                    friendly_zone_name(&zone)
                ));
            }

            match method {
                TravelMethod::Walk { hops } => {
                    let Some(path) = graph.shortest_path(&current, &zone) else {
                        return Err(format!(
                            "No route from {} to {}",
                            friendly_zone_name(&current),
                            friendly_zone_name(&zone)
                        ));
                    };
                    total_hops += hops;
                    for &hop_zone in &path[1..] {
                        steps.push(RouteStep {
                            zone: hop_zone.to_string(),
                            action: RouteAction::Travel,
                            details: format!("Walk to {}", friendly_zone_name(hop_zone)),
                        });
                    }
                }
                TravelMethod::BindRecall { ref bind_name } => {
                    total_hops += cost;
                    steps.push(RouteStep {
                        zone: zone.clone(),
                        action: RouteAction::Travel,
                        details: format!(
                            "Bind recall to {} ({})",
                            friendly_zone_name(&zone),
                            bind_name
                        ),
                    });
                }
                TravelMethod::MushroomRecall { ref circle_name } => {
                    total_hops += cost;
                    steps.push(RouteStep {
                        zone: zone.clone(),
                        action: RouteAction::Travel,
                        details: format!(
                            "Mushroom circle recall to {} ({})",
                            friendly_zone_name(&zone),
                            circle_name
                        ),
                    });
                }
                TravelMethod::TpMachine => {
                    total_hops += cost;
                    steps.push(RouteStep {
                        zone: "AreaGazlukCaves".to_string(),
                        action: RouteAction::Travel,
                        details: "Bind recall to Caves Beneath Gazluk (TP Machine)".to_string(),
                    });
                    steps.push(RouteStep {
                        zone: zone.clone(),
                        action: RouteAction::Travel,
                        details: format!("Teleport machine to {}", friendly_zone_name(&zone)),
                    });
                }
            }
            current = zone.clone();
        }

        // Sort stops within zone by purpose.
        // Within-zone execution order comes from StopPurpose::rank, not from
        // declaration order (Gather is appended after Deposit).
        zone_stops.sort_by_key(|s| s.purpose.rank());

        // Add action steps.
        for stop in zone_stops {
            steps.push(RouteStep {
                zone: zone.clone(),
                action: purpose_to_action(stop.purpose),
                details: stop.details.clone(),
            });
        }
    }

    Ok(PlannedRoute {
        steps,
        total_hops,
        production: Vec::new(),
    })
}

/// One work order's stops: its owned-objective pickups, then its turn-in.
/// Keeping legs separate lets crossed orders revisit a town instead of
/// grouping every turn-in into a single zone visit.
struct WorkOrderLeg {
    pickups: Vec<RouteStop>,
    turn_in: RouteStop,
}

/// Split builder output into per-order legs. Each order emits exactly one
/// TurnIn after its own stops, so that marker is an unambiguous boundary.
fn split_work_order_legs(stops: Vec<RouteStop>) -> Vec<WorkOrderLeg> {
    let mut legs = Vec::new();
    let mut pickups = Vec::new();
    for stop in stops {
        if stop.purpose == StopPurpose::TurnIn {
            legs.push(WorkOrderLeg {
                pickups: std::mem::take(&mut pickups),
                turn_in: stop,
            });
        } else {
            pickups.push(stop);
        }
    }
    legs
}

/// Plan each work-order leg as its own mini-trip: collect that order's items
/// before travelling to its board. The generic solver is unchanged; a leg may
/// revisit a zone, which is the only way crossed pickup/turn-in zones can both
/// be honoured.
fn plan_work_order_route(
    graph: &ZoneGraph,
    start_zone: &str,
    legs: Vec<WorkOrderLeg>,
    travel_config: &TravelConfig,
) -> Result<PlannedRoute, String> {
    let mut current = graph
        .resolve_overworld(start_zone)
        .ok_or_else(|| format!("Unknown start zone: {}", start_zone))?
        .to_string();
    let mut steps = Vec::new();
    let mut total_hops = 0;
    for leg in legs {
        // Two phases per order: every vault pickup first, then the board.
        // Grouping the turn-in with a same-zone pickup would hand the order in
        // while another vault's items are still uncollected.
        for phase in [leg.pickups, vec![leg.turn_in]] {
            if phase.is_empty() {
                continue;
            }
            let route = plan_route(graph, &current, &phase, travel_config)?;
            if let Some(last) = route.steps.last() {
                current = graph
                    .resolve_overworld(&last.zone)
                    .map(str::to_string)
                    .unwrap_or_else(|| last.zone.clone());
            }
            steps.extend(route.steps);
            total_hops += route.total_hops;
        }
    }
    Ok(PlannedRoute {
        steps,
        total_hops,
        production: Vec::new(),
    })
}

fn purpose_to_action(purpose: StopPurpose) -> RouteAction {
    match purpose {
        StopPurpose::Pickup => RouteAction::Pickup,
        StopPurpose::VendorBuy => RouteAction::VendorBuy,
        StopPurpose::Craft => RouteAction::Craft,
        StopPurpose::Gather => RouteAction::Gather,
        StopPurpose::TurnIn => RouteAction::TurnIn,
        StopPurpose::Deposit => RouteAction::Deposit,
    }
}

/// Best-effort friendly name for a zone CDN key.
/// Falls back to the CDN key itself if we don't have a mapping.
fn friendly_zone_name(zone: &str) -> &str {
    match zone {
        "AreaNewbieIsland" => "Anagoge Island",
        "AreaSerbule" => "Serbule",
        "AreaSerbule2" => "Serbule Hills",
        "AreaEltibule" => "Eltibule",
        "AreaSunVale" => "Sun Vale",
        "AreaKurMountains" => "Kur Mountains",
        "AreaCasino" => "Red Wing Casino",
        "AreaDesert1" => "Ilmari",
        "AreaDesert2" => "Phantom Ilmari Desert",
        "AreaRahu" => "Rahu",
        "AreaGazluk" => "Gazluk",
        "AreaFaeRealm1" => "Fae Realm",
        "AreaPovus" => "Povus",
        "AreaVidaria" => "Vidaria",
        "AreaStatehelm" => "Statehelm",
        "AreaCave2" => "Winter Nexus",
        "AreaPlanes" => "Existential Planes",
        other => other,
    }
}

// ── Tauri command ────────────────────────────────────────────────────────────

/// Plan a multi-zone trip given a set of stops.
///
/// Returns an ordered list of steps (travel + actions) starting from
/// `start_zone`. The solver uses greedy nearest-neighbor for zone ordering
/// and sorts within-zone stops by purpose priority.
///
/// Bind locations in `travel_config` can be either CDN area keys or
/// friendly names (e.g. "Red Wing Casino") — they're resolved automatically.
#[tauri::command]
pub fn plan_trip(
    start_zone: String,
    stops: Vec<RouteStop>,
    travel_config: Option<TravelConfig>,
) -> Result<PlannedRoute, String> {
    let config = travel_config.unwrap_or_default();

    // Build graph with the correct casino edge based on current moon phase.
    let graph = graph_for_config(&config);

    let config = resolve_travel_config(&graph, config);
    plan_route(&graph, &start_zone, &stops, &config)
}

/// Resolve friendly names in travel config to CDN area keys.
///
/// Unrecognized names are kept as-is (the solver later reports an "Unknown
/// zone" error naming the zone). Keeping the original preserves the user's
/// input for that error; an `eprintln!` is emitted here so the unresolved
/// name is visible in logs at the point of resolution rather than silently
/// passing through.
fn resolve_travel_config(graph: &ZoneGraph, mut config: TravelConfig) -> TravelConfig {
    let resolve = |name: &Option<String>| -> Option<String> {
        name.as_ref().map(|n| {
            graph
                .resolve_friendly_name(n)
                .map(|k| k.to_string())
                .unwrap_or_else(|| {
                    // Only log when it is not already a known CDN key — unknown
                    // keys fail loudly in plan_route; typos deserve a trace.
                    if graph.resolve_overworld(n).is_none() {
                        eprintln!("[trip_router] unresolved friendly zone name kept as-is: {n}");
                    }
                    n.clone()
                })
        })
    };
    config.primary_bind = resolve(&config.primary_bind);
    config.secondary_bind = resolve(&config.secondary_bind);
    config.mushroom_circle_1 = resolve(&config.mushroom_circle_1);
    config.mushroom_circle_2 = resolve(&config.mushroom_circle_2);
    config
}

// ── Work order trip planning ─────────────────────────────────────────────────

/// One work order to route: quest key + quantity.
///
/// Keys come from `get_work_orders_from_snapshot` (active keys) or the
/// uncompleted-work-orders backlog (`WorkOrderTodo` rows carry both fields).
/// Quantities are the quest's total Collect counts — no remaining-count data
/// exists, so partial progress is not modeled. A zero quantity falls back to
/// the quest's Collect objective number during stop construction.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkOrderTripItem {
    pub quest_key: String,
    pub quantity: u32,
}

/// One owned stack as reported by game state. `item_name` is the display name
/// carried by inventory/storage rows; `vault_key` is `None` for carried stacks
/// and the `game_state_storage.vault_key` for stored stacks.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OwnedItemStock {
    pub item_name: String,
    pub quantity: u32,
    pub vault_key: Option<String>,
}

/// A vault pickup needed to finish a quest objective. Quantities are capped at
/// the objective total — no remaining-count data exists in any game export.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct QuestPickup {
    pub vault_key: String,
    /// Overworld CDN area key from `storagevaults.json` (falls back to the
    /// vault key so an unmapped vault fails the route loudly, not silently).
    pub zone: String,
    pub vault_name: String,
    pub quantity: u32,
}

/// A quest whose item objectives are covered by owned stock.
///
/// The first two summary fields describe the first item objective; the full
/// per-objective breakdown (and everything that could not be verified) lives
/// in `objectives` / `unverified`.
#[allow(dead_code)] // retained contract payload; no command returns it after v2
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CoveredQuest {
    pub quest_key: String,
    /// Display name of the first item objective.
    pub item_name: String,
    /// Required count of the first item objective.
    pub required: u32,
    /// Units of the first objective already in inventory (no Pickup needed).
    pub in_inventory: u32,
    pub pickups: Vec<QuestPickup>,
    pub objectives: Vec<QuestObjectiveStatus>,
    /// Non-item objectives, objectives without an item identifier, and Collect objectives with no quantity.
    pub unverified: Vec<String>,
}

/// Material coverage for one Collect objective.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct QuestObjectiveStatus {
    /// Resolved CDN display name, or the raw objective name when unresolvable.
    pub item_name: String,
    pub required: u32,
    /// Units owned across inventory and storage by this quest.
    pub owned: u32,
    pub missing: u32,
}

/// Material-only readiness for one quest. `ready` says every item objective is
/// covered; it makes no claim about the objectives listed in `unverified`.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct QuestTurnInStatus {
    pub quest_key: String,
    pub ready: bool,
    pub objectives: Vec<QuestObjectiveStatus>,
    /// Objectives glogger cannot verify (non-item, no item identifier, or no quantity).
    pub unverified: Vec<String>,
    /// Description of the Scripted hand-in step used to resolve the turn-in
    /// NPC. It also appears in `unverified`; the planner list excludes it.
    pub turn_in_objective: Option<String>,
    /// CDN area key (overworld or sub-zone) of the turn-in NPC, when resolvable.
    pub turn_in_zone: Option<String>,
}

/// Why a quest's missing item objectives are (or are not) covered by one known
/// recipe. Only `Craftable` means the one-recipe hint passed; the other values
/// say what blocked it so the UI can explain instead of just dimming a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum CraftableStatus {
    Craftable,
    NotRoutable,
    NoItemObjective,
    NoRecipe,
    SkillTooLow,
    MissingIngredients,
}

/// Turn-in board NPC display name → overworld CDN area key.
///
/// Every `WorkOrder`-keyword quest delivers to one of nine fixed boards
/// (verified against `docs/CDN-full-examples/quests.json`). The primary
/// turn-in lookup is the CDN (`NpcInfo.area_name` via `GameData::resolve_npc`);
/// this table is the fallback for boards whose NPC is absent from the CDN
/// snapshot (Ogamboe had no entry in the November 2026 sample).
static BOARD_TURNIN_ZONES: &[(&str, &str)] = &[
    ("Irkima", "AreaCasino"),
    ("Sheyna", "AreaRahu"),
    ("Fitz the Boatman", "AreaSerbule"),
    ("Ogamboe", "AreaFaeRealm1"),
    ("Thimble Pete", "AreaEltibule"),
    ("Viedesi", "AreaSunVale"),
    ("Gremix", "AreaDesert1"),
    ("Laura Neth", "AreaKurMountains"),
    ("Korbok", "AreaVidaria"),
];

/// Station requirement patterns from `docs/features/trip-routing.md`:
/// `"Requires a <station>"` (mostly Cooking) and `"Must be near a <station>"`
/// (Armorsmithing, Leatherworking, …). Single `[^.)]+` captures, no nested
/// quantifiers — no catastrophic-backtracking shape.
static STATION_REQUIRES_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[Rr]equires a ([^.)]+)").unwrap());
static STATION_NEAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[Mm]ust be near a ([^.)]+)").unwrap());

/// Extract the crafting-station requirement from a recipe description, if the
/// recipe states one. Trailing prose is trimmed at the first comma (`tanning
/// rack, for some reason` in the live CDN) — no real station name contains one.
fn station_from_description(desc: &str) -> Option<String> {
    STATION_REQUIRES_RE
        .captures(desc)
        .or_else(|| STATION_NEAR_RE.captures(desc))
        .and_then(|caps| caps.get(1))
        .map(|m| {
            m.as_str()
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
}
/// A Scripted objective naming an NPC to visit: the full `Description`
/// (reported verbatim to the UI) and the NPC it names.
#[derive(Debug, Clone)]
struct ScriptedTarget {
    description: String,
    npc: String,
}

fn scripted_targets(raw: &serde_json::Value, prefix: &str) -> Vec<ScriptedTarget> {
    let Some(objectives) = raw.get("Objectives").and_then(|o| o.as_array()) else {
        return Vec::new();
    };
    objectives
        .iter()
        .filter_map(|objective| {
            if objective.get("Type").and_then(|t| t.as_str()) != Some("Scripted") {
                return None;
            }
            let desc = objective.get("Description").and_then(|d| d.as_str())?;
            let head = desc.get(..prefix.len())?;
            if !head.eq_ignore_ascii_case(prefix) {
                return None;
            }
            let npc = desc[prefix.len()..].trim();
            if npc.is_empty() {
                None
            } else {
                Some(ScriptedTarget {
                    description: desc.to_string(),
                    npc: npc.to_string(),
                })
            }
        })
        .collect()
}

fn npc_name_key(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or(name);
    name.strip_prefix("NPC_")
        .unwrap_or(name)
        .replace('_', " ")
        .to_ascii_lowercase()
}

/// Work orders name their board with `Deliver to <NPC>`. Mirrors
/// `parseWorkOrderBoard` in `src/utils/questDisplay.ts` — the two must agree on
/// which objective carries the NPC.
fn deliver_to_target(raw: &serde_json::Value) -> Option<ScriptedTarget> {
    scripted_targets(raw, "deliver to ").into_iter().next()
}

/// Ordinary quests name their turn-in NPC with `Talk to <NPC>`; the favor NPC
/// wins over the last scripted visit.
fn talk_to_target(raw: &serde_json::Value) -> Option<ScriptedTarget> {
    let candidates = scripted_targets(raw, "talk to ");
    let favor = raw
        .get("FavorNpc")
        .and_then(|f| f.as_str())
        .map(npc_name_key);
    candidates
        .iter()
        .find(|target| favor.as_deref() == Some(npc_name_key(&target.npc).as_str()))
        .cloned()
        .or_else(|| candidates.last().cloned())
}

fn deliver_to_npc(raw: &serde_json::Value) -> Option<String> {
    deliver_to_target(raw).map(|target| target.npc)
}

fn talk_to_npc(raw: &serde_json::Value) -> Option<String> {
    talk_to_target(raw).map(|target| target.npc)
}

/// The Scripted hand-in step: the same objective that resolves the turn-in NPC.
/// Work orders deliver; ordinary quests talk, falling back to deliver.
fn turn_in_target(raw: &serde_json::Value) -> Option<ScriptedTarget> {
    if raw.get("WorkOrderSkill").is_some() {
        deliver_to_target(raw)
    } else {
        talk_to_target(raw).or_else(|| deliver_to_target(raw))
    }
}

/// One item objective from a quest's CDN JSON.
#[derive(Debug, Clone)]
struct CollectObjective {
    item_name: Option<String>,
    description: Option<String>,
    required: u32,
}

/// Split a quest's objectives into item objectives and the ones glogger cannot
/// verify. Non-item objectives and Collect objectives without an item
/// identifier are reported verbatim (description when the CDN supplies one);
/// neither is ever counted as covered.
fn parse_objectives(raw: &serde_json::Value) -> (Vec<CollectObjective>, Vec<String>) {
    let mut collect = Vec::new();
    let mut unverified = Vec::new();
    let Some(objectives) = raw.get("Objectives").and_then(|o| o.as_array()) else {
        return (collect, unverified);
    };
    for objective in objectives {
        let description = objective
            .get("Description")
            .and_then(|d| d.as_str())
            .filter(|d| !d.trim().is_empty())
            .map(str::to_string);
        if objective.get("Type").and_then(|t| t.as_str()) != Some("Collect") {
            unverified.push(description.unwrap_or_else(|| "Non-item objective".to_string()));
            continue;
        }
        let item_name = objective
            .get("ItemName")
            .and_then(|n| n.as_str())
            .filter(|n| !n.trim().is_empty())
            .map(str::to_string);
        if item_name.is_none() {
            unverified.push(
                description.unwrap_or_else(|| "Collect objective without ItemName".to_string()),
            );
            continue;
        }
        let required = objective
            .get("Number")
            .and_then(|n| n.as_u64())
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0);
        collect.push(CollectObjective {
            item_name,
            description,
            required,
        });
    }
    (collect, unverified)
}

/// One owned stack available for correlation. Quantities shrink as earlier
/// quests/objectives claim units, so a shared stack is never counted twice.
#[derive(Debug, Clone)]
struct StockStack {
    raw_name: String,
    item_id: Option<u32>,
    remaining: u32,
    vault_key: Option<String>,
}

fn stock_pool(game_data: &GameData, owned_stock: &[OwnedItemStock]) -> Vec<StockStack> {
    owned_stock
        .iter()
        .filter(|stock| stock.quantity > 0)
        .map(|stock| StockStack {
            raw_name: stock.item_name.clone(),
            item_id: game_data.resolve_item(&stock.item_name).map(|item| item.id),
            remaining: stock.quantity,
            vault_key: stock.vault_key.clone(),
        })
        .collect()
}

/// An objective item, resolved through the same entry point as owned stock.
#[derive(Debug, Clone)]
struct ObjectiveItem {
    raw_name: String,
    item_id: Option<u32>,
    display_name: String,
}

fn resolve_objective_item(game_data: &GameData, raw_name: &str) -> ObjectiveItem {
    let item = game_data
        .item_by_internal_name(raw_name)
        .or_else(|| game_data.resolve_item(raw_name));
    ObjectiveItem {
        raw_name: raw_name.to_string(),
        item_id: item.map(|item| item.id),
        display_name: item
            .map(|item| item.name.clone())
            .unwrap_or_else(|| raw_name.to_string()),
    }
}

/// Compare canonical item ids first; only unresolvable names fall back to the
/// raw strings. The fallback is case-insensitive exact equality, never fuzzy.
fn same_item(objective: &ObjectiveItem, stock: &StockStack) -> bool {
    match (objective.item_id, stock.item_id) {
        (Some(item_id), Some(stock_id)) => item_id == stock_id,
        _ => objective.raw_name.eq_ignore_ascii_case(&stock.raw_name),
    }
}

/// Coverage of one Collect objective, including the vaults it drew from.
struct ObjectiveCoverage {
    item: ObjectiveItem,
    status: QuestObjectiveStatus,
    #[allow(dead_code)] // consumed only by the single-quest summary helper
    in_inventory: u32,
    pickups: Vec<QuestPickup>,
    /// Pool positions and quantities claimed for this objective, so a partial
    /// plan can return units for objectives that will be produced instead.
    claims: Vec<(usize, u32)>,
}

/// Claim units for one objective from a shared pool. Pickup quantities are
/// capped at the objective total so a surplus stack never suggests excess
/// travel; one vault produces at most one Pickup per objective.
fn cover_objective(
    game_data: &GameData,
    item: ObjectiveItem,
    required: u32,
    pool: &mut [StockStack],
) -> ObjectiveCoverage {
    let mut owned = 0;
    let mut in_inventory = 0;
    let mut pickups: Vec<QuestPickup> = Vec::new();
    let mut claims: Vec<(usize, u32)> = Vec::new();
    for (stack_index, stack) in pool.iter_mut().enumerate() {
        if owned >= required || stack.remaining == 0 || !same_item(&item, stack) {
            continue;
        }
        let qty = stack.remaining.min(required - owned);
        stack.remaining -= qty;
        claims.push((stack_index, qty));
        owned += qty;
        match stack.vault_key.as_deref() {
            None => in_inventory += qty,
            Some(vault_key) => {
                let vault = game_data.storage_vaults.get(vault_key);
                // CDN wildcard-area vaults (BoxOfSpace, CouncilVault, …) have
                // no routable zone. Their stock is effectively carried: count
                // it as inventory rather than emitting zone `*` and failing
                // the whole trip in plan_route.
                let area = vault.and_then(|v| v.area.as_deref());
                if area == Some("*") {
                    in_inventory += qty;
                    continue;
                }
                let zone = area
                    .map(str::to_string)
                    .unwrap_or_else(|| vault_key.to_string());
                let vault_name = vault
                    .and_then(|v| v.npc_friendly_name.clone())
                    .unwrap_or_else(|| vault_key.to_string());
                if let Some(pickup) = pickups.iter_mut().find(|p| p.vault_key == vault_key) {
                    pickup.quantity += qty;
                } else {
                    pickups.push(QuestPickup {
                        vault_key: vault_key.to_string(),
                        zone,
                        vault_name,
                        quantity: qty,
                    });
                }
            }
        }
    }
    ObjectiveCoverage {
        status: QuestObjectiveStatus {
            item_name: item.display_name.clone(),
            required,
            owned,
            missing: required - owned,
        },
        item,
        in_inventory,
        pickups,
        claims,
    }
}

struct QuestPlan {
    objectives: Vec<ObjectiveCoverage>,
    unverified: Vec<String>,
}

/// Correlate every Collect objective, in CDN order, against a pool shared with
/// other quests/orders. The override applies to the first objective only
/// (work orders carry a total quantity for their primary item).
fn quest_plan(
    game_data: &GameData,
    raw: &serde_json::Value,
    pool: &mut [StockStack],
    first_required_override: u32,
) -> QuestPlan {
    let (collect, mut unverified) = parse_objectives(raw);
    let mut objectives = Vec::new();
    for (index, objective) in collect.into_iter().enumerate() {
        let CollectObjective {
            item_name,
            description,
            required: objective_required,
        } = objective;
        let Some(raw_name) = item_name else {
            continue; // reported in `unverified`, never covered
        };
        let required = if index == 0 && first_required_override > 0 {
            first_required_override
        } else {
            objective_required
        };
        if required == 0 {
            unverified.push(description.unwrap_or_else(|| format!("{raw_name} (no quantity)")));
            continue;
        }
        let item = resolve_objective_item(game_data, &raw_name);
        objectives.push(cover_objective(game_data, item, required, pool));
    }
    QuestPlan {
        objectives,
        unverified,
    }
}

/// Plan against a trial pool, then commit the claims the route will actually
/// use. Fully covered plans commit all units; route builders with
/// `commit_partial` return units for uncovered objectives, which get a
/// production stop instead. Status queries never commit partial claims, so an
/// unready quest cannot reserve stock a later quest could hand in.
fn quest_plan_committed(
    game_data: &GameData,
    raw: &serde_json::Value,
    pool: &mut [StockStack],
    first_required_override: u32,
    commit_partial: bool,
) -> QuestPlan {
    let mut trial = pool.to_vec();
    let plan = quest_plan(game_data, raw, &mut trial, first_required_override);
    let fully_covered =
        !plan.objectives.is_empty() && plan.objectives.iter().all(|o| o.status.missing == 0);
    if fully_covered {
        pool.clone_from_slice(&trial);
    } else if commit_partial {
        for coverage in &plan.objectives {
            if coverage.status.missing > 0 {
                for (index, qty) in &coverage.claims {
                    trial[*index].remaining += *qty;
                }
            }
        }
        pool.clone_from_slice(&trial);
    }
    plan
}

/// Pure core of `get_quest_turn_in_statuses`, exposed for tests.
#[cfg(test)]
fn quest_turn_in_statuses(
    data: &GameData,
    quest_keys: &[String],
    owned_stock: &[OwnedItemStock],
) -> Vec<QuestTurnInStatus> {
    quest_turn_in_statuses_with_overrides(
        data,
        quest_keys,
        owned_stock,
        &std::collections::HashMap::new(),
    )
}

fn quest_turn_in_statuses_with_overrides(
    data: &GameData,
    quest_keys: &[String],
    owned_stock: &[OwnedItemStock],
    quantity_overrides: &std::collections::HashMap<String, u32>,
) -> Vec<QuestTurnInStatus> {
    let mut pool = stock_pool(data, owned_stock);
    quest_keys
        .iter()
        .filter_map(|key| {
            let quest = data.resolve_quest(key)?;
            let mut trial = pool.clone();
            let required_override = quantity_overrides.get(key).copied().unwrap_or(0);
            let plan = quest_plan_committed(data, &quest.raw, &mut trial, required_override, false);
            let target = turn_in_target(&quest.raw);
            let turn_in_zone = target
                .as_ref()
                .and_then(|target| turn_in_zone(data, &target.npc));
            if turn_in_zone.is_some() {
                pool = trial;
            }
            Some(QuestTurnInStatus {
                quest_key: key.clone(),
                ready: !plan.objectives.is_empty()
                    && plan.objectives.iter().all(|o| o.status.missing == 0),
                objectives: plan.objectives.iter().map(|o| o.status.clone()).collect(),
                unverified: plan.unverified,
                turn_in_objective: target.map(|target| target.description),
                turn_in_zone,
            })
        })
        .collect()
}

/// Report material-only turn-in readiness for the given quest keys. A single
/// stock pool is consumed in key order, so two quests sharing a stack cannot
/// both claim it. Unknown keys are skipped (active lists can carry stale keys).
#[tauri::command]
pub async fn get_quest_turn_in_statuses(
    game_data: State<'_, GameDataState>,
    quest_keys: Vec<String>,
    owned_stock: Vec<OwnedItemStock>,
    quantity_overrides: std::collections::HashMap<String, u32>,
) -> Result<Vec<QuestTurnInStatus>, String> {
    // Scoped read: pure in-memory correlation under the CDN lock, no I/O.
    let data = game_data.read().await;
    Ok(quest_turn_in_statuses_with_overrides(
        &data,
        &quest_keys,
        &owned_stock,
        &quantity_overrides,
    ))
}

/// All item objectives covered by owned stock. Kept as the single-quest view
/// used by tests; readiness ignores unverified objectives.
#[allow(dead_code)]
fn covered_quest(
    game_data: &GameData,
    quest_key: &str,
    owned_stock: &[OwnedItemStock],
    required_override: u32,
) -> Option<CoveredQuest> {
    let quest = game_data.resolve_quest(quest_key)?;
    let mut pool = stock_pool(game_data, owned_stock);
    let plan = quest_plan_committed(game_data, &quest.raw, &mut pool, required_override, false);
    let first = plan.objectives.first()?;
    if plan.objectives.iter().any(|o| o.status.missing > 0) {
        return None;
    }
    Some(CoveredQuest {
        quest_key: quest_key.to_string(),
        item_name: first.item.display_name.clone(),
        required: first.status.required,
        in_inventory: first.in_inventory,
        pickups: plan
            .objectives
            .iter()
            .flat_map(|o| o.pickups.clone())
            .collect(),
        objectives: plan.objectives.iter().map(|o| o.status.clone()).collect(),
        unverified: plan.unverified,
    })
}

/// Whether any known recipe produces the named item: the same
/// `recipes_producing_item` index `station_for_item` reads (no second index).
/// `false` covers unknown items too (no row, no producers) — the order still
/// plans a gather stop instead of dropping.
fn has_producing_recipe(game_data: &GameData, item_internal_name: &str) -> bool {
    game_data
        .item_by_internal_name(item_internal_name)
        .and_then(|item| game_data.recipes_producing_item.get(&item.id))
        .is_some_and(|ids| !ids.is_empty())
}

/// Station hint for the crafted item: the lowest-id recipe producing it that
/// states a station requirement (lowest id keeps the pick deterministic —
/// the producing index is built from hash iteration order). `None` means no
/// producing recipe states one, not "no station needed".
fn station_for_item(game_data: &GameData, item_internal_name: &str) -> Option<String> {
    let item = game_data.item_by_internal_name(item_internal_name)?;
    let producers = game_data.recipes_producing_item.get(&item.id)?;
    let mut recipe_ids: Vec<u32> = producers.clone();
    recipe_ids.sort_unstable();
    for id in recipe_ids {
        let recipe = match game_data.recipes.get(&id) {
            Some(recipe) => recipe,
            None => continue,
        };
        let desc = recipe
            .raw_json
            .get("Description")
            .and_then(|d| d.as_str())?;
        if let Some(station) = station_from_description(desc) {
            return Some(station);
        }
    }
    None
}

/// Resolve the turn-in NPC's CDN area key (overworld or sub-zone): CDN
/// `area_name` first (exact key/display-name, then a case-insensitive
/// display-name scan for CDN case drift), then the static nine-board fallback.
/// `None` fails the plan loudly at the call site — a work order never silently drops.
fn turn_in_zone(game_data: &GameData, npc_name: &str) -> Option<String> {
    if let Some(area) = game_data
        .resolve_npc(npc_name)
        .and_then(|npc| npc.area_name.clone())
    {
        return Some(area);
    }
    for npc in game_data.npcs.values() {
        if npc.name.eq_ignore_ascii_case(npc_name) {
            if let Some(area) = npc.area_name.clone() {
                return Some(area);
            }
            break;
        }
    }
    BOARD_TURNIN_ZONES
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(npc_name))
        .map(|(_, zone)| zone.to_string())
}

/// Append pickups for covered objectives and Craft/Gather stops for the rest.
/// Shared by work orders and the mixed batch planner so both produce the same
/// stop shape for the same coverage. Returns the production lines behind the
/// Craft/Gather stops so the batch planner can summarize them; `include_gather`
/// false keeps the turn-ins but drops no-recipe Gather stops and lines.
fn append_objective_stops(
    game_data: &GameData,
    plan: &QuestPlan,
    zone: &str,
    skill: &str,
    quest_name: &str,
    include_gather: bool,
    stops: &mut Vec<RouteStop>,
) -> Vec<ProductionLine> {
    let mut production = Vec::new();
    for coverage in &plan.objectives {
        let label = &coverage.item.display_name;
        let required = coverage.status.required;
        if coverage.status.missing == 0 {
            for pickup in &coverage.pickups {
                stops.push(RouteStop {
                    zone: pickup.zone.clone(),
                    purpose: StopPurpose::Pickup,
                    details: format!(
                        "Pick up {}x {label} from {} ({}) for '{quest_name}'",
                        pickup.quantity, pickup.vault_name, pickup.vault_key
                    ),
                });
            }
            continue;
        }
        let internal = coverage.item.raw_name.as_str();
        if has_producing_recipe(game_data, internal) {
            let station = station_for_item(game_data, internal);
            let mut details = format!(
                "Craft (recipe known) {required}x {label} (total) ({skill}) for '{quest_name}'"
            );
            if let Some(station) = &station {
                details.push_str(&format!(" [needs {station}]"));
            }
            stops.push(RouteStop {
                zone: zone.to_string(),
                purpose: StopPurpose::Craft,
                details,
            });
            production.push(ProductionLine {
                action: RouteAction::Craft,
                item_name: label.clone(),
                quantity: required,
                station,
                quests: vec![quest_name.to_string()],
            });
        } else if include_gather {
            stops.push(RouteStop {
                zone: zone.to_string(),
                purpose: StopPurpose::Gather,
                details: format!(
                    "Gather (no known recipe) {required}x {label} (total) ({skill}) for '{quest_name}'"
                ),
            });
            production.push(ProductionLine {
                action: RouteAction::Gather,
                item_name: label.clone(),
                quantity: required,
                station: None,
                quests: vec![quest_name.to_string()],
            });
        }
    }
    production
}

/// Fold per-objective production lines into one line per action + item +
/// station, summing quantities and deduping quest names in first-seen order.
fn merge_production_lines(lines: Vec<ProductionLine>) -> Vec<ProductionLine> {
    let mut out: Vec<ProductionLine> = Vec::new();
    for line in lines {
        if let Some(existing) = out.iter_mut().find(|existing| {
            existing.action == line.action
                && existing.item_name == line.item_name
                && existing.station == line.station
        }) {
            existing.quantity = existing.quantity.saturating_add(line.quantity);
            for quest in line.quests {
                if !existing.quests.contains(&quest) {
                    existing.quests.push(quest);
                }
            }
        } else {
            out.push(line);
        }
    }
    out
}

/// Work-order stops against a single shared stock pool: covered units become
/// Pickup stops, uncovered ones keep Craft/Gather production in the turn-in
/// zone. Failures name the quest and no order silently drops.
pub fn build_work_order_stops(
    game_data: &GameData,
    orders: &[WorkOrderTripItem],
    owned_stock: &[OwnedItemStock],
) -> Result<Vec<RouteStop>, String> {
    let mut pool = stock_pool(game_data, owned_stock);
    let mut stops = Vec::with_capacity(orders.len() * 3);
    for order in orders {
        let quest = game_data
            .resolve_quest(&order.quest_key)
            .ok_or_else(|| format!("Unknown work order quest: {}", order.quest_key))?;
        let raw = &quest.raw;
        let quest_name = raw
            .get("Name")
            .and_then(|n| n.as_str())
            .unwrap_or(&order.quest_key);
        let skill = raw
            .get("WorkOrderSkill")
            .and_then(|s| s.as_str())
            .unwrap_or("Unknown");
        let npc = deliver_to_npc(raw).ok_or_else(|| {
            format!(
                "Work order '{}' has no Deliver-to objective",
                order.quest_key
            )
        })?;
        let zone = turn_in_zone(game_data, &npc).ok_or_else(|| {
            format!(
                "Work order '{}': turn-in NPC '{}' has no known zone",
                order.quest_key, npc
            )
        })?;

        let plan = quest_plan_committed(game_data, raw, &mut pool, order.quantity, true);
        if plan.objectives.is_empty() {
            return Err(format!(
                "Work order '{}' has no item objective",
                order.quest_key
            ));
        }
        let summary: Vec<String> = plan
            .objectives
            .iter()
            .map(|c| format!("{}x {}", c.status.required, c.item.display_name))
            .collect();
        append_objective_stops(game_data, &plan, &zone, skill, quest_name, true, &mut stops);
        stops.push(RouteStop {
            zone,
            purpose: StopPurpose::TurnIn,
            details: format!(
                "Turn in {} (total) to {npc} - '{quest_name}'",
                summary.join(", ")
            ),
        });
    }
    Ok(stops)
}

/// Plan a multi-zone trip to complete work orders. Every Collect objective is
/// correlated against the shared owned-stock pool; covered units get Pickup
/// stops, uncovered ones keep Craft/Gather production. Each order is planned
/// as its own leg so its pickups always precede its turn-in, even when a second
/// order's zones cross its own. Resolves turn-in zones from CDN quest/NPC data
/// (static nine-board fallback), then runs the existing `plan_route` solver
/// per leg. The shared `graph_for_config` keeps the casino portal consistent
/// with `plan_trip`.
#[tauri::command]
pub async fn plan_work_order_trip(
    game_data: State<'_, GameDataState>,
    start_zone: String,
    orders: Vec<WorkOrderTripItem>,
    owned_stock: Vec<OwnedItemStock>,
    travel_config: Option<TravelConfig>,
) -> Result<PlannedRoute, String> {
    // Scoped read: pure in-memory stop construction under the CDN lock, no I/O.
    let stops = {
        let data = game_data.read().await;
        build_work_order_stops(&data, &orders, &owned_stock)?
    };
    let config = travel_config.unwrap_or_default();

    let graph = graph_for_config(&config);

    let config = resolve_travel_config(&graph, config);
    plan_work_order_route(&graph, &start_zone, split_work_order_legs(stops), &config)
}

/// Zone graph honouring the current casino portal: only the matching Casino
/// edge is available when the destination is known.
fn graph_for_config(config: &TravelConfig) -> ZoneGraph {
    let portal = config.casino_portal.as_deref().unwrap_or("");
    let excluded: Vec<(&str, &str)> = if portal.eq_ignore_ascii_case("rahu") {
        vec![("AreaCasino", "AreaStatehelm")]
    } else if portal.eq_ignore_ascii_case("statehelm") {
        vec![("AreaCasino", "AreaRahu")]
    } else {
        vec![]
    };
    if excluded.is_empty() {
        ZoneGraph::new()
    } else {
        ZoneGraph::new_excluding(&excluded)
    }
}

/// Stops for an ordinary quest: one Pickup per vault holding a required item,
/// then a single TurnIn at the NPC named by a Scripted `Talk to <NPC>`
/// objective. The NPC resolves through the shared turn-in-zone lookup (CDN,
/// case-insensitive name scan, then board fallback); an unresolvable turn-in
/// fails the plan loudly.
fn build_quest_stops(
    game_data: &GameData,
    quest_key: &str,
    owned_stock: &[OwnedItemStock],
) -> Result<Vec<RouteStop>, String> {
    let quest = game_data
        .resolve_quest(quest_key)
        .ok_or_else(|| format!("Unknown quest: {quest_key}"))?;
    let raw = &quest.raw;
    let quest_name = raw
        .get("Name")
        .and_then(|n| n.as_str())
        .unwrap_or(quest_key);
    let npc = talk_to_npc(raw).or_else(|| deliver_to_npc(raw)).ok_or_else(|| {
        format!("Quest '{quest_key}' has no Scripted 'Talk to <NPC>' or 'Deliver to <NPC>' turn-in objective")
    })?;
    let zone = turn_in_zone(game_data, &npc).ok_or_else(|| {
        format!("Quest '{quest_key}': turn-in NPC '{npc}' has no resolvable zone")
    })?;

    let mut pool = stock_pool(game_data, owned_stock);
    let plan = quest_plan_committed(game_data, raw, &mut pool, 0, false);
    if plan.objectives.is_empty() {
        return Err(format!("Quest '{quest_key}' has no item objective"));
    }
    let missing: Vec<String> = plan
        .objectives
        .iter()
        .filter(|o| o.status.missing > 0)
        .map(|o| format!("{}x {}", o.status.missing, o.item.display_name))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "Quest '{quest_key}' is not turn-in-ready: missing {}",
            missing.join(", ")
        ));
    }

    let mut stops = Vec::with_capacity(plan.objectives.len() + 1);
    for coverage in &plan.objectives {
        for pickup in &coverage.pickups {
            stops.push(RouteStop {
                zone: pickup.zone.clone(),
                purpose: StopPurpose::Pickup,
                details: format!(
                    "Pick up {}x {} from {} ({}) for '{}'",
                    pickup.quantity,
                    coverage.item.display_name,
                    pickup.vault_name,
                    pickup.vault_key,
                    quest_name
                ),
            });
        }
    }
    stops.push(RouteStop {
        zone,
        purpose: StopPurpose::TurnIn,
        details: format!("Turn in quest '{quest_name}' to {npc}"),
    });
    Ok(stops)
}

/// Plan a single ordinary quest's turn-in trip from `start_zone`.
#[tauri::command]
pub async fn plan_quest_trip(
    game_data: State<'_, GameDataState>,
    quest_key: String,
    start_zone: String,
    owned_stock: Vec<OwnedItemStock>,
    travel_config: Option<TravelConfig>,
) -> Result<PlannedRoute, String> {
    let stops = {
        let data = game_data.read().await;
        build_quest_stops(&data, &quest_key, &owned_stock)?
    };
    let config = travel_config.unwrap_or_default();
    let graph = graph_for_config(&config);
    let config = resolve_travel_config(&graph, config);
    // Same phased planner as work orders: collect every vault stack first,
    // then travel to the turn-in. The generic solver may otherwise reach the
    // turn-in zone first and hand in a quest whose items are still in vaults.
    plan_work_order_route(&graph, &start_zone, split_work_order_legs(stops), &config)
}

/// Stops for several quests and work orders planned against one shared stock
/// ledger. With `include_production`, uncovered objectives become Craft/Gather
/// stops; otherwise an unready item errors instead of silently routing a trip
/// that cannot be handed in.
fn build_turn_in_batch_stops(
    game_data: &GameData,
    quest_keys: &[String],
    orders: &[WorkOrderTripItem],
    owned_stock: &[OwnedItemStock],
    include_production: bool,
    include_gather: bool,
) -> Result<(Vec<RouteStop>, Vec<ProductionLine>), String> {
    let mut pool = stock_pool(game_data, owned_stock);
    let mut stops = Vec::new();
    let mut production = Vec::new();

    for key in quest_keys {
        let quest = game_data
            .resolve_quest(key)
            .ok_or_else(|| format!("Unknown quest: {key}"))?;
        let raw = &quest.raw;
        let name = raw.get("Name").and_then(|n| n.as_str()).unwrap_or(key);
        let npc = talk_to_npc(raw)
            .or_else(|| deliver_to_npc(raw))
            .ok_or_else(|| format!("Quest '{key}' has no turn-in NPC"))?;
        let zone = turn_in_zone(game_data, &npc)
            .ok_or_else(|| format!("Quest '{key}': turn-in NPC '{npc}' has no known zone"))?;
        let plan = quest_plan_committed(game_data, raw, &mut pool, 0, include_production);
        if plan.objectives.is_empty() {
            return Err(format!("Quest '{key}' has no item objective"));
        }
        if !include_production && plan.objectives.iter().any(|o| o.status.missing > 0) {
            let missing: Vec<String> = plan
                .objectives
                .iter()
                .filter(|o| o.status.missing > 0)
                .map(|o| format!("{}x {}", o.status.missing, o.item.display_name))
                .collect();
            return Err(format!(
                "Quest '{key}' is not turn-in-ready: missing {}",
                missing.join(", ")
            ));
        }
        production.extend(append_objective_stops(
            game_data,
            &plan,
            &zone,
            "Quest",
            name,
            include_gather,
            &mut stops,
        ));
        stops.push(RouteStop {
            zone,
            purpose: StopPurpose::TurnIn,
            details: format!("Turn in quest '{name}' to {npc}"),
        });
    }

    for order in orders {
        let quest = game_data
            .resolve_quest(&order.quest_key)
            .ok_or_else(|| format!("Unknown work order quest: {}", order.quest_key))?;
        let raw = &quest.raw;
        let name = raw
            .get("Name")
            .and_then(|n| n.as_str())
            .unwrap_or(&order.quest_key);
        let skill = raw
            .get("WorkOrderSkill")
            .and_then(|s| s.as_str())
            .unwrap_or("Unknown");
        let npc = deliver_to_npc(raw).ok_or_else(|| {
            format!(
                "Work order '{}' has no Deliver-to objective",
                order.quest_key
            )
        })?;
        let zone = turn_in_zone(game_data, &npc).ok_or_else(|| {
            format!(
                "Work order '{}': turn-in NPC '{}' has no known zone",
                order.quest_key, npc
            )
        })?;
        let plan = quest_plan_committed(
            game_data,
            raw,
            &mut pool,
            order.quantity,
            include_production,
        );
        if plan.objectives.is_empty() {
            return Err(format!(
                "Work order '{}' has no item objective",
                order.quest_key
            ));
        }
        if !include_production && plan.objectives.iter().any(|o| o.status.missing > 0) {
            let missing: Vec<String> = plan
                .objectives
                .iter()
                .filter(|o| o.status.missing > 0)
                .map(|o| format!("{}x {}", o.status.missing, o.item.display_name))
                .collect();
            return Err(format!(
                "Work order '{}' is not turn-in-ready: missing {}",
                order.quest_key,
                missing.join(", ")
            ));
        }
        production.extend(append_objective_stops(
            game_data,
            &plan,
            &zone,
            skill,
            name,
            include_gather,
            &mut stops,
        ));
        let summary: Vec<String> = plan
            .objectives
            .iter()
            .map(|c| format!("{}x {}", c.status.required, c.item.display_name))
            .collect();
        stops.push(RouteStop {
            zone,
            purpose: StopPurpose::TurnIn,
            details: format!("Turn in {} (total) to {npc} - '{name}'", summary.join(", ")),
        });
    }
    Ok((stops, merge_production_lines(production)))
}

/// Plan one trip covering several quests and work orders. Each item is a leg
/// whose pickups and production precede its turn-in; stock is claimed once
/// across the whole batch.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn plan_turn_in_batch(
    game_data: State<'_, GameDataState>,
    quest_keys: Vec<String>,
    work_orders: Vec<WorkOrderTripItem>,
    owned_stock: Vec<OwnedItemStock>,
    start_zone: String,
    travel_config: Option<TravelConfig>,
    include_production: bool,
    include_gather: Option<bool>,
) -> Result<PlannedRoute, String> {
    let include_gather = include_gather.unwrap_or(true);
    let (stops, production) = {
        let data = game_data.read().await;
        build_turn_in_batch_stops(
            &data,
            &quest_keys,
            &work_orders,
            &owned_stock,
            include_production,
            include_gather,
        )?
    };
    let config = travel_config.unwrap_or_default();
    let graph = graph_for_config(&config);
    let config = resolve_travel_config(&graph, config);
    let mut route = plan_turn_in_batch_route(&graph, &start_zone, stops, &config)?;
    route.production = production;
    Ok(route)
}

/// Two phases for the whole batch: every pickup/production stop, then every
/// turn-in. Each phase is ordered by the shared nearest-neighbour solver, so a
/// large batch does not restart the route once per quest.
fn plan_turn_in_batch_route(
    graph: &ZoneGraph,
    start_zone: &str,
    stops: Vec<RouteStop>,
    config: &TravelConfig,
) -> Result<PlannedRoute, String> {
    let (work, turn_ins): (Vec<_>, Vec<_>) = stops
        .into_iter()
        .partition(|s| s.purpose != StopPurpose::TurnIn);
    let mut current = graph
        .resolve_overworld(start_zone)
        .ok_or_else(|| format!("Unknown start zone: {start_zone}"))?
        .to_string();
    let mut steps = Vec::new();
    let mut total_hops = 0;
    for phase in [work, turn_ins] {
        if phase.is_empty() {
            continue;
        }
        let route = plan_route(graph, &current, &phase, config)?;
        if let Some(last) = route.steps.last() {
            current = graph
                .resolve_overworld(&last.zone)
                .map(str::to_string)
                .unwrap_or_else(|| last.zone.clone());
        }
        steps.extend(route.steps);
        total_hops += route.total_hops;
    }
    Ok(PlannedRoute {
        steps,
        total_hops,
        production: Vec::new(),
    })
}

/// Canonical ID first; case-insensitive raw-name fallback only when either
/// side has no resolved canonical ID. Mirrors `same_item` for objectives.
fn ingredient_matches_stack(
    ingredient_id: Option<u32>,
    ingredient_keys: &[String],
    stack: &StockStack,
) -> bool {
    match (ingredient_id, stack.item_id) {
        (Some(id), Some(stack_id)) => id == stack_id,
        _ => ingredient_keys
            .iter()
            .any(|key| stack.raw_name.eq_ignore_ascii_case(key)),
    }
}

/// Best-effort craftability hint: one producing recipe, its skill requirement
/// and scaled ingredient quantities against owned stock. It does not prove a
/// multi-step production chain and does not gate production planning.
#[tauri::command]
pub async fn get_quest_craftable_statuses(
    game_data: State<'_, GameDataState>,
    quest_keys: Vec<String>,
    owned_stock: Vec<OwnedItemStock>,
    skills: std::collections::HashMap<String, f32>,
    quantity_overrides: std::collections::HashMap<String, u32>,
) -> Result<std::collections::HashMap<String, CraftableStatus>, String> {
    let data = game_data.read().await;
    Ok(craftable_statuses(
        &data,
        &quest_keys,
        &owned_stock,
        &skills,
        &quantity_overrides,
    ))
}

fn craftable_statuses(
    data: &GameData,
    quest_keys: &[String],
    owned_stock: &[OwnedItemStock],
    skills: &std::collections::HashMap<String, f32>,
    quantity_overrides: &std::collections::HashMap<String, u32>,
) -> std::collections::HashMap<String, CraftableStatus> {
    fn recipe_check(
        data: &GameData,
        item_id: Option<u32>,
        skills: &std::collections::HashMap<String, f32>,
        pool: &mut [StockStack],
        missing: u32,
    ) -> CraftableStatus {
        let Some(item_id) = item_id else {
            return CraftableStatus::NoRecipe;
        };
        let Some(producers) = data.recipes_producing_item.get(&item_id) else {
            return CraftableStatus::NoRecipe;
        };
        let mut reason = CraftableStatus::NoRecipe;
        for recipe_id in producers {
            let Some(recipe) = data.recipes.get(recipe_id) else {
                continue;
            };
            let level = recipe
                .skill
                .as_ref()
                .and_then(|skill| {
                    skills
                        .iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case(skill))
                        .map(|(_, level)| *level)
                })
                .unwrap_or(0.0);
            if recipe.skill_level_req.unwrap_or(0.0) > level {
                if reason == CraftableStatus::NoRecipe {
                    reason = CraftableStatus::SkillTooLow;
                }
                continue;
            }
            let per_craft = recipe
                .result_items
                .iter()
                .find(|r| r.item_id == item_id)
                .map(|r| r.stack_size.max(1.0).ceil() as u32)
                .unwrap_or(1);
            let crafts = missing.div_ceil(per_craft);
            let mut trial = pool.to_vec();
            let mut ok = true;
            for ingredient in &recipe.ingredients {
                let need = (ingredient.stack_size.ceil() as u32).saturating_mul(crafts);
                if need == 0 {
                    continue;
                }
                let mut remaining = need;
                for stack in trial.iter_mut() {
                    let matches =
                        ingredient_matches_stack(ingredient.item_id, &ingredient.item_keys, stack);
                    if !matches {
                        continue;
                    }
                    let take = remaining.min(stack.remaining);
                    stack.remaining -= take;
                    remaining -= take;
                    if remaining == 0 {
                        break;
                    }
                }
                if remaining > 0 {
                    ok = false;
                    break;
                }
            }
            if ok {
                pool.clone_from_slice(&trial);
                return CraftableStatus::Craftable;
            }
            reason = CraftableStatus::MissingIngredients;
        }
        reason
    }

    let mut pool = stock_pool(data, owned_stock);
    let mut result = std::collections::HashMap::new();
    for key in quest_keys {
        let Some(quest) = data.resolve_quest(key.as_str()) else {
            continue;
        };
        let raw = &quest.raw;
        let npc = if raw.get("WorkOrderSkill").is_some() {
            deliver_to_npc(raw)
        } else {
            talk_to_npc(raw).or_else(|| deliver_to_npc(raw))
        };
        let routable = npc.and_then(|n| turn_in_zone(data, &n)).is_some();
        let mut trial = pool.clone();
        let required_override = quantity_overrides.get(key.as_str()).copied().unwrap_or(0);
        let plan = quest_plan_committed(data, raw, &mut trial, required_override, true);
        let mut status = if !routable {
            CraftableStatus::NotRoutable
        } else if plan.objectives.is_empty() {
            CraftableStatus::NoItemObjective
        } else {
            CraftableStatus::Craftable
        };
        if status == CraftableStatus::Craftable {
            for coverage in plan.objectives.iter().filter(|o| o.status.missing > 0) {
                let check = recipe_check(
                    data,
                    coverage.item.item_id,
                    skills,
                    &mut trial,
                    coverage.status.required,
                );
                if check != CraftableStatus::Craftable {
                    status = check;
                    break;
                }
            }
        }
        if status == CraftableStatus::Craftable {
            pool = trial;
        }
        result.insert(key.clone(), status);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_graph() -> ZoneGraph {
        ZoneGraph::new()
    }

    fn stop(zone: &str, purpose: StopPurpose, details: &str) -> RouteStop {
        RouteStop {
            zone: zone.to_string(),
            purpose,
            details: details.to_string(),
        }
    }

    #[test]
    fn test_friendly_zone_names_for_split_winter_nexus_and_area_planes() {
        assert_eq!(friendly_zone_name("AreaCave2"), "Winter Nexus");
        assert_eq!(friendly_zone_name("AreaPlanes"), "Existential Planes");
    }

    #[test]
    fn test_empty_stops() {
        let g = make_graph();
        let route = plan_route(&g, "AreaSerbule", &[], &TravelConfig::default()).unwrap();
        assert!(route.steps.is_empty());
        assert_eq!(route.total_hops, 0);
    }

    #[test]
    fn test_single_stop_same_zone() {
        let g = make_graph();
        let stops = vec![stop(
            "AreaSerbule",
            StopPurpose::Pickup,
            "Get iron from vault",
        )];
        let route = plan_route(&g, "AreaSerbule", &stops, &TravelConfig::default()).unwrap();
        assert_eq!(route.total_hops, 0);
        assert_eq!(route.steps.len(), 1);
        assert_eq!(route.steps[0].action, RouteAction::Pickup);
    }

    #[test]
    fn test_single_stop_different_zone() {
        let g = make_graph();
        let stops = vec![stop("AreaEltibule", StopPurpose::Craft, "Craft sword")];
        let route = plan_route(&g, "AreaSerbule", &stops, &TravelConfig::default()).unwrap();
        // Should have: Travel to Eltibule, then Craft
        assert_eq!(route.total_hops, 1);
        assert_eq!(route.steps.len(), 2);
        assert_eq!(route.steps[0].action, RouteAction::Travel);
        assert_eq!(route.steps[1].action, RouteAction::Craft);
    }

    #[test]
    fn test_within_zone_ordering() {
        let g = make_graph();
        // Add stops in wrong order — deposit before pickup
        let stops = vec![
            stop("AreaSerbule", StopPurpose::Deposit, "Store leftovers"),
            stop("AreaSerbule", StopPurpose::Craft, "Craft item"),
            stop("AreaSerbule", StopPurpose::Pickup, "Get materials"),
        ];
        let route = plan_route(&g, "AreaSerbule", &stops, &TravelConfig::default()).unwrap();
        assert_eq!(route.total_hops, 0);
        assert_eq!(route.steps.len(), 3);
        // Should be ordered: Pickup, Craft, Deposit
        assert_eq!(route.steps[0].action, RouteAction::Pickup);
        assert_eq!(route.steps[1].action, RouteAction::Craft);
        assert_eq!(route.steps[2].action, RouteAction::Deposit);
    }

    #[test]
    fn test_multi_zone_route() {
        let g = make_graph();
        let stops = vec![
            stop("AreaRahu", StopPurpose::TurnIn, "Turn in work order"),
            stop("AreaSerbule", StopPurpose::Pickup, "Get materials"),
            stop("AreaEltibule", StopPurpose::Craft, "Craft item"),
        ];
        let route = plan_route(&g, "AreaSerbule", &stops, &TravelConfig::default()).unwrap();

        // Greedy from Serbule: closest is Serbule (0 hops), then Eltibule (1 hop),
        // then Rahu (Eltibule → Casino → Rahu = 2 hops).
        // Total: 0 + 1 + 2 = 3 hops
        assert_eq!(route.total_hops, 3);

        // Verify action order: Pickup in Serbule, Travel Eltibule, Craft, Travel Casino, Travel Rahu, TurnIn
        let actions: Vec<_> = route.steps.iter().map(|s| &s.action).collect();
        assert_eq!(actions[0], &RouteAction::Pickup); // Serbule
        assert_eq!(actions[1], &RouteAction::Travel); // → Eltibule
        assert_eq!(actions[2], &RouteAction::Craft); // Eltibule
        assert_eq!(actions[3], &RouteAction::Travel); // → Casino
        assert_eq!(actions[4], &RouteAction::Travel); // → Rahu
        assert_eq!(actions[5], &RouteAction::TurnIn); // Rahu
    }

    #[test]
    fn test_subzone_stops_resolve() {
        let g = make_graph();
        // Stop in Gazluk Caves should resolve to Gazluk
        let stops = vec![stop(
            "AreaGazlukCaves",
            StopPurpose::Pickup,
            "Get stuff from Gazluk caves",
        )];
        let route = plan_route(&g, "AreaGazluk", &stops, &TravelConfig::default()).unwrap();
        // Same overworld zone, no travel needed
        assert_eq!(route.total_hops, 0);
        assert_eq!(route.steps.len(), 1);
    }

    #[test]
    fn test_unknown_zone_errors() {
        let g = make_graph();
        let stops = vec![stop("AreaNonexistent", StopPurpose::Pickup, "bad zone")];
        let result = plan_route(&g, "AreaSerbule", &stops, &TravelConfig::default());
        assert!(result.is_err());
    }

    #[test]
    fn test_unknown_start_zone_errors() {
        let g = make_graph();
        let stops = vec![stop("AreaSerbule", StopPurpose::Pickup, "stuff")];
        let result = plan_route(&g, "AreaBogus", &stops, &TravelConfig::default());
        assert!(result.is_err());
    }

    #[test]
    fn test_greedy_picks_nearest() {
        let g = make_graph();
        // From Serbule, with stops in Eltibule (1 hop) and Rahu (3 hops),
        // greedy should pick Eltibule first.
        let stops = vec![
            stop("AreaRahu", StopPurpose::TurnIn, "Rahu stop"),
            stop("AreaEltibule", StopPurpose::Pickup, "Eltibule stop"),
        ];
        let route = plan_route(&g, "AreaSerbule", &stops, &TravelConfig::default()).unwrap();

        // Find the first non-travel action — should be in Eltibule
        let first_action = route
            .steps
            .iter()
            .find(|s| s.action != RouteAction::Travel)
            .unwrap();
        assert_eq!(first_action.zone, "AreaEltibule");
    }

    // ── Phase 2: teleport-aware tests ───────────────────────────────────────

    #[test]
    fn test_bind_recall_shortcut() {
        let g = make_graph();
        // Player is in Serbule, needs to go to Rahu (normally 3 hops).
        // But they have a bind at Rahu — should use recall (1 hop).
        let stops = vec![stop("AreaRahu", StopPurpose::TurnIn, "Turn in WO")];
        let config = TravelConfig {
            primary_bind: Some("AreaRahu".to_string()),
            ..Default::default()
        };
        let route = plan_route(&g, "AreaSerbule", &stops, &config).unwrap();

        assert_eq!(route.total_hops, 1);
        // Should be: recall to Rahu, then TurnIn
        assert_eq!(route.steps.len(), 2);
        assert!(route.steps[0].details.contains("Bind recall"));
    }

    #[test]
    fn test_mushroom_circle_recall() {
        let g = make_graph();
        // Player is in Serbule, needs to go to Fae Realm (4+ hops walking).
        // But they have a mushroom circle attuned there — should use recall.
        let stops = vec![stop("AreaFaeRealm1", StopPurpose::Pickup, "Get stuff")];
        let config = TravelConfig {
            mushroom_circle_1: Some("AreaFaeRealm1".to_string()),
            ..Default::default()
        };
        let route = plan_route(&g, "AreaSerbule", &stops, &config).unwrap();

        assert_eq!(route.total_hops, 1);
        assert!(route.steps[0].details.contains("Mushroom circle"));
    }

    #[test]
    fn test_tp_machine_shortcut() {
        let g = make_graph();
        // Player in Serbule, needs to go to Statehelm (far away).
        // Has bind at Gazluk Caves (TP machine) and use_tp_machine enabled.
        let stops = vec![stop("AreaStatehelm", StopPurpose::TurnIn, "Turn in")];
        let config = TravelConfig {
            secondary_bind: Some("AreaGazlukCaves".to_string()),
            use_tp_machine: true,
            ..Default::default()
        };
        let route = plan_route(&g, "AreaSerbule", &stops, &config).unwrap();

        assert_eq!(route.total_hops, 2);
        // First step should be recall to Gazluk Caves, second should be TP machine
        assert!(route.steps[0].details.contains("TP Machine"));
        assert!(route.steps[1].details.contains("Teleport machine"));
    }

    #[test]
    fn test_tp_machine_not_used_when_walking_is_shorter() {
        let g = make_graph();
        // Player in Serbule, needs to go to Eltibule (1 hop).
        // TP machine costs 2 hops. Walking should win.
        let stops = vec![stop("AreaEltibule", StopPurpose::Craft, "Craft sword")];
        let config = TravelConfig {
            primary_bind: Some("AreaGazlukCaves".to_string()),
            use_tp_machine: true,
            ..Default::default()
        };
        let route = plan_route(&g, "AreaSerbule", &stops, &config).unwrap();

        assert_eq!(route.total_hops, 1);
        assert!(route.steps[0].details.contains("Walk"));
    }

    #[test]
    fn test_recall_reduces_total_hops() {
        let g = make_graph();
        // From Serbule to Statehelm: walking is 3 hops (Serbule→Eltibule→Casino→Statehelm).
        // With a bind recall, it's 1 hop.
        let stops = vec![stop("AreaStatehelm", StopPurpose::TurnIn, "Statehelm stop")];

        // Without bind: 3 hops walking
        let route_no_bind =
            plan_route(&g, "AreaSerbule", &stops, &TravelConfig::default()).unwrap();
        assert_eq!(route_no_bind.total_hops, 3);

        // With bind: 1 hop recall
        let config = TravelConfig {
            primary_bind: Some("AreaStatehelm".to_string()),
            ..Default::default()
        };
        let route_with_bind = plan_route(&g, "AreaSerbule", &stops, &config).unwrap();
        assert_eq!(route_with_bind.total_hops, 1);
        assert!(route_with_bind.steps[0].details.contains("Bind recall"));
    }

    #[test]
    fn test_friendly_name_resolution_in_config() {
        let g = make_graph();
        // Test that resolve_travel_config handles friendly names
        let config = TravelConfig {
            primary_bind: Some("Red Wing Casino".to_string()),
            secondary_bind: Some("Caves Beneath Gazluk".to_string()),
            mushroom_circle_1: Some("Serbule".to_string()),
            ..Default::default()
        };
        let resolved = resolve_travel_config(&g, config);
        assert_eq!(resolved.primary_bind.as_deref(), Some("AreaCasino"));
        assert_eq!(resolved.secondary_bind.as_deref(), Some("AreaGazlukCaves"));
        assert_eq!(resolved.mushroom_circle_1.as_deref(), Some("AreaSerbule"));
    }

    #[test]
    fn test_casino_portal_case_insensitive() {
        // "RAHU" must behave like "rahu": Casino↔Statehelm excluded.
        for portal in ["rahu", "RAHU", "Rahu"] {
            let config = TravelConfig {
                casino_portal: Some(portal.to_string()),
                ..Default::default()
            };
            let stops = vec![stop("AreaRahu", StopPurpose::TurnIn, "Rahu stop")];
            let route = plan_trip("AreaSerbule".to_string(), stops, Some(config));
            assert!(route.is_ok(), "portal {portal} should plan");
        }
        // Unknown values keep both edges (optimistic) — still plans.
        let config = TravelConfig {
            casino_portal: Some("bogus".to_string()),
            ..Default::default()
        };
        assert!(
            plan_trip(
                "AreaSerbule".to_string(),
                vec![stop("AreaRahu", StopPurpose::TurnIn, "x")],
                Some(config)
            )
            .is_ok()
        );
    }

    // ── Work order stop construction ──────────────────────────────────────
    //
    // Fixture quests mirror real CDN shapes (`docs/CDN-full-examples/quests.json`:
    // quest_50301 Carpentry/Fitz, quest_50054 gathering/Sheyna, quest_50020
    // gathering/mistletoe). NPC rows carry
    // the real CDN areas; Ogamboe is deliberately absent from the NPC map to
    // pin the static nine-board fallback.
    fn fixture_game_data() -> GameData {
        let mut data = GameData::empty();
        data.quests.insert(
            "quest_wo_fitz".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Carpentry_TestStools".to_string(),
                raw: serde_json::json!({
                    "Name": "Test Meditation Stools",
                    "WorkOrderSkill": "Carpentry",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 10, "Description": "Obtain Test Stools"},
                        {"Type": "Scripted", "Number": 1, "Description": "Deliver to Fitz the Boatman"}
                    ],
                }),
            },
        );
        data.quests.insert(
            "quest_wo_sheyna".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Unknown_ManticoreTailTips".to_string(),
                raw: serde_json::json!({
                    "Name": "Manticore Tail Tips",
                    "WorkOrderSkill": "Unknown",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "ManticoreTailTip", "Number": 10, "Description": "Obtain Manticore Tail Tips"},
                        {"Type": "Scripted", "Number": 1, "Description": "Deliver to Sheyna"}
                    ],
                }),
            },
        );
        data.quests.insert(
            "quest_wo_ogamboe".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Fae_TestOrder".to_string(),
                raw: serde_json::json!({
                    "Name": "Fae Test Order",
                    "WorkOrderSkill": "Textiles",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "FaeCloth", "Number": 5, "Description": "Obtain Fae Cloth"},
                        {"Type": "Scripted", "Number": 1, "Description": "Deliver to Ogamboe"}
                    ],
                }),
            },
        );
        data.npcs.insert(
            "NPC_Fitz".to_string(),
            crate::game_data::NpcInfo {
                key: "NPC_Fitz".to_string(),
                name: "Fitz the Boatman".to_string(),
                desc: None,
                area_name: Some("AreaSerbule".to_string()),
                area_friendly_name: Some("Serbule".to_string()),
                trains_skills: Vec::new(),
                preferences: Vec::new(),
                gift_favor_tiers: Vec::new(),
                pos: None,
                services: None,
                raw_json: serde_json::json!({}),
            },
        );
        data.npcs.insert(
            "NPC_Sheyna".to_string(),
            crate::game_data::NpcInfo {
                key: "NPC_Sheyna".to_string(),
                name: "Sheyna".to_string(),
                desc: None,
                area_name: Some("AreaRahu".to_string()),
                area_friendly_name: Some("Rahu".to_string()),
                trains_skills: Vec::new(),
                preferences: Vec::new(),
                gift_favor_tiers: Vec::new(),
                pos: None,
                services: None,
                raw_json: serde_json::json!({}),
            },
        );
        data.npc_name_index
            .insert("Fitz the Boatman".to_string(), "NPC_Fitz".to_string());
        data.npc_name_index
            .insert("Sheyna".to_string(), "NPC_Sheyna".to_string());
        data.quest_internal_name_index.insert(
            "Unknown_ManticoreTailTips".to_string(),
            "quest_wo_sheyna".to_string(),
        );
        data.quests.insert(
            "quest_wo_mistletoe".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Unknown_EnchantedMistletoe".to_string(),
                raw: serde_json::json!({
                    "Name": "Enchanted Mistletoe",
                    "WorkOrderSkill": "Unknown",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "EnchantedMistletoe", "Number": 10, "Description": "Obtain Enchanted Mistletoe"},
                        {"Type": "Scripted", "Number": 1, "Description": "Deliver to Fitz the Boatman"}
                    ],
                }),
            },
        );
        data.items.insert(
            9001,
            crate::game_data::ItemInfo {
                id: 9001,
                name: "Shoddy Test Stool".to_string(),
                description: None,
                icon_id: None,
                value: None,
                max_stack_size: None,
                keywords: Vec::new(),
                effect_descs: Vec::new(),
                internal_name: Some("TestStool".to_string()),
                food_desc: None,
                equip_slot: None,
                num_uses: None,
                skill_reqs: None,
                behaviors: None,
                bestow_recipes: None,
                bestow_ability: None,
                bestow_quest: None,
                bestow_title: None,
                craft_points: None,
                crafting_target_level: None,
                tsys_profile: None,
                raw_json: serde_json::json!({}),
            },
        );
        data.item_internal_name_index
            .insert("TestStool".to_string(), 9001);
        data.items.insert(
            9112,
            crate::game_data::ItemInfo {
                id: 9112,
                name: "Enchanted Mistletoe".to_string(),
                description: None,
                icon_id: None,
                value: None,
                max_stack_size: None,
                keywords: Vec::new(),
                effect_descs: Vec::new(),
                internal_name: Some("EnchantedMistletoe".to_string()),
                food_desc: None,
                equip_slot: None,
                num_uses: None,
                skill_reqs: None,
                behaviors: None,
                bestow_recipes: None,
                bestow_ability: None,
                bestow_quest: None,
                bestow_title: None,
                craft_points: None,
                crafting_target_level: None,
                tsys_profile: None,
                raw_json: serde_json::json!({}),
            },
        );
        data.item_internal_name_index
            .insert("EnchantedMistletoe".to_string(), 9112);
        // No `recipes_producing_item` entry for 9112: nothing crafts
        // Enchanted Mistletoe (zero hits in docs/CDN-full-examples/recipes.json).
        data.recipes.insert(
            7001,
            crate::game_data::RecipeInfo {
                id: 7001,
                name: "Test Stool Recipe".to_string(),
                description: None,
                internal_name: None,
                icon_id: None,
                skill: Some("Carpentry".to_string()),
                skill_level_req: None,
                ingredients: Vec::new(),
                costs: Vec::new(),
                result_items: Vec::new(),
                reward_skill: None,
                reward_skill_xp: None,
                reward_skill_xp_first_time: None,
                prereq_recipe: None,
                keywords: Vec::new(),
                ingredient_item_ids: Vec::new(),
                result_item_ids: vec![9001],
                result_effects: Vec::new(),
                usage_delay: None,
                reward_skill_xp_drop_off_level: None,
                sort_skill: None,
                action_label: None,
                shares_name_with_item_id: None,
                raw_json: serde_json::json!({
                    "Description": "Must be near a tanning rack, for some reason."
                }),
            },
        );
        data.recipes_producing_item.insert(9001, vec![7001]);
        data.quests.insert(
            "quest_wo_plain".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Carpentry_PlainWidgets".to_string(),
                raw: serde_json::json!({
                    "Name": "Plain Widgets",
                    "WorkOrderSkill": "Carpentry",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "PlainWidget", "Number": 4, "Description": "Obtain Plain Widgets"},
                        {"Type": "Scripted", "Number": 1, "Description": "Deliver to Fitz the Boatman"}
                    ],
                }),
            },
        );
        data.items.insert(
            9003,
            crate::game_data::ItemInfo {
                id: 9003,
                name: "Plain Widget".to_string(),
                description: None,
                icon_id: None,
                value: None,
                max_stack_size: None,
                keywords: Vec::new(),
                effect_descs: Vec::new(),
                internal_name: Some("PlainWidget".to_string()),
                food_desc: None,
                equip_slot: None,
                num_uses: None,
                skill_reqs: None,
                behaviors: None,
                bestow_recipes: None,
                bestow_ability: None,
                bestow_quest: None,
                bestow_title: None,
                craft_points: None,
                crafting_target_level: None,
                tsys_profile: None,
                raw_json: serde_json::json!({}),
            },
        );
        data.item_internal_name_index
            .insert("PlainWidget".to_string(), 9003);
        data.recipes.insert(
            7002,
            crate::game_data::RecipeInfo {
                id: 7002,
                name: "Plain Widget Recipe".to_string(),
                description: None,
                internal_name: None,
                icon_id: None,
                skill: Some("Carpentry".to_string()),
                skill_level_req: None,
                ingredients: Vec::new(),
                costs: Vec::new(),
                result_items: Vec::new(),
                reward_skill: None,
                reward_skill_xp: None,
                reward_skill_xp_first_time: None,
                prereq_recipe: None,
                keywords: Vec::new(),
                ingredient_item_ids: Vec::new(),
                result_item_ids: vec![9003],
                result_effects: Vec::new(),
                usage_delay: None,
                reward_skill_xp_drop_off_level: None,
                sort_skill: None,
                action_label: None,
                shares_name_with_item_id: None,
                raw_json: serde_json::json!({
                    "Description": "A simple widget anyone can assemble anywhere."
                }),
            },
        );
        data.recipes_producing_item.insert(9003, vec![7002]);
        // `resolve_item` resolves both sides through the display-name index.
        data.item_name_index
            .insert("Shoddy Test Stool".to_string(), 9001);
        data.item_name_index
            .insert("Enchanted Mistletoe".to_string(), 9112);
        data.item_name_index
            .insert("Plain Widget".to_string(), 9003);
        // Live tsysclientinfo shape: stock written with a TSys mod prefix must
        // still resolve to the plain CDN item.
        data.tsys.client_info.insert(
            "AmazingPrefix".to_string(),
            crate::game_data::TsysClientInfo {
                internal_name: None,
                skill: None,
                slots: Vec::new(),
                prefix: Some("Amazing ".to_string()),
                suffix: None,
                tiers: Default::default(),
                is_unavailable: None,
                is_hidden_from_transmutation: None,
                raw_json: serde_json::json!({}),
            },
        );
        // Ordinary quests carry no WorkOrderSkill; a Scripted "Talk to <NPC>"
        // objective names the turn-in NPC.
        data.quests.insert(
            "quest_ordinary_sheyna".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Sheyna_MultiDelivery".to_string(),
                raw: serde_json::json!({
                    "Name": "Sheyna's Multi Delivery",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 4, "Description": "Obtain Test Stools"},
                        {"Type": "Collect", "ItemName": "PlainWidget", "Number": 2, "Description": "Obtain Plain Widgets"},
                        {"Type": "Scripted", "Number": 1, "Description": "Talk to Sheyna"}
                    ],
                }),
            },
        );
        data.quests.insert(
            "quest_no_npc".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "NoNpc_Quest".to_string(),
                raw: serde_json::json!({
                    "Name": "No Turn-In Quest",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 1, "Description": "Obtain a Test Stool"}
                    ],
                }),
            },
        );
        data.quests.insert(
            "quest_unresolvable_npc".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Nobody_Quest".to_string(),
                raw: serde_json::json!({
                    "Name": "Nobody Quest",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 1, "Description": "Obtain a Test Stool"},
                        {"Type": "Scripted", "Number": 1, "Description": "Talk to Nobody Real"}
                    ],
                }),
            },
        );
        data.quests.insert(
            "quest_no_item_name".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "NoItem_Quest".to_string(),
                raw: serde_json::json!({
                    "Name": "No Item Quest",
                    "Objectives": [
                        {"Type": "Collect", "Number": 2, "Description": "Find something"},
                        {"Type": "Scripted", "Number": 1, "Description": "Talk to Sheyna"}
                    ],
                }),
            },
        );
        data.quests.insert(
            "quest_wo_multi".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Carpentry_MultiOrder".to_string(),
                raw: serde_json::json!({
                    "Name": "Multi Order",
                    "WorkOrderSkill": "Carpentry",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 4, "Description": "Obtain Test Stools"},
                        {"Type": "Collect", "ItemName": "PlainWidget", "Number": 2, "Description": "Obtain Plain Widgets"},
                        {"Type": "Scripted", "Number": 1, "Description": "Deliver to Fitz the Boatman"}
                    ],
                }),
            },
        );
        {
            let vault = data
                .storage_vaults
                .entry("NPC_Fitz".to_string())
                .or_default();
            vault.area = Some("AreaSerbule".to_string());
            vault.npc_friendly_name = Some("Fitz's Vault".to_string());
        }
        {
            let vault = data
                .storage_vaults
                .entry("NPC_Sheyna".to_string())
                .or_default();
            vault.area = Some("AreaRahu".to_string());
            vault.npc_friendly_name = Some("Sheyna's Vault".to_string());
        }
        data
    }

    fn wo_item(key: &str, quantity: u32) -> WorkOrderTripItem {
        WorkOrderTripItem {
            quest_key: key.to_string(),
            quantity,
        }
    }

    fn stock(item_name: &str, quantity: u32, vault_key: Option<&str>) -> OwnedItemStock {
        OwnedItemStock {
            item_name: item_name.to_string(),
            quantity,
            vault_key: vault_key.map(str::to_string),
        }
    }

    #[test]
    fn test_crossed_orders_turn_in_after_their_own_pickups() {
        let data = fixture_game_data();
        // A: Fitz order, item in Sheyna's Rahu vault. B: Sheyna order, item in
        // Fitz's Serbule vault. Each leg must collect before handing in even
        // though the two orders' zones cross.
        let owned = vec![
            stock("Shoddy Test Stool", 10, Some("NPC_Sheyna")),
            stock("ManticoreTailTip", 10, Some("NPC_Fitz")),
        ];
        let orders = vec![wo_item("quest_wo_fitz", 10), wo_item("quest_wo_sheyna", 10)];
        let stops = build_work_order_stops(&data, &orders, &owned).unwrap();
        let route = plan_work_order_route(
            &make_graph(),
            "AreaRahu",
            split_work_order_legs(stops),
            &TravelConfig::default(),
        )
        .unwrap();
        let idx = |action: RouteAction, needle: &str| {
            route
                .steps
                .iter()
                .position(|s| s.action == action && s.details.contains(needle))
                .unwrap()
        };
        assert!(
            idx(RouteAction::Pickup, "Shoddy Test Stool")
                < idx(RouteAction::TurnIn, "Fitz the Boatman")
        );
        assert!(
            idx(RouteAction::Pickup, "ManticoreTailTip") < idx(RouteAction::TurnIn, "to Sheyna")
        );
    }

    #[test]
    fn test_wildcard_vault_stock_is_carried_not_routed() {
        let mut data = fixture_game_data();
        let vault = data
            .storage_vaults
            .entry("NPC_BoxOfSpace".to_string())
            .or_default();
        vault.area = Some("*".to_string());
        vault.npc_friendly_name = Some("Box of Space".to_string());
        let owned = vec![stock("Shoddy Test Stool", 10, Some("NPC_BoxOfSpace"))];
        let ready = covered_quest(&data, "quest_wo_fitz", &owned, 0).unwrap();
        assert_eq!(ready.in_inventory, 10);
        assert!(ready.pickups.is_empty());

        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_fitz", 10)], &owned).unwrap();
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].purpose, StopPurpose::TurnIn);
        let route = plan_route(
            &make_graph(),
            "AreaSerbule",
            &stops,
            &TravelConfig::default(),
        )
        .unwrap();
        assert!(route.steps.iter().all(|s| s.zone != "*"));
    }

    #[test]
    fn test_wo_pickup_stops_for_whole_objective_owned_from_storage() {
        // CDN objective says TestStool; game state carries the display name
        // "Shoddy Test Stool" in Fitz's vault. The internal-name index bridges
        // them, so the order plans Pickup + TurnIn with no production stop.
        let data = fixture_game_data();
        let owned = vec![stock("Shoddy Test Stool", 10, Some("NPC_Fitz"))];
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_fitz", 0)], &owned).unwrap();
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[0].zone, "AreaSerbule");
        assert_eq!(stops[0].purpose, StopPurpose::Pickup);
        assert!(stops[0].details.contains("10x Shoddy Test Stool"));
        assert!(stops[0].details.contains("Fitz's Vault"));
        assert_eq!(stops[1].zone, "AreaSerbule");
        assert_eq!(stops[1].purpose, StopPurpose::TurnIn);
        assert!(
            !stops
                .iter()
                .any(|s| matches!(s.purpose, StopPurpose::Craft | StopPurpose::Gather))
        );
    }

    #[test]
    fn test_wo_owned_in_inventory_skips_pickup() {
        let data = fixture_game_data();
        let owned = vec![stock("Shoddy Test Stool", 10, None)];
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_fitz", 10)], &owned).unwrap();
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].purpose, StopPurpose::TurnIn);
    }

    #[test]
    fn test_wo_partial_owned_still_plans_production() {
        // Partial progress is out of scope: 4 of 10 owned must not suppress
        // the craft stop or invent a "6 remaining" pickup.
        let data = fixture_game_data();
        let owned = vec![stock("Shoddy Test Stool", 4, Some("NPC_Fitz"))];
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_fitz", 10)], &owned).unwrap();
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[0].purpose, StopPurpose::Craft);
        assert_eq!(stops[1].purpose, StopPurpose::TurnIn);
    }

    #[test]
    fn test_wo_pickups_cap_at_objective_total_across_vaults() {
        let data = fixture_game_data();
        let owned = vec![
            stock("Shoddy Test Stool", 6, Some("NPC_Fitz")),
            stock("Shoddy Test Stool", 8, Some("NPC_Sheyna")),
        ];
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_fitz", 10)], &owned).unwrap();
        assert_eq!(stops.len(), 3);
        assert_eq!(stops[0].purpose, StopPurpose::Pickup);
        assert_eq!(stops[0].zone, "AreaSerbule");
        assert!(stops[0].details.contains("6x Shoddy Test Stool"));
        assert_eq!(stops[1].purpose, StopPurpose::Pickup);
        assert_eq!(stops[1].zone, "AreaRahu");
        assert!(stops[1].details.contains("4x Shoddy Test Stool"));
        assert_eq!(stops[2].purpose, StopPurpose::TurnIn);

        // All pickups must precede the turn-in, even when the vault is in a
        // different zone from the turn-in board.
        let route = plan_work_order_route(
            &make_graph(),
            "AreaSerbule",
            split_work_order_legs(stops),
            &TravelConfig::default(),
        )
        .unwrap();
        let actions: Vec<_> = route.steps.iter().map(|s| &s.action).collect();
        let pickups: Vec<_> = actions
            .iter()
            .enumerate()
            .filter(|(_, a)| ***a == RouteAction::Pickup)
            .map(|(i, _)| i)
            .collect();
        let turn_in = actions
            .iter()
            .enumerate()
            .find(|(_, a)| ***a == RouteAction::TurnIn)
            .map(|(i, _)| i)
            .unwrap();
        assert_eq!(pickups.len(), 2);
        assert!(turn_in > pickups[1]);
    }

    #[test]
    fn test_same_vault_stacks_merge_into_one_pickup() {
        let data = fixture_game_data();
        let owned = vec![
            stock("Shoddy Test Stool", 5, Some("NPC_Fitz")),
            stock("Shoddy Test Stool", 5, Some("NPC_Fitz")),
        ];
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_fitz", 10)], &owned).unwrap();
        let pickups: Vec<_> = stops
            .iter()
            .filter(|s| s.purpose == StopPurpose::Pickup)
            .collect();
        assert_eq!(pickups.len(), 1);
        assert!(pickups[0].details.contains("10x Shoddy Test Stool"));
    }

    #[test]
    fn test_covered_quest_uses_internal_name_index_and_caps_pickups() {
        let data = fixture_game_data();
        // Internal name in stock is accepted as a display-name fallback.
        let owned = vec![stock("TestStool", 12, Some("NPC_Fitz"))];
        let ready = covered_quest(&data, "quest_wo_fitz", &owned, 0).unwrap();
        assert_eq!(ready.quest_key, "quest_wo_fitz");
        assert_eq!(ready.item_name, "Shoddy Test Stool");
        assert_eq!(ready.required, 10);
        assert_eq!(ready.in_inventory, 0);
        assert_eq!(ready.pickups.len(), 1);
        assert_eq!(ready.pickups[0].quantity, 10);
        assert_eq!(ready.pickups[0].zone, "AreaSerbule");

        let short = covered_quest(
            &data,
            "quest_wo_fitz",
            &[stock("Shoddy Test Stool", 9, None)],
            0,
        );
        assert!(short.is_none());
        assert!(covered_quest(&data, "quest_nope", &owned, 0).is_none());
    }

    #[test]
    fn test_all_collect_objectives_count_and_unverified_objectives_are_reported() {
        let data = fixture_game_data();
        let keys = vec!["quest_ordinary_sheyna".to_string()];
        let owned = vec![
            stock("Shoddy Test Stool", 4, Some("NPC_Fitz")),
            stock("Plain Widget", 2, None),
        ];
        let statuses = quest_turn_in_statuses(&data, &keys, &owned);
        assert_eq!(statuses.len(), 1);
        let status = &statuses[0];
        assert!(status.ready);
        assert_eq!(status.turn_in_zone.as_deref(), Some("AreaRahu"));
        assert_eq!(status.objectives.len(), 2);
        assert_eq!(status.objectives[0].item_name, "Shoddy Test Stool");
        assert_eq!(status.objectives[0].required, 4);
        assert_eq!(status.objectives[0].owned, 4);
        assert_eq!(status.objectives[0].missing, 0);
        assert_eq!(status.objectives[1].item_name, "Plain Widget");
        assert_eq!(status.objectives[1].owned, 2);
        assert_eq!(status.unverified, vec!["Talk to Sheyna".to_string()]);
        assert_eq!(status.turn_in_objective.as_deref(), Some("Talk to Sheyna"));

        // The carried stack emits no Pickup; the vault stack does.
        let stops = build_quest_stops(&data, "quest_ordinary_sheyna", &owned).unwrap();
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[0].purpose, StopPurpose::Pickup);
        assert!(stops[0].details.contains("4x Shoddy Test Stool"));
        assert_eq!(stops[1].purpose, StopPurpose::TurnIn);
        assert_eq!(stops[1].zone, "AreaRahu");
    }

    #[test]
    fn test_item_name_with_tsys_mod_resolves_to_canonical_item() {
        let data = fixture_game_data();
        let keys = vec!["quest_wo_fitz".to_string()];
        let statuses = quest_turn_in_statuses(
            &data,
            &keys,
            &[stock("Amazing Shoddy Test Stool", 10, Some("NPC_Fitz"))],
        );
        assert_eq!(statuses[0].objectives.len(), 1);
        assert_eq!(statuses[0].objectives[0].item_name, "Shoddy Test Stool");
        assert_eq!(statuses[0].objectives[0].owned, 10);
        assert!(statuses[0].ready);

        // A different item sharing the trailing words must not match.
        let wrong = quest_turn_in_statuses(
            &data,
            &keys,
            &[stock("Amazing Plain Widget", 10, Some("NPC_Fitz"))],
        );
        assert_eq!(wrong[0].objectives[0].owned, 0);
        assert!(!wrong[0].ready);
    }

    #[test]
    fn test_two_orders_sharing_a_stack_claim_it_once() {
        let data = fixture_game_data();
        let owned = vec![stock("Shoddy Test Stool", 10, Some("NPC_Fitz"))];
        let orders = vec![wo_item("quest_wo_fitz", 10), wo_item("quest_wo_fitz", 10)];
        let stops = build_work_order_stops(&data, &orders, &owned).unwrap();
        let pickups: Vec<_> = stops
            .iter()
            .filter(|s| s.purpose == StopPurpose::Pickup)
            .collect();
        assert_eq!(pickups.len(), 1, "one stack must not be picked twice");
        assert!(pickups[0].details.contains("10x Shoddy Test Stool"));
        assert_eq!(
            stops
                .iter()
                .filter(|s| s.purpose == StopPurpose::Craft)
                .count(),
            1,
            "the second order must plan production for units no longer held"
        );

        // The same cross-key consumption drives readiness statuses.
        let keys = vec!["quest_wo_fitz".to_string(), "quest_wo_fitz".to_string()];
        let statuses = quest_turn_in_statuses(&data, &keys, &owned);
        assert_eq!(statuses.len(), 2);
        assert!(statuses[0].ready);
        assert!(!statuses[1].ready);
        assert_eq!(statuses[1].objectives[0].missing, 10);
    }

    #[test]
    fn test_ordinary_quest_turn_in_zone_and_missing_npc_errors() {
        let data = fixture_game_data();
        let owned = vec![stock("Shoddy Test Stool", 1, None)];
        let no_scripted = build_quest_stops(&data, "quest_no_npc", &owned).unwrap_err();
        assert!(no_scripted.contains("quest_no_npc"));
        assert!(no_scripted.contains("Talk to"));
        let unknown_npc = build_quest_stops(&data, "quest_unresolvable_npc", &owned).unwrap_err();
        assert!(unknown_npc.contains("Nobody Real"));
        assert!(
            build_quest_stops(&data, "quest_nope", &owned)
                .unwrap_err()
                .contains("quest_nope")
        );

        let stops = build_quest_stops(
            &data,
            "quest_ordinary_sheyna",
            &[
                stock("Shoddy Test Stool", 4, None),
                stock("Plain Widget", 2, None),
            ],
        )
        .unwrap();
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].purpose, StopPurpose::TurnIn);
        let route = plan_route(
            &make_graph(),
            "AreaSerbule",
            &stops,
            &TravelConfig::default(),
        )
        .unwrap();
        let last = route.steps.last().unwrap();
        assert_eq!(last.action, RouteAction::TurnIn);
        assert_eq!(last.zone, "AreaRahu");
    }

    #[test]
    fn test_collect_objective_without_item_name_is_unverified() {
        let data = fixture_game_data();
        let keys = vec!["quest_no_item_name".to_string()];
        let statuses = quest_turn_in_statuses(&data, &keys, &[]);
        assert_eq!(statuses[0].unverified[0], "Find something");
        assert!(statuses[0].objectives.is_empty());
        assert!(!statuses[0].ready);
    }

    #[test]
    fn test_work_order_quantity_overrides_first_objective_only() {
        let data = fixture_game_data();
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_multi", 20)], &[]).unwrap();
        let craft: Vec<_> = stops
            .iter()
            .filter(|s| s.purpose == StopPurpose::Craft)
            .map(|s| s.details.as_str())
            .collect();
        assert_eq!(craft.len(), 2);
        assert!(craft[0].contains("20x Shoddy Test Stool"));
        assert!(craft[1].contains("2x Plain Widget"));
        assert_eq!(stops.last().unwrap().purpose, StopPurpose::TurnIn);
        assert!(
            stops
                .last()
                .unwrap()
                .details
                .contains("20x Shoddy Test Stool, 2x Plain Widget")
        );
    }

    #[test]
    fn test_unmapped_vault_zone_fails_route_loudly() {
        let data = fixture_game_data();
        let owned = vec![stock("Shoddy Test Stool", 10, Some("Vault_NotInCdn"))];
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_fitz", 10)], &owned).unwrap();
        assert_eq!(stops[0].purpose, StopPurpose::Pickup);
        assert_eq!(stops[0].zone, "Vault_NotInCdn");
        assert!(
            plan_route(
                &make_graph(),
                "AreaSerbule",
                &stops,
                &TravelConfig::default()
            )
            .is_err()
        );
    }

    #[test]
    fn test_wo_stops_empty_input() {
        let data = fixture_game_data();
        let stops = build_work_order_stops(&data, &[], &[]).unwrap();
        assert!(stops.is_empty());
    }

    #[test]
    fn test_wo_stops_resolve_zones_and_purposes() {
        let data = fixture_game_data();
        // Sheyna order passes quantity 0 → falls back to the Collect number (10);
        // the internal name exercises the quest_internal_name_index tier.
        let orders = vec![
            wo_item("quest_wo_fitz", 10),
            wo_item("Unknown_ManticoreTailTips", 0),
        ];
        let stops = build_work_order_stops(&data, &orders, &[]).unwrap();
        assert_eq!(stops.len(), 4);
        assert_eq!(stops[0].zone, "AreaSerbule");
        assert_eq!(stops[0].purpose, StopPurpose::Craft);
        assert_eq!(stops[1].zone, "AreaSerbule");
        assert_eq!(stops[1].purpose, StopPurpose::TurnIn);
        assert_eq!(stops[2].zone, "AreaRahu");
        // ManticoreTailTip has no producing recipe (real CDN item, zero recipe
        // hits) — a gather stop, not craft.
        assert_eq!(stops[2].purpose, StopPurpose::Gather);
        assert_eq!(stops[3].zone, "AreaRahu");
        assert_eq!(stops[3].purpose, StopPurpose::TurnIn);
        // Display name (not the internal name) + skill land in the details.
        assert!(stops[0].details.contains("10x Shoddy Test Stool"));
        assert!(stops[0].details.contains("10x Shoddy Test Stool (total)"));
        assert!(stops[0].details.contains("Carpentry"));
        assert!(stops[1].details.contains("Fitz the Boatman"));
        assert!(stops[1].details.contains("(total)"));
        // Zero input quantity fell back to the quest Collect number.
        assert!(stops[3].details.contains("10x"));
        assert!(stops[3].details.contains("(total)"));
    }

    #[test]
    fn test_wo_stops_static_board_fallback() {
        // Ogamboe has no NPC entry in the fixture (as in the CDN sample) —
        // the nine-board table still places the stops in the Fae Realm.
        let data = fixture_game_data();
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_ogamboe", 5)], &[]).unwrap();
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[0].zone, "AreaFaeRealm1");
        // FaeCloth has no producing recipe — a gather stop, not craft.
        assert_eq!(stops[0].purpose, StopPurpose::Gather);
        assert_eq!(stops[1].zone, "AreaFaeRealm1");
        assert_eq!(stops[1].purpose, StopPurpose::TurnIn);
        assert!(stops[1].details.contains("Ogamboe"));
    }

    #[test]
    fn test_wo_stops_unknown_quest_errors() {
        let data = fixture_game_data();
        let result = build_work_order_stops(&data, &[wo_item("quest_nope", 1)], &[]);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("quest_nope"));
    }

    #[test]
    fn test_wo_stops_missing_deliver_to_errors() {
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_wo_broken".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Broken_Order".to_string(),
                raw: serde_json::json!({
                    "Name": "Broken Order",
                    "WorkOrderSkill": "Carpentry",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 3}
                    ],
                }),
            },
        );
        let result = build_work_order_stops(&data, &[wo_item("quest_wo_broken", 3)], &[]);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("quest_wo_broken"));
    }

    #[test]
    fn test_wo_stops_unknown_turnin_zone_errors() {
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_wo_nowhere".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Nowhere_Order".to_string(),
                raw: serde_json::json!({
                    "Name": "Nowhere Order",
                    "WorkOrderSkill": "Carpentry",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 3},
                        {"Type": "Scripted", "Number": 1, "Description": "Deliver to Nobody Real"}
                    ],
                }),
            },
        );
        let result = build_work_order_stops(&data, &[wo_item("quest_wo_nowhere", 3)], &[]);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("Nobody Real"));
    }

    #[test]
    fn test_wo_station_hint_in_craft_details() {
        let data = fixture_game_data();
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_fitz", 10)], &[]).unwrap();
        assert!(stops[0].details.contains("[needs tanning rack]"));
        // Gathering order with no resolvable producing recipe: Gather purpose,
        // no station hint, still plans.
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_sheyna", 10)], &[]).unwrap();
        assert_eq!(stops[0].purpose, StopPurpose::Gather);
        assert!(!stops[0].details.contains("[needs"));
    }

    #[test]
    fn test_wo_craft_without_station_hint_for_produced_item() {
        // Producers-gate vs station-gate discrimination: PlainWidget HAS a
        // producing recipe whose Description states no station, so the stop is
        // still Craft (a station.is_some() gate would misplan it as Gather).
        let data = fixture_game_data();
        let stops = build_work_order_stops(&data, &[wo_item("quest_wo_plain", 4)], &[]).unwrap();
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[0].zone, "AreaSerbule");
        assert_eq!(stops[0].purpose, StopPurpose::Craft);
        assert!(
            stops[0]
                .details
                .contains("Craft (recipe known) 4x Plain Widget (total)")
        );
        assert!(!stops[0].details.contains("[needs"));
        assert_eq!(stops[1].purpose, StopPurpose::TurnIn);
    }

    #[test]
    fn test_wo_route_end_to_end() {
        let data = fixture_game_data();
        let orders = vec![wo_item("quest_wo_fitz", 10), wo_item("quest_wo_sheyna", 10)];
        let stops = build_work_order_stops(&data, &orders, &[]).unwrap();
        let g = make_graph();
        let route = plan_route(&g, "AreaSerbule", &stops, &TravelConfig::default()).unwrap();
        // Serbule group first (no travel), then Rahu via Eltibule + Casino: 3 hops.
        assert_eq!(route.total_hops, 3);
        let actions: Vec<_> = route.steps.iter().map(|s| &s.action).collect();
        assert_eq!(
            actions,
            [
                &RouteAction::Craft,
                &RouteAction::TurnIn,
                &RouteAction::Travel,
                &RouteAction::Travel,
                &RouteAction::Travel,
                &RouteAction::Gather,
                &RouteAction::TurnIn
            ]
        );
    }

    #[test]
    fn test_wo_gather_stop_for_unproduced_item() {
        // Live bug: Enchanted Mistletoe is a gatherable (no producing recipe in
        // docs/CDN-full-examples/recipes.json) but planned a Craft stop.
        let data = fixture_game_data();
        let stops =
            build_work_order_stops(&data, &[wo_item("quest_wo_mistletoe", 10)], &[]).unwrap();
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[0].zone, "AreaSerbule");
        assert_eq!(stops[0].purpose, StopPurpose::Gather);
        assert_eq!(stops[1].purpose, StopPurpose::TurnIn);
        assert!(stops.iter().all(|s| s.purpose != StopPurpose::Craft));
        assert_eq!(
            stops[0].details,
            "Gather (no known recipe) 10x Enchanted Mistletoe (total) (Unknown) for 'Enchanted Mistletoe'"
        );
    }

    #[test]
    fn test_wo_unknown_item_still_plans_gather() {
        // Unknown item (no item row, so no producers): still plans Gather +
        // TurnIn with the internal name as label — never silently drops.
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_wo_unknown_item".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Unknown_NoSuchItem".to_string(),
                raw: serde_json::json!({
                    "Name": "No Such Item",
                    "WorkOrderSkill": "Unknown",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "NoSuchItem", "Number": 7},
                        {"Type": "Scripted", "Number": 1, "Description": "Deliver to Fitz the Boatman"}
                    ],
                }),
            },
        );
        let stops =
            build_work_order_stops(&data, &[wo_item("quest_wo_unknown_item", 7)], &[]).unwrap();
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[0].purpose, StopPurpose::Gather);
        assert_eq!(stops[1].purpose, StopPurpose::TurnIn);
        assert!(stops[0].details.contains("7x NoSuchItem (total)"));
    }

    #[test]
    fn test_gather_orders_before_turn_in_within_zone() {
        let g = make_graph();
        // Input order is TurnIn-first; the solver still emits Gather first.
        let stops = vec![
            stop("AreaSerbule", StopPurpose::TurnIn, "Turn in order"),
            stop("AreaSerbule", StopPurpose::Gather, "Gather mistletoe"),
        ];
        let route = plan_route(&g, "AreaSerbule", &stops, &TravelConfig::default()).unwrap();
        assert_eq!(route.steps.len(), 2);
        assert_eq!(route.steps[0].action, RouteAction::Gather);
        assert_eq!(route.steps[1].action, RouteAction::TurnIn);
    }

    #[test]
    fn test_station_from_description_patterns() {
        assert_eq!(
            station_from_description("Creates a tasty meal. Requires a stove or fire pit."),
            Some("stove or fire pit".to_string())
        );
        assert_eq!(
            // Live CDN wart: trailing prose after a comma is trimmed.
            station_from_description("Must be near a tanning rack, for some reason."),
            Some("tanning rack".to_string())
        );
        assert_eq!(station_from_description("No station mentioned here."), None);
        assert_eq!(station_from_description("Requires a ."), None);
    }

    #[test]
    fn test_quest_without_item_objectives_is_not_turn_in_ready() {
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_no_items".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "NoItems".to_string(),
                raw: serde_json::json!({
                    "Name": "Talk Only",
                    "Objectives": [
                        {"Type": "Scripted", "Description": "Talk to Sheyna"}
                    ],
                }),
            },
        );
        let statuses = quest_turn_in_statuses(&data, &["quest_no_items".to_string()], &[]);
        assert_eq!(statuses.len(), 1);
        assert!(
            !statuses[0].ready,
            "no verified item objectives must not be reported as turn-in-ready"
        );
        assert!(statuses[0].objectives.is_empty());
        assert_eq!(statuses[0].unverified, vec!["Talk to Sheyna".to_string()]);
        assert_eq!(
            statuses[0].turn_in_objective.as_deref(),
            Some("Talk to Sheyna")
        );
    }

    #[test]
    fn test_status_uses_work_order_quantity_override() {
        let data = fixture_game_data();
        let keys = vec!["quest_wo_fitz".to_string()];
        let owned = vec![stock("Shoddy Test Stool", 5, None)];
        let mut overrides = std::collections::HashMap::new();
        overrides.insert("quest_wo_fitz".to_string(), 5);
        let status = quest_turn_in_statuses_with_overrides(&data, &keys, &owned, &overrides);
        assert!(status[0].ready);
        assert_eq!(status[0].objectives[0].required, 5);
        let plain = quest_turn_in_statuses(&data, &keys, &owned);
        assert!(!plain[0].ready);
    }

    #[test]
    fn test_zero_quantity_collect_is_unverified_not_ready() {
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_zero_qty".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "ZeroQty".to_string(),
                raw: serde_json::json!({
                    "Name": "Zero Quantity",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 0, "Description": "Obtain a Test Stool"},
                        {"Type": "Scripted", "Description": "Talk to Sheyna"}
                    ],
                }),
            },
        );
        let statuses = quest_turn_in_statuses(
            &data,
            &["quest_zero_qty".to_string()],
            &[stock("Shoddy Test Stool", 10, None)],
        );
        assert!(!statuses[0].ready);
        assert!(statuses[0].objectives.is_empty());
        assert!(
            statuses[0]
                .unverified
                .iter()
                .any(|s| s.contains("Obtain a Test Stool"))
        );
    }

    #[test]
    fn test_work_order_with_only_zero_quantity_objective_errors() {
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_wo_zero".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "ZeroQtyOrder".to_string(),
                raw: serde_json::json!({
                    "Name": "Zero Quantity Order",
                    "WorkOrderSkill": "Carpentry",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 0, "Description": "Obtain a Test Stool"},
                        {"Type": "Scripted", "Description": "Deliver to Fitz the Boatman"}
                    ],
                }),
            },
        );
        let err = build_work_order_stops(
            &data,
            &[wo_item("quest_wo_zero", 0)],
            &[stock("Shoddy Test Stool", 10, None)],
        )
        .unwrap_err();
        assert!(err.contains("quest_wo_zero"));
        assert!(err.contains("no item objective"));
    }

    #[test]
    fn test_batch_work_order_turn_in_includes_item_summary() {
        let data = fixture_game_data();
        let (stops, _) = build_turn_in_batch_stops(
            &data,
            &[],
            &[wo_item("quest_wo_fitz", 10)],
            &[stock("Shoddy Test Stool", 10, None)],
            false,
            true,
        )
        .unwrap();
        let turn_in = stops
            .iter()
            .find(|s| s.purpose == StopPurpose::TurnIn)
            .unwrap();
        assert!(turn_in.details.contains("10x Shoddy Test Stool"));
    }

    #[test]
    fn test_quest_route_collects_before_turn_in_from_board_zone() {
        let data = fixture_game_data();
        let owned = vec![
            stock("Shoddy Test Stool", 4, Some("NPC_Fitz")),
            stock("Plain Widget", 2, None),
        ];
        let stops = build_quest_stops(&data, "quest_ordinary_sheyna", &owned).unwrap();
        let graph = make_graph();
        let route = plan_work_order_route(
            &graph,
            "AreaRahu",
            split_work_order_legs(stops),
            &TravelConfig::default(),
        )
        .unwrap();
        let pickup = route
            .steps
            .iter()
            .position(|s| s.action == RouteAction::Pickup)
            .expect("vault pickup must be planned");
        let turn_in = route
            .steps
            .iter()
            .position(|s| s.action == RouteAction::TurnIn)
            .expect("turn-in must be planned");
        assert!(pickup < turn_in, "items must be collected before hand-in");
    }

    #[test]
    fn test_objective_internal_name_wins_over_a_display_name_collision() {
        let mut data = fixture_game_data();
        data.item_name_index.insert("Hellfreeze".to_string(), 9003); // another item's display name
        data.item_internal_name_index
            .insert("Hellfreeze".to_string(), 9001); // this objective's internal name
        data.quests.insert(
            "quest_collision".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Collision".to_string(),
                raw: serde_json::json!({
                    "Name": "Collision",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "Hellfreeze", "Number": 10}
                    ],
                }),
            },
        );
        let statuses = quest_turn_in_statuses(
            &data,
            &["quest_collision".to_string()],
            &[stock("Hellfreeze", 10, None)],
        );
        assert_eq!(statuses[0].objectives[0].item_name, "Shoddy Test Stool");
        assert_eq!(statuses[0].objectives[0].owned, 0);
        assert!(!statuses[0].ready);
    }

    #[test]
    fn test_unready_quest_does_not_reserve_stock_for_a_later_quest() {
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_greedy".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Greedy".to_string(),
                raw: serde_json::json!({
                    "Name": "Greedy",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 100}
                    ],
                }),
            },
        );
        let keys = vec!["quest_greedy".to_string(), "quest_wo_fitz".to_string()];
        let statuses =
            quest_turn_in_statuses(&data, &keys, &[stock("Shoddy Test Stool", 10, None)]);
        assert!(!statuses[0].ready);
        assert_eq!(statuses[0].objectives[0].missing, 90);
        assert!(statuses[1].ready);
        assert_eq!(statuses[1].objectives[0].owned, 10);
    }

    #[test]
    fn test_talk_to_npc_skips_objectives_without_a_description() {
        let raw = serde_json::json!({
            "Objectives": [
                {"Type": "Scripted", "Number": 1},
                {"Type": "Scripted", "Number": 1, "Description": "Talk to Sheyna"}
            ],
        });
        assert_eq!(talk_to_npc(&raw).as_deref(), Some("Sheyna"));
    }

    #[test]
    fn test_talk_to_npc_prefers_favor_npc_over_first_scripted_visit() {
        let raw = serde_json::json!({
            "FavorNpc": "AreaKurMountains/NPC_Nightshade",
            "Objectives": [
                {"Type": "Scripted", "Description": "Talk to Gribburn"},
                {"Type": "Scripted", "Description": "Talk to Nightshade"}
            ],
        });
        assert_eq!(talk_to_npc(&raw).as_deref(), Some("Nightshade"));
        let no_favor = serde_json::json!({
            "Objectives": [
                {"Type": "Scripted", "Description": "Talk to Gribburn"},
                {"Type": "Scripted", "Description": "Talk to Nightshade"}
            ],
        });
        assert_eq!(talk_to_npc(&no_favor).as_deref(), Some("Nightshade"));
    }

    #[test]
    fn test_turn_in_objective_is_the_step_that_resolves_the_npc() {
        let data = fixture_game_data();
        let quests = quest_turn_in_statuses(&data, &["quest_ordinary_sheyna".to_string()], &[]);
        assert_eq!(
            quests[0].turn_in_objective.as_deref(),
            Some("Talk to Sheyna")
        );
        // The step stays in `unverified` for the detail panel.
        assert!(quests[0].unverified.contains(&"Talk to Sheyna".to_string()));

        let orders = quest_turn_in_statuses(&data, &["quest_wo_fitz".to_string()], &[]);
        assert_eq!(
            orders[0].turn_in_objective.as_deref(),
            Some("Deliver to Fitz the Boatman")
        );

        let no_npc = quest_turn_in_statuses(&data, &["quest_no_npc".to_string()], &[]);
        assert_eq!(no_npc[0].turn_in_objective, None);

        // Favor NPC preference matches `talk_to_npc`.
        let raw = serde_json::json!({
            "FavorNpc": "AreaKurMountains/NPC_Nightshade",
            "Objectives": [
                {"Type": "Scripted", "Description": "Talk to Gribburn"},
                {"Type": "Scripted", "Description": "Talk to Nightshade"}
            ],
        });
        assert_eq!(
            turn_in_target(&raw)
                .map(|target| target.description)
                .as_deref(),
            Some("Talk to Nightshade")
        );
    }

    #[test]
    fn test_partial_order_picks_covered_units_without_duplicate_pickup() {
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_mixed".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Mixed".to_string(),
                raw: serde_json::json!({
                    "Name": "Mixed",
                    "WorkOrderSkill": "Carpentry",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 5},
                        {"Type": "Collect", "ItemName": "ManticoreTailTip", "Number": 10},
                        {"Type": "Scripted", "Description": "Deliver to Fitz the Boatman"}
                    ],
                }),
            },
        );
        let owned = vec![stock("Shoddy Test Stool", 10, Some("NPC_Fitz"))];
        let stops = build_work_order_stops(
            &data,
            &[wo_item("quest_mixed", 0), wo_item("quest_wo_fitz", 10)],
            &owned,
        )
        .unwrap();
        let pickups: Vec<_> = stops
            .iter()
            .filter(|s| s.purpose == StopPurpose::Pickup)
            .collect();
        assert_eq!(pickups.len(), 1, "one stack must not be picked twice");
        assert!(pickups[0].details.contains("5x Shoddy Test Stool"));
        assert!(
            stops.iter().any(|s| {
                (s.purpose == StopPurpose::Craft || s.purpose == StopPurpose::Gather)
                    && s.details.contains("10x Shoddy Test Stool")
            }),
            "the depleted later order must plan production, not a second pickup"
        );
    }

    #[test]
    fn test_quest_route_without_item_objectives_errors() {
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_talk_only".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "TalkOnly".to_string(),
                raw: serde_json::json!({
                    "Name": "Talk Only",
                    "Objectives": [
                        {"Type": "Scripted", "Description": "Talk to Sheyna"}
                    ],
                }),
            },
        );
        let err = build_quest_stops(&data, "quest_talk_only", &[]).unwrap_err();
        assert!(err.contains("no item objective"));
    }

    #[test]
    fn test_case_insensitive_raw_fallback_when_names_cannot_resolve() {
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_unresolved_case".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "UnresolvedCase".to_string(),
                raw: serde_json::json!({
                    "Name": "Unresolved",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "MysteryWidget", "Number": 3}
                    ],
                }),
            },
        );
        let statuses = quest_turn_in_statuses(
            &data,
            &["quest_unresolved_case".to_string()],
            &[stock("mysterywidget", 3, None)],
        );
        assert_eq!(statuses[0].objectives[0].owned, 3);
        assert!(statuses[0].ready);
    }

    #[test]
    fn test_ready_quest_without_a_turn_in_npc_has_no_zone() {
        let data = fixture_game_data();
        let statuses = quest_turn_in_statuses(
            &data,
            &["quest_no_npc".to_string()],
            &[stock("Shoddy Test Stool", 1, None)],
        );
        assert!(statuses[0].ready);
        assert_eq!(statuses[0].turn_in_zone, None);
    }

    #[test]
    fn test_non_routable_quest_does_not_reserve_stock_for_later_quest() {
        let data = fixture_game_data();
        let keys = vec![
            "quest_no_npc".to_string(),
            "quest_ordinary_sheyna".to_string(),
        ];
        let owned = vec![
            stock("Shoddy Test Stool", 4, None),
            stock("Plain Widget", 2, None),
        ];
        let statuses = quest_turn_in_statuses(&data, &keys, &owned);
        assert!(statuses[0].ready);
        assert_eq!(statuses[0].turn_in_zone, None);
        assert!(
            statuses[1].ready,
            "a quest without a turn-in NPC must not consume the shared stack"
        );
    }

    #[test]
    fn test_work_order_status_prefers_deliver_to_over_talk_to() {
        let mut data = fixture_game_data();
        data.quests.insert(
            "quest_both_npcs".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "BothNpcs".to_string(),
                raw: serde_json::json!({
                    "Name": "Both NPCs",
                    "WorkOrderSkill": "Carpentry",
                    "Objectives": [
                        {"Type": "Collect", "ItemName": "TestStool", "Number": 1},
                        {"Type": "Scripted", "Description": "Talk to Sheyna"},
                        {"Type": "Scripted", "Description": "Deliver to Fitz the Boatman"}
                    ],
                }),
            },
        );
        let statuses = quest_turn_in_statuses(
            &data,
            &["quest_both_npcs".to_string()],
            &[stock("Shoddy Test Stool", 1, None)],
        );
        let board_zone = turn_in_zone(&data, "Fitz the Boatman");
        assert_ne!(turn_in_zone(&data, "Sheyna"), board_zone);
        assert_eq!(statuses[0].turn_in_zone, board_zone);
    }

    #[test]
    fn test_batch_turn_in_plans_both_orders_with_sufficient_stock() {
        let data = fixture_game_data();
        let (stops, _) = build_turn_in_batch_stops(
            &data,
            &[],
            &[wo_item("quest_wo_fitz", 10), wo_item("quest_wo_fitz", 10)],
            &[stock("Shoddy Test Stool", 20, Some("NPC_Fitz"))],
            true,
            true,
        )
        .unwrap();
        assert_eq!(
            stops
                .iter()
                .filter(|s| s.purpose == StopPurpose::TurnIn)
                .count(),
            2
        );
        assert_eq!(
            stops
                .iter()
                .filter(|s| s.purpose == StopPurpose::Pickup)
                .count(),
            2
        );
    }

    #[test]
    fn test_batch_ready_only_rejects_unready_orders() {
        let data = fixture_game_data();
        let err = build_turn_in_batch_stops(
            &data,
            &[],
            &[wo_item("quest_wo_fitz", 10)],
            &[],
            false,
            true,
        )
        .unwrap_err();
        assert!(err.contains("not turn-in-ready"));
    }

    #[test]
    fn test_ingredient_matches_stack_uses_canonical_id_then_raw_fallback() {
        let keys = vec!["Bronze Bar".to_string()];
        let unresolved = StockStack {
            raw_name: "bronze bar".to_string(),
            item_id: None,
            remaining: 3,
            vault_key: None,
        };
        assert!(ingredient_matches_stack(Some(999), &keys, &unresolved));

        let resolved_other = StockStack {
            raw_name: "Iron Bar".to_string(),
            item_id: Some(999),
            remaining: 3,
            vault_key: None,
        };
        assert!(ingredient_matches_stack(Some(999), &keys, &resolved_other));
        assert!(!ingredient_matches_stack(None, &keys, &resolved_other));
        assert!(!ingredient_matches_stack(
            Some(1000),
            &keys,
            &resolved_other
        ));
    }

    #[test]
    fn test_batch_production_summary_and_gather_exclusion() {
        let data = fixture_game_data();
        let (stops, production) =
            build_turn_in_batch_stops(&data, &[], &[wo_item("quest_wo_fitz", 10)], &[], true, true)
                .unwrap();
        assert!(stops.iter().any(|s| s.purpose == StopPurpose::Craft));
        assert!(stops.iter().any(|s| s.purpose == StopPurpose::TurnIn));
        assert_eq!(production.len(), 1);
        assert_eq!(production[0].action, RouteAction::Craft);
        assert_eq!(production[0].item_name, "Shoddy Test Stool");
        assert_eq!(production[0].quantity, 10);
        assert_eq!(
            production[0].quests,
            vec!["Test Meditation Stools".to_string()]
        );

        // No producer: Gather, unless gather stops are excluded.
        let (stops, production) = build_turn_in_batch_stops(
            &data,
            &[],
            &[wo_item("quest_wo_mistletoe", 10)],
            &[],
            true,
            true,
        )
        .unwrap();
        assert!(stops.iter().any(|s| s.purpose == StopPurpose::Gather));
        assert_eq!(production[0].action, RouteAction::Gather);
        let (stops, production) = build_turn_in_batch_stops(
            &data,
            &[],
            &[wo_item("quest_wo_mistletoe", 10)],
            &[],
            true,
            false,
        )
        .unwrap();
        assert!(stops.iter().all(|s| s.purpose != StopPurpose::Gather));
        assert!(stops.iter().any(|s| s.purpose == StopPurpose::TurnIn));
        assert!(production.is_empty());
    }

    #[test]
    fn test_craftable_status_reports_reason() {
        let mut data = fixture_game_data();
        let no_skills = std::collections::HashMap::new();
        let no_overrides = std::collections::HashMap::new();
        // TestStool: recipe with no skill requirement and no ingredients.
        let craftable = craftable_statuses(
            &data,
            &["quest_wo_fitz".to_string()],
            &[],
            &no_skills,
            &no_overrides,
        );
        assert_eq!(craftable["quest_wo_fitz"], CraftableStatus::Craftable);
        // Enchanted Mistletoe has no producing recipe.
        let no_recipe = craftable_statuses(
            &data,
            &["quest_wo_mistletoe".to_string()],
            &[],
            &no_skills,
            &no_overrides,
        );
        assert_eq!(no_recipe["quest_wo_mistletoe"], CraftableStatus::NoRecipe);

        // Skill requirement above the player's level.
        let recipe = data.recipes.get_mut(&7001).unwrap();
        recipe.skill = Some("Carpentry".to_string());
        recipe.skill_level_req = Some(5.0);
        let mut skills = std::collections::HashMap::new();
        skills.insert("Carpentry".to_string(), 1.0);
        let too_low = craftable_statuses(
            &data,
            &["quest_wo_fitz".to_string()],
            &[],
            &skills,
            &no_overrides,
        );
        assert_eq!(too_low["quest_wo_fitz"], CraftableStatus::SkillTooLow);

        // Skill high enough, but an ingredient is missing.
        skills.insert("Carpentry".to_string(), 10.0);
        data.recipes
            .get_mut(&7001)
            .unwrap()
            .ingredients
            .push(crate::game_data::RecipeIngredient {
                item_id: Some(4242),
                item_keys: vec!["MissingIngredient".to_string()],
                description: None,
                stack_size: 2.0,
                chance_to_consume: None,
            });
        let missing = craftable_statuses(
            &data,
            &["quest_wo_fitz".to_string()],
            &[],
            &skills,
            &no_overrides,
        );
        assert_eq!(
            missing["quest_wo_fitz"],
            CraftableStatus::MissingIngredients
        );
    }
}

// ── Specta schema export (shared schema contract) ───────────────
// `trip_router` IPC payload shapes derive `specta::Type` so
// `src/types/tripRouter.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test trip_router_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<RouteStop>()
        .register::<StopPurpose>()
        .register::<TravelConfig>()
        .register::<WorkOrderTripItem>()
        .register::<OwnedItemStock>()
        .register::<QuestObjectiveStatus>()
        .register::<QuestTurnInStatus>()
        .register::<QuestPickup>()
        .register::<PlannedRoute>()
        .register::<ProductionLine>()
        .register::<CraftableStatus>()
        .register::<RouteStep>()
        .register::<RouteAction>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/tripRouter.specta.ts` must equal
    /// what `export_bindings` derives from the `trip_router` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test trip_router_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_trip_router_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/tripRouter.specta.ts",
        );
        if std::env::var("OVERWRITE_BINDINGS").is_ok() {
            std::fs::write(path, &fresh).expect("bindings write failed");
            return;
        }
        let checked_in = std::fs::read_to_string(path).expect("checked-in specta bindings missing");
        assert_eq!(
            checked_in, fresh,
            "specta bindings drift: regenerate with OVERWRITE_BINDINGS=1",
        );
    }
}
