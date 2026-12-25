use super::character_identity::{
    CanonicalCharacterIdentity, planner_legacy_fallback_alias, real_server_name,
    reconcile_planner_character_identity,
};
use super::{DbPool, DbRead};
use crate::cdn_commands::GameDataState;
use crate::game_data::{GameData, TsysClientInfo};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
/// Build planner persistence commands
use tauri::State;

// ── Input types ─────────────────────────────────────────────────────────────

#[derive(Deserialize, specta::Type)]
pub struct CreateBuildPresetInput {
    pub character_id: String,
    pub name: String,
    pub skill_primary: Option<String>,
    pub skill_secondary: Option<String>,
    pub target_level: Option<i32>,
    pub target_rarity: Option<String>,
}

#[derive(Deserialize, specta::Type)]
pub struct BuildPresetModInput {
    pub equip_slot: String,
    pub power_name: String,
    pub tier: Option<i32>,
    pub is_augment: bool,
    pub sort_order: i32,
}

#[derive(Deserialize, specta::Type)]
pub struct BuildPresetAbilityInput {
    pub bar: String,
    pub slot_position: i32,
    #[specta(type = u32)]
    pub ability_id: i64,
    pub ability_name: Option<String>,
}

#[derive(Deserialize, specta::Type)]
pub struct BuildPresetCpRecipeInput {
    pub equip_slot: String,
    #[specta(type = u32)]
    pub recipe_id: i64,
    pub recipe_name: Option<String>,
    pub cp_cost: i32,
    pub effect_type: String,
    pub effect_key: String,
    pub sort_order: i32,
}

/// One complete slot-item row in an aggregate save. Every field is explicit:
/// the whole child table is replaced from this list.
#[derive(Clone, Deserialize, specta::Type)]
pub struct SaveSlotItemInput {
    pub equip_slot: String,
    #[specta(type = u32)]
    pub item_id: i64,
    pub item_name: Option<String>,
    pub slot_level: i32,
    pub slot_rarity: String,
    pub is_crafted: bool,
    pub is_masterwork: bool,
    pub slot_skill_primary: Option<String>,
    pub slot_skill_secondary: Option<String>,
}

/// The complete desired state of one preset. One user action derives this
/// whole shape from the current aggregate; the backend writes all of it in a
/// single transaction and returns the resulting aggregate.
#[derive(Deserialize, specta::Type)]
pub struct SavePresetFullInput {
    pub character_id: String,
    pub name: String,
    pub skill_primary: Option<String>,
    pub skill_secondary: Option<String>,
    pub target_level: i32,
    pub target_rarity: String,
    pub notes: Option<String>,
    pub slot_items: Vec<SaveSlotItemInput>,
    pub mods: Vec<BuildPresetModInput>,
    pub abilities: Vec<BuildPresetAbilityInput>,
    pub cp_recipes: Vec<BuildPresetCpRecipeInput>,
}

// ── Output types ────────────────────────────────────────────────────────────

#[derive(Serialize, specta::Type)]
pub struct BuildPresetAbility {
    #[specta(type = u32)]
    pub id: i64,
    #[specta(type = u32)]
    pub preset_id: i64,
    pub bar: String,
    pub slot_position: i32,
    #[specta(type = u32)]
    pub ability_id: i64,
    pub ability_name: Option<String>,
}

#[derive(Serialize, specta::Type)]
pub struct BuildPresetSlotItem {
    #[specta(type = u32)]
    pub preset_id: i64,
    pub equip_slot: String,
    #[specta(type = u32)]
    pub item_id: i64,
    pub item_name: Option<String>,
    pub slot_level: i32,
    pub slot_rarity: String,
    pub is_crafted: bool,
    pub is_masterwork: bool,
    pub slot_skill_primary: Option<String>,
    pub slot_skill_secondary: Option<String>,
}

#[derive(Serialize, specta::Type)]
pub struct BuildPreset {
    #[specta(type = u32)]
    pub id: i64,
    pub character_id: String,
    pub name: String,
    pub skill_primary: Option<String>,
    pub skill_secondary: Option<String>,
    pub target_level: i32,
    pub target_rarity: String,
    pub notes: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Serialize, specta::Type)]
pub struct BuildPresetMod {
    #[specta(type = u32)]
    pub id: i64,
    #[specta(type = u32)]
    pub preset_id: i64,
    pub equip_slot: String,
    pub power_name: String,
    pub tier: Option<i32>,
    pub is_augment: bool,
    pub sort_order: i32,
}

#[derive(Serialize, specta::Type)]
pub struct BuildPresetCpRecipe {
    #[specta(type = u32)]
    pub id: i64,
    #[specta(type = u32)]
    pub preset_id: i64,
    pub equip_slot: String,
    #[specta(type = u32)]
    pub recipe_id: i64,
    pub recipe_name: Option<String>,
    pub cp_cost: i32,
    pub effect_type: String,
    pub effect_key: String,
    pub sort_order: i32,
}

/// Everything a build planner screen needs for one preset, returned in a
/// single read snapshot so the four child lists cannot be observed at mixed
/// points in time.
#[derive(Serialize, specta::Type)]
pub struct BuildPresetFull {
    pub preset: BuildPreset,
    pub mods: Vec<BuildPresetMod>,
    pub slot_items: Vec<BuildPresetSlotItem>,
    pub abilities: Vec<BuildPresetAbility>,
    pub cp_recipes: Vec<BuildPresetCpRecipe>,
}

// ── Aggregate preset constraint validation ──────────────────────────────────
// One validator shared by save_preset_full, import_build_preset and
// apply_remembered_gear. Game-legit/legacy oddities warn (over-capacity
// flagged picker picks, unresolved legacy powers); provably
// invalid new writes reject. Pre-existing reject issues in a stored preset are
// tolerated on save so a user can repair a legacy row (see finish_validation).

const PLANNER_RARITY_IDS: [&str; 6] = [
    "Common",
    "Uncommon",
    "Rare",
    "Exceptional",
    "Epic",
    "Legendary",
];
const MAX_MODS_PER_SKILL: usize = 3;
const AUGMENT_CP_COST: i32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValidationSeverity {
    Reject,
    Warn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PresetIssue {
    severity: ValidationSeverity,
    code: &'static str,
    message: String,
    slot: Option<String>,
    subject: Option<String>,
    amount: Option<i64>,
}

impl PresetIssue {
    fn new(severity: ValidationSeverity, code: &'static str, message: String) -> Self {
        Self {
            severity,
            code,
            message,
            slot: None,
            subject: None,
            amount: None,
        }
    }

    fn slot(mut self, slot: &str) -> Self {
        self.slot = Some(slot.to_string());
        self
    }

    fn subject(mut self, subject: String) -> Self {
        self.subject = Some(subject);
        self
    }

    fn amount(mut self, amount: i64) -> Self {
        self.amount = Some(amount);
        self
    }
}

fn reject_issue(code: &'static str, message: String) -> PresetIssue {
    PresetIssue::new(ValidationSeverity::Reject, code, message)
}

fn warn_issue(code: &'static str, message: String) -> PresetIssue {
    PresetIssue::new(ValidationSeverity::Warn, code, message)
}

struct PlannerSlotMeta {
    no_mods: bool,
    max_rarity_index: Option<usize>,
    default_rarity: Option<&'static str>,
}

fn planner_slot_meta(slot: &str) -> Option<PlannerSlotMeta> {
    match slot {
        "Belt" => Some(PlannerSlotMeta {
            no_mods: false,
            max_rarity_index: Some(1),
            default_rarity: Some("Uncommon"),
        }),
        "Racial" => Some(PlannerSlotMeta {
            no_mods: true,
            max_rarity_index: Some(0),
            default_rarity: Some("Common"),
        }),
        "Head" | "Chest" | "Legs" | "Hands" | "Feet" | "MainHand" | "OffHand" | "Ring"
        | "Necklace" => Some(PlannerSlotMeta {
            no_mods: false,
            max_rarity_index: None,
            default_rarity: None,
        }),
        _ => None,
    }
}

fn rarity_index(rarity: &str) -> Option<usize> {
    PLANNER_RARITY_IDS.iter().position(|r| *r == rarity)
}

struct SlotItemRow<'a> {
    equip_slot: &'a str,
    item_id: i64,
    slot_rarity: &'a str,
    is_crafted: bool,
    is_masterwork: bool,
}

struct ModRow<'a> {
    equip_slot: &'a str,
    power_name: &'a str,
    is_augment: bool,
    tier: Option<i32>,
}

struct CpRecipeRow<'a> {
    equip_slot: &'a str,
    recipe_id: i64,
    cp_cost: i32,
    effect_type: &'a str,
    sort_order: i32,
}

struct AbilityRow<'a> {
    bar: &'a str,
    slot_position: i32,
    ability_id: i64,
}

fn lookup_power_info<'a>(game_data: &'a GameData, power_name: &str) -> Option<&'a TsysClientInfo> {
    game_data
        .tsys_internal_name_index
        .get(power_name)
        .and_then(|key| game_data.tsys.client_info.get(key))
        .or_else(|| game_data.tsys.client_info.get(power_name))
}

fn resolve_power_skill(game_data: &GameData, power_name: &str) -> Option<Option<String>> {
    let info = lookup_power_info(game_data, power_name)?;
    let skill = info.skill.as_deref().map(|raw| {
        game_data
            .resolve_skill(raw)
            .map(|skill| skill.name.clone())
            .unwrap_or_else(|| raw.to_string())
    });
    Some(skill)
}

pub(crate) fn is_generic_skill_name(skill: Option<&str>) -> bool {
    let Some(skill) = skill else {
        return true;
    };
    let normalized = skill.trim();
    normalized.is_empty()
        || normalized.eq_ignore_ascii_case("AnySkill")
        || normalized.eq_ignore_ascii_case("Any Skill")
        || normalized.eq_ignore_ascii_case("Endurance")
        || normalized.eq_ignore_ascii_case("Unknown")
}

fn slot_cp_budget(slot: &str, item: Option<&SlotItemRow<'_>>) -> i32 {
    let Some(item) = item else { return 0 };
    if slot == "Belt" || item.item_id == 0 {
        return 0;
    }
    if planner_slot_meta(slot).is_some_and(|meta| meta.no_mods) {
        return 0;
    }
    if item.is_masterwork {
        160
    } else if item.is_crafted {
        120
    } else {
        100
    }
}

fn validate_preset_rows<'a>(
    target_rarity: &'a str,
    slot_items: &'a [SlotItemRow<'a>],
    mods: &'a [ModRow<'a>],
    cp_recipes: &'a [CpRecipeRow<'a>],
    abilities: &'a [AbilityRow<'a>],
    game_data: &GameData,
) -> Vec<PresetIssue> {
    let mut issues: Vec<PresetIssue> = Vec::new();

    if rarity_index(target_rarity).is_none() {
        issues.push(
            reject_issue(
                "unknown-rarity",
                format!("unknown target rarity '{target_rarity}'"),
            )
            .subject(target_rarity.to_string()),
        );
    }

    let mut slot_items_by_slot: BTreeMap<&'a str, &'a SlotItemRow<'a>> = BTreeMap::new();
    let mut slot_item_counts: BTreeMap<&'a str, i64> = BTreeMap::new();
    for item in slot_items {
        let slot = item.equip_slot;
        let Some(meta) = planner_slot_meta(slot) else {
            issues.push(
                reject_issue("unknown-slot", format!("unknown equipment slot '{slot}'")).slot(slot),
            );
            continue;
        };
        *slot_item_counts.entry(slot).or_insert(0) += 1;
        // First row wins; the TS validator mirror matches this precedence for
        // legacy-tolerated duplicate rows with differing crafted/rarity fields.
        slot_items_by_slot.entry(slot).or_insert(item);
        let Some(index) = rarity_index(item.slot_rarity) else {
            issues.push(
                reject_issue(
                    "unknown-rarity",
                    format!("unknown rarity '{}' for slot {slot}", item.slot_rarity),
                )
                .slot(slot)
                .subject(item.slot_rarity.to_string()),
            );
            continue;
        };
        if let Some(max_index) = meta.max_rarity_index
            && index > max_index
        {
            issues.push(
                warn_issue(
                    "slot-rarity-capped",
                    format!(
                        "slot {slot} rarity '{}' exceeds the planner cap",
                        item.slot_rarity
                    ),
                )
                .slot(slot)
                .subject(item.slot_rarity.to_string()),
            );
        }
    }
    for (slot, count) in &slot_item_counts {
        if *count > 1 {
            issues.push(
                reject_issue(
                    "duplicate-slot-item",
                    format!("duplicate slot item row for slot {slot} ({count} rows)"),
                )
                .slot(slot)
                .subject((*slot).to_string())
                .amount(*count),
            );
        }
    }

    let mut mod_counts: BTreeMap<(&'a str, &'a str, bool), i64> = BTreeMap::new();
    let mut mods_by_slot: BTreeMap<&'a str, Vec<&'a ModRow<'a>>> = BTreeMap::new();
    for row in mods {
        let slot = row.equip_slot;
        let Some(meta) = planner_slot_meta(slot) else {
            issues.push(
                reject_issue(
                    "unknown-slot",
                    format!("unknown equipment slot '{slot}' on mod {}", row.power_name),
                )
                .slot(slot),
            );
            continue;
        };
        if meta.no_mods {
            issues.push(
                reject_issue(
                    "no-mods-slot",
                    format!("slot {slot} is fixed-effect and takes no mods"),
                )
                .slot(slot)
                .subject(row.power_name.to_string()),
            );
            continue;
        }
        *mod_counts
            .entry((slot, row.power_name, row.is_augment))
            .or_insert(0) += 1;
        mods_by_slot.entry(slot).or_default().push(row);
    }
    for ((slot, power, is_augment), count) in mod_counts {
        if count > 1 {
            let kind = if is_augment { "augment" } else { "mod" };
            issues.push(
                reject_issue(
                    "duplicate-mod",
                    format!("duplicate {kind} '{power}' in slot {slot} ({count} rows)"),
                )
                .slot(slot)
                .subject(format!("{power}:{}", if is_augment { 1 } else { 0 }))
                .amount(count),
            );
        }
    }

    let mut unknown_skill_warned: BTreeSet<String> = BTreeSet::new();
    for (slot, rows) in mods_by_slot {
        let item = slot_items_by_slot.get(slot).copied();
        let rarity = item
            .map(|item| item.slot_rarity)
            .or_else(|| planner_slot_meta(slot).and_then(|meta| meta.default_rarity))
            .unwrap_or(target_rarity);

        let augment_count = rows.iter().filter(|m| m.is_augment).count() as i64;
        if augment_count > 1 {
            issues.push(
                reject_issue(
                    "multiple-augments",
                    format!("slot {slot} has {augment_count} augments (max 1)"),
                )
                .slot(slot)
                .amount(augment_count),
            );
        }
        if slot == "Belt" && augment_count > 0 {
            issues.push(
                reject_issue(
                    "augment-on-belt",
                    "belts cannot carry an augment".to_string(),
                )
                .slot(slot),
            );
        }

        let mut power_flags: BTreeMap<&str, (bool, bool)> = BTreeMap::new();
        for row in &rows {
            let flags = power_flags.entry(row.power_name).or_insert((false, false));
            if row.is_augment {
                flags.1 = true;
            } else {
                flags.0 = true;
            }
        }
        for (power, (regular, augment)) in power_flags {
            if regular && augment {
                issues.push(
                    warn_issue(
                        "same-power-augment",
                        format!("slot {slot} has '{power}' as both a regular mod and an augment"),
                    )
                    .slot(slot)
                    .subject(power.to_string()),
                );
            }
        }

        for row in &rows {
            let Some(tier) = row.tier else { continue };
            let Some(info) = lookup_power_info(game_data, row.power_name) else {
                continue;
            };
            if !info.tiers.is_empty() && !info.tiers.contains_key(&format!("id_{tier}")) {
                issues.push(
                    warn_issue(
                        "unknown-tier",
                        format!(
                            "slot {slot} mod '{}' references unknown tier {tier}",
                            row.power_name
                        ),
                    )
                    .slot(slot)
                    .subject(format!("{}:{tier}", row.power_name)),
                );
            }
        }

        let regular: Vec<&ModRow> = rows.iter().copied().filter(|m| !m.is_augment).collect();
        if let Some(total_mods) = slot_mod_capacity(slot, rarity)
            && regular.len() > total_mods
        {
            issues.push(
                warn_issue(
                    "mod-capacity-exceeded",
                    format!(
                        "slot {slot} has {} regular mods for {rarity} (capacity {total_mods})",
                        regular.len()
                    ),
                )
                .slot(slot)
                .amount(regular.len() as i64),
            );
        }

        let mut skill_counts: BTreeMap<String, i64> = BTreeMap::new();
        for row in &regular {
            if slot == "Belt"
                && let Some(info) = lookup_power_info(game_data, row.power_name)
                && !info.slots.iter().any(|s| s == "Waist")
            {
                issues.push(
                    reject_issue(
                        "belt-non-waist-mod",
                        format!("belt cannot carry non-Waist mod '{}'", row.power_name),
                    )
                    .slot(slot)
                    .subject(row.power_name.to_string()),
                );
            }
            match resolve_power_skill(game_data, row.power_name) {
                None => {
                    let key = format!("{slot}\u{0}{}", row.power_name);
                    if unknown_skill_warned.insert(key) {
                        issues.push(
                            warn_issue(
                                "unknown-power-skill",
                                format!(
                                    "slot {slot} mod '{}' is not in the CDN power catalog",
                                    row.power_name
                                ),
                            )
                            .slot(slot)
                            .subject(row.power_name.to_string()),
                        );
                    }
                }
                Some(None) => {}
                Some(Some(skill)) => {
                    if is_generic_skill_name(Some(&skill)) {
                        continue;
                    }
                    *skill_counts.entry(skill).or_insert(0) += 1;
                }
            }
        }
        if skill_counts.len() > 2 {
            issues.push(
                reject_issue(
                    "too-many-skills",
                    format!(
                        "slot {slot} has mods from {} combat skills (max 2)",
                        skill_counts.len()
                    ),
                )
                .slot(slot)
                .amount(skill_counts.len() as i64),
            );
        }
        for (skill, count) in skill_counts {
            if count > MAX_MODS_PER_SKILL as i64 {
                issues.push(
                    reject_issue(
                        "skill-cap-exceeded",
                        format!(
                            "slot {slot} has {count} '{skill}' mods (max {MAX_MODS_PER_SKILL})"
                        ),
                    )
                    .slot(slot)
                    .subject(skill)
                    .amount(count),
                );
            }
        }
    }

    let mut cp_group_counts: BTreeMap<(&'a str, i64, i32), i64> = BTreeMap::new();
    let mut cp_used_by_slot: BTreeMap<&'a str, i64> = BTreeMap::new();
    let mut infusions_by_slot: BTreeMap<&'a str, i64> = BTreeMap::new();
    for recipe in cp_recipes {
        let slot = recipe.equip_slot;
        if planner_slot_meta(slot).is_none() {
            issues.push(
                reject_issue(
                    "unknown-slot",
                    format!("unknown equipment slot '{slot}' on CP recipe"),
                )
                .slot(slot),
            );
            continue;
        }
        if slot == "Belt" {
            issues.push(
                reject_issue(
                    "cp-recipe-on-belt",
                    format!("belt cannot carry CP recipe {}", recipe.recipe_id),
                )
                .slot(slot)
                .subject(format!("{}:{}", recipe.recipe_id, recipe.sort_order)),
            );
            continue;
        }
        if recipe.cp_cost < 0 {
            issues.push(
                reject_issue(
                    "negative-cp-cost",
                    format!(
                        "CP recipe {} on slot {slot} has negative cost {}",
                        recipe.recipe_id, recipe.cp_cost
                    ),
                )
                .slot(slot)
                .subject(format!("{}:{}", recipe.recipe_id, recipe.sort_order))
                .amount(-(recipe.cp_cost as i64)),
            );
        }
        *cp_group_counts
            .entry((slot, recipe.recipe_id, recipe.sort_order))
            .or_insert(0) += 1;
        if recipe.cp_cost > 0 {
            *cp_used_by_slot.entry(slot).or_insert(0) += recipe.cp_cost as i64;
        }
        if recipe.effect_type == "shamanic_infusion" {
            *infusions_by_slot.entry(slot).or_insert(0) += 1;
        }
    }
    for ((slot, recipe_id, sort_order), count) in cp_group_counts {
        if count > 1 {
            issues.push(
                reject_issue(
                    "duplicate-cp-recipe",
                    format!(
                        "duplicate CP recipe {recipe_id} at sort order {sort_order} in slot {slot} ({count} rows)"
                    ),
                )
                .slot(slot)
                .subject(format!("{recipe_id}:{sort_order}"))
                .amount(count),
            );
        }
    }
    for (slot, count) in infusions_by_slot {
        if count > 1 {
            issues.push(
                reject_issue(
                    "multiple-infusions",
                    format!("slot {slot} has {count} shamanic infusions (max 1)"),
                )
                .slot(slot)
                .subject("shamanic_infusion".to_string())
                .amount(count),
            );
        }
    }

    let mut slots_with_augment: BTreeSet<&'a str> = BTreeSet::new();
    for row in mods {
        if row.is_augment && planner_slot_meta(row.equip_slot).is_some() {
            slots_with_augment.insert(row.equip_slot);
        }
    }
    let slots_to_budget: BTreeSet<&'a str> = cp_used_by_slot
        .keys()
        .copied()
        .chain(slots_with_augment.iter().copied())
        .collect();
    for slot in slots_to_budget {
        let used = cp_used_by_slot.get(slot).copied().unwrap_or(0)
            + if slots_with_augment.contains(slot) {
                AUGMENT_CP_COST as i64
            } else {
                0
            };
        let item = slot_items_by_slot.get(slot).copied();
        let budget = slot_cp_budget(slot, item) as i64;
        if used > budget {
            issues.push(
                reject_issue(
                    "cp-over-budget",
                    format!("slot {slot} uses {used} CP over its {budget} CP budget"),
                )
                .slot(slot)
                .amount(used - budget),
            );
        }
    }

    let mut ability_groups: BTreeMap<(&'a str, i32, i64), i64> = BTreeMap::new();
    let mut ability_positions: BTreeMap<(&'a str, i32), i64> = BTreeMap::new();
    let mut ability_ids: BTreeMap<(&'a str, i64), i64> = BTreeMap::new();
    for ability in abilities {
        if !matches!(ability.bar, "primary" | "secondary" | "sidebar") {
            issues.push(
                reject_issue(
                    "unknown-bar",
                    format!("unknown ability bar '{}'", ability.bar),
                )
                .subject(ability.bar.to_string()),
            );
            continue;
        }
        let max_position = if ability.bar == "sidebar" { 12 } else { 6 };
        if ability.slot_position < 0 || ability.slot_position >= max_position {
            issues.push(
                reject_issue(
                    "ability-slot-range",
                    format!(
                        "ability {} position {} is out of range on bar '{}'",
                        ability.ability_id, ability.slot_position, ability.bar
                    ),
                )
                .subject(format!(
                    "{}\u{0}{}\u{0}{}",
                    ability.bar, ability.slot_position, ability.ability_id
                )),
            );
        }
        *ability_groups
            .entry((ability.bar, ability.slot_position, ability.ability_id))
            .or_insert(0) += 1;
        *ability_positions
            .entry((ability.bar, ability.slot_position))
            .or_insert(0) += 1;
        *ability_ids
            .entry((ability.bar, ability.ability_id))
            .or_insert(0) += 1;
    }
    for ((bar, position, ability_id), count) in ability_groups {
        if count > 1 {
            issues.push(
                reject_issue(
                    "duplicate-ability",
                    format!(
                        "duplicate ability {ability_id} at position {position} on bar '{bar}' ({count} rows)"
                    ),
                )
                .subject(format!("{bar}\u{0}{position}\u{0}{ability_id}"))
                .amount(count),
            );
        }
    }
    for ((bar, position), count) in ability_positions {
        if count > 1 {
            issues.push(
                reject_issue(
                    "duplicate-ability-slot",
                    format!("bar '{bar}' position {position} has {count} abilities"),
                )
                .subject(format!("{bar}\u{0}{position}"))
                .amount(count),
            );
        }
    }
    for ((bar, ability_id), count) in ability_ids {
        if count > 1 {
            issues.push(
                reject_issue(
                    "duplicate-ability-id",
                    format!("ability {ability_id} appears {count} times on bar '{bar}'"),
                )
                .subject(format!("{bar}\u{0}{ability_id}"))
                .amount(count),
            );
        }
    }

    issues
}

fn validate_save_input(input: &SavePresetFullInput, game_data: &GameData) -> Vec<PresetIssue> {
    let slot_items: Vec<SlotItemRow> = input
        .slot_items
        .iter()
        .map(|item| SlotItemRow {
            equip_slot: &item.equip_slot,
            item_id: item.item_id,
            slot_rarity: &item.slot_rarity,
            is_crafted: item.is_crafted,
            is_masterwork: item.is_masterwork,
        })
        .collect();
    let mods: Vec<ModRow> = input
        .mods
        .iter()
        .map(|row| ModRow {
            equip_slot: &row.equip_slot,
            power_name: &row.power_name,
            is_augment: row.is_augment,
            tier: row.tier,
        })
        .collect();
    let cp_recipes: Vec<CpRecipeRow> = input
        .cp_recipes
        .iter()
        .map(|recipe| CpRecipeRow {
            equip_slot: &recipe.equip_slot,
            recipe_id: recipe.recipe_id,
            cp_cost: recipe.cp_cost,
            effect_type: &recipe.effect_type,
            sort_order: recipe.sort_order,
        })
        .collect();
    let abilities: Vec<AbilityRow> = input
        .abilities
        .iter()
        .map(|ability| AbilityRow {
            bar: &ability.bar,
            slot_position: ability.slot_position,
            ability_id: ability.ability_id,
        })
        .collect();
    validate_preset_rows(
        &input.target_rarity,
        &slot_items,
        &mods,
        &cp_recipes,
        &abilities,
        game_data,
    )
}

fn validate_build_preset_full(full: &BuildPresetFull, game_data: &GameData) -> Vec<PresetIssue> {
    let slot_items: Vec<SlotItemRow> = full
        .slot_items
        .iter()
        .map(|item| SlotItemRow {
            equip_slot: &item.equip_slot,
            item_id: item.item_id,
            slot_rarity: &item.slot_rarity,
            is_crafted: item.is_crafted,
            is_masterwork: item.is_masterwork,
        })
        .collect();
    let mods: Vec<ModRow> = full
        .mods
        .iter()
        .map(|row| ModRow {
            equip_slot: &row.equip_slot,
            power_name: &row.power_name,
            is_augment: row.is_augment,
            tier: row.tier,
        })
        .collect();
    let cp_recipes: Vec<CpRecipeRow> = full
        .cp_recipes
        .iter()
        .map(|recipe| CpRecipeRow {
            equip_slot: &recipe.equip_slot,
            recipe_id: recipe.recipe_id,
            cp_cost: recipe.cp_cost,
            effect_type: &recipe.effect_type,
            sort_order: recipe.sort_order,
        })
        .collect();
    let abilities: Vec<AbilityRow> = full
        .abilities
        .iter()
        .map(|ability| AbilityRow {
            bar: &ability.bar,
            slot_position: ability.slot_position,
            ability_id: ability.ability_id,
        })
        .collect();
    validate_preset_rows(
        &full.preset.target_rarity,
        &slot_items,
        &mods,
        &cp_recipes,
        &abilities,
        game_data,
    )
}

fn validate_exported_build(build: &ExportedBuild, game_data: &GameData) -> Vec<PresetIssue> {
    let slot_items: Vec<SlotItemRow> = build
        .slot_items
        .iter()
        .map(|item| SlotItemRow {
            equip_slot: &item.equip_slot,
            item_id: item.item_id,
            slot_rarity: &item.slot_rarity,
            is_crafted: item.is_crafted,
            is_masterwork: item.is_masterwork,
        })
        .collect();
    let mods: Vec<ModRow> = build
        .mods
        .iter()
        .map(|row| ModRow {
            equip_slot: &row.equip_slot,
            power_name: &row.power_name,
            is_augment: row.is_augment,
            tier: row.tier,
        })
        .collect();
    let cp_recipes: Vec<CpRecipeRow> = build
        .cp_recipes
        .iter()
        .map(|recipe| CpRecipeRow {
            equip_slot: &recipe.equip_slot,
            recipe_id: recipe.recipe_id,
            cp_cost: recipe.cp_cost,
            effect_type: &recipe.effect_type,
            sort_order: recipe.sort_order,
        })
        .collect();
    let abilities: Vec<AbilityRow> = build
        .abilities
        .iter()
        .map(|ability| AbilityRow {
            bar: &ability.bar,
            slot_position: ability.slot_position,
            ability_id: ability.ability_id,
        })
        .collect();
    validate_preset_rows(
        &build.target_rarity,
        &slot_items,
        &mods,
        &cp_recipes,
        &abilities,
        game_data,
    )
}

fn consume_preexisting(current: &PresetIssue, remaining: &mut Vec<&PresetIssue>) -> bool {
    let same_identity = |prior: &&PresetIssue| {
        prior.severity == ValidationSeverity::Reject
            && prior.code == current.code
            && prior.slot == current.slot
            && prior.subject == current.subject
    };
    let Some(current_amount) = current.amount else {
        let Some(index) = remaining
            .iter()
            .position(|prior| same_identity(prior) && prior.amount.is_none())
        else {
            return false;
        };
        remaining.remove(index);
        return true;
    };
    let mut best_index = None;
    let mut best_amount = i64::MAX;
    for (index, prior) in remaining.iter().enumerate() {
        if !same_identity(prior) {
            continue;
        }
        let Some(prior_amount) = prior.amount else {
            continue;
        };
        if prior_amount < current_amount || prior_amount >= best_amount {
            continue;
        }
        best_amount = prior_amount;
        best_index = Some(index);
    }
    let Some(index) = best_index else {
        return false;
    };
    remaining.remove(index);
    true
}

/// Reject-level issues in `current` not already present (or worsening) in
/// `previous`. Mirrors the frontend `newValidationErrors` tolerance rule.
fn new_validation_rejects<'a>(
    current: &'a [PresetIssue],
    previous: &[PresetIssue],
) -> Vec<&'a PresetIssue> {
    let mut remaining: Vec<&PresetIssue> = previous
        .iter()
        .filter(|prior| prior.severity == ValidationSeverity::Reject)
        .collect();
    let mut new_rejects: Vec<&PresetIssue> = Vec::new();
    for issue in current {
        if issue.severity != ValidationSeverity::Reject {
            continue;
        }
        if !consume_preexisting(issue, &mut remaining) {
            new_rejects.push(issue);
        }
    }
    new_rejects
}

fn finish_validation(current: Vec<PresetIssue>, previous: &[PresetIssue]) -> Result<(), String> {
    for issue in &current {
        if issue.severity == ValidationSeverity::Warn {
            eprintln!("[build-planner] validation warning: {}", issue.message);
        }
    }
    let new_rejects = new_validation_rejects(&current, previous);
    if new_rejects.is_empty() {
        return Ok(());
    }
    let detail = new_rejects
        .iter()
        .map(|issue| issue.message.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    Err(format!("Invalid build preset: {detail}"))
}

/// A single slot→item choice the user confirmed in the loadout picker. The
/// whole candidate is sent so the backend can derive a stable fingerprint.
#[derive(Deserialize, specta::Type)]
pub struct RememberedGearInput {
    pub equip_slot: String,
    pub item: EquippedCandidate,
}

/// The same choice returned to the frontend so the picker can pre-select it.
#[derive(Serialize, specta::Type)]
pub struct RememberedGearSlot {
    pub equip_slot: String,
    #[specta(type = u32)]
    pub item_id: i64,
    /// Item name + rarity + sorted mod signature (non-empty).
    pub fingerprint: String,
    /// User-confirmed augment power override (NULL = infer from report).
    pub augment_power: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
pub struct RememberedGearSkip {
    pub slot: String,
    pub reason: String,
}

#[derive(Debug, Serialize, specta::Type)]
pub struct RememberedGearApplyResult {
    #[specta(type = u32)]
    pub applied: i32,
    pub skipped: Vec<RememberedGearSkip>,
}

// ── Shared read helpers ─────────────────────────────────────────────────────

fn preset_from_conn<C: DbRead + ?Sized>(
    conn: &C,
    preset_id: i64,
) -> Result<Option<BuildPreset>, String> {
    conn.query_row(
        "SELECT id, character_id, name, skill_primary, skill_secondary,
                target_level, target_rarity, notes,
                datetime(created_at), datetime(updated_at)
         FROM build_presets
         WHERE id = ?1",
        [preset_id],
        |row| {
            Ok(BuildPreset {
                id: row.get(0)?,
                character_id: row.get(1)?,
                name: row.get(2)?,
                skill_primary: row.get(3)?,
                skill_secondary: row.get(4)?,
                target_level: row.get(5)?,
                target_rarity: row.get(6)?,
                notes: row.get(7)?,
                created_at: row.get(8)?,
                updated_at: row.get(9)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("Query failed: {e}"))
}

fn mods_from_conn<C: DbRead + ?Sized>(
    conn: &C,
    preset_id: i64,
) -> Result<Vec<BuildPresetMod>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, preset_id, equip_slot, power_name, tier, is_augment, sort_order
         FROM build_preset_mods
         WHERE preset_id = ?1
         ORDER BY equip_slot, sort_order",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;
    let rows = stmt
        .query_map([preset_id], |row| {
            Ok(BuildPresetMod {
                id: row.get(0)?,
                preset_id: row.get(1)?,
                equip_slot: row.get(2)?,
                power_name: row.get(3)?,
                tier: row.get(4)?,
                is_augment: row.get::<_, i32>(5).map(|v| v != 0)?,
                sort_order: row.get(6)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Row parse error: {e}"))
}

fn slot_items_from_conn<C: DbRead + ?Sized>(
    conn: &C,
    preset_id: i64,
) -> Result<Vec<BuildPresetSlotItem>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity,
                is_crafted, is_masterwork, slot_skill_primary, slot_skill_secondary
         FROM build_preset_slot_items
         WHERE preset_id = ?1",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;
    let rows = stmt
        .query_map([preset_id], |row| {
            Ok(BuildPresetSlotItem {
                preset_id: row.get(0)?,
                equip_slot: row.get(1)?,
                item_id: row.get(2)?,
                item_name: row.get(3)?,
                slot_level: row.get(4)?,
                slot_rarity: row.get(5)?,
                is_crafted: row.get::<_, i32>(6).map(|v| v != 0)?,
                is_masterwork: row.get::<_, i32>(7).map(|v| v != 0)?,
                slot_skill_primary: row.get(8)?,
                slot_skill_secondary: row.get(9)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Row parse error: {e}"))
}

fn abilities_from_conn<C: DbRead + ?Sized>(
    conn: &C,
    preset_id: i64,
) -> Result<Vec<BuildPresetAbility>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, preset_id, bar, slot_position, ability_id, ability_name
         FROM build_preset_abilities
         WHERE preset_id = ?1
         ORDER BY bar, slot_position",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;
    let rows = stmt
        .query_map([preset_id], |row| {
            Ok(BuildPresetAbility {
                id: row.get(0)?,
                preset_id: row.get(1)?,
                bar: row.get(2)?,
                slot_position: row.get(3)?,
                ability_id: row.get(4)?,
                ability_name: row.get(5)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Row parse error: {e}"))
}

fn cp_recipes_from_conn<C: DbRead + ?Sized>(
    conn: &C,
    preset_id: i64,
) -> Result<Vec<BuildPresetCpRecipe>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, preset_id, equip_slot, recipe_id, recipe_name, cp_cost,
                effect_type, effect_key, sort_order
         FROM build_preset_cp_recipes
         WHERE preset_id = ?1
         ORDER BY equip_slot, sort_order",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;
    let rows = stmt
        .query_map([preset_id], |row| {
            Ok(BuildPresetCpRecipe {
                id: row.get(0)?,
                preset_id: row.get(1)?,
                equip_slot: row.get(2)?,
                recipe_id: row.get(3)?,
                recipe_name: row.get(4)?,
                cp_cost: row.get(5)?,
                effect_type: row.get(6)?,
                effect_key: row.get(7)?,
                sort_order: row.get(8)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Row parse error: {e}"))
}

fn full_from_conn<C: DbRead + ?Sized>(
    conn: &C,
    preset_id: i64,
) -> Result<Option<BuildPresetFull>, String> {
    let Some(preset) = preset_from_conn(conn, preset_id)? else {
        return Ok(None);
    };
    Ok(Some(BuildPresetFull {
        preset,
        mods: mods_from_conn(conn, preset_id)?,
        slot_items: slot_items_from_conn(conn, preset_id)?,
        abilities: abilities_from_conn(conn, preset_id)?,
        cp_recipes: cp_recipes_from_conn(conn, preset_id)?,
    }))
}

// ── Commands ────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn create_build_preset(
    db: State<'_, DbPool>,
    input: CreateBuildPresetInput,
) -> Result<i64, String> {
    let mut conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin build preset transaction: {e}"))?;
    let identity = CanonicalCharacterIdentity::from_character_id(&*tx, &input.character_id)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
    reconcile_planner_character_identity(&tx, &identity)
        .map_err(|e| format!("Failed to reconcile character identity: {e}"))?;

    tx.execute(
        "INSERT INTO build_presets (character_id, name, skill_primary, skill_secondary, target_level, target_rarity)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        rusqlite::params![
            identity.character_id,
            input.name,
            input.skill_primary,
            input.skill_secondary,
            input.target_level.unwrap_or(90),
            input.target_rarity.as_deref().unwrap_or("Epic"),
        ],
    ).map_err(|e| format!("Failed to create build preset: {e}"))?;

    let id = tx.last_insert_rowid();
    tx.commit()
        .map_err(|e| format!("Failed to commit build preset creation: {e}"))?;
    Ok(id)
}

#[tauri::command]
pub fn get_build_presets(
    db: State<'_, DbPool>,
    character_id: String,
) -> Result<Vec<BuildPreset>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let identity = CanonicalCharacterIdentity::from_character_id(&conn, &character_id)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
    let legacy_id = planner_legacy_fallback_alias(&conn, &identity)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
    let canonical_id = identity.character_id;
    let legacy_id = legacy_id.as_deref().unwrap_or(canonical_id.as_str());

    let mut stmt = conn
        .prepare(
            "SELECT id, character_id, name, skill_primary, skill_secondary,
                target_level, target_rarity, notes,
                datetime(created_at), datetime(updated_at)
         FROM build_presets
         WHERE character_id = ?1 OR character_id = ?2
         ORDER BY updated_at DESC",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map(rusqlite::params![&canonical_id, legacy_id], |row| {
            Ok(BuildPreset {
                id: row.get(0)?,
                character_id: canonical_id.clone(),
                name: row.get(2)?,
                skill_primary: row.get(3)?,
                skill_secondary: row.get(4)?,
                target_level: row.get(5)?,
                target_rarity: row.get(6)?,
                notes: row.get(7)?,
                created_at: row.get(8)?,
                updated_at: row.get(9)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    let mut presets = Vec::new();
    for row in rows {
        presets.push(row.map_err(|e| format!("Row parse error: {e}"))?);
    }
    Ok(presets)
}

/// One IPC round-trip for a preset and all of its child lists, read from a
/// single SQLite snapshot so the planner never renders a mixed revision.
#[tauri::command]
pub fn get_build_preset_full(
    db: State<'_, DbPool>,
    preset_id: i64,
) -> Result<Option<BuildPresetFull>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("Failed to begin read snapshot: {e}"))?;
    let Some(mut full) = full_from_conn(&*tx, preset_id)? else {
        return Ok(None);
    };
    let identity = CanonicalCharacterIdentity::from_character_id(&*tx, &full.preset.character_id)
        .map_err(|e| format!("Failed to resolve preset character identity: {e}"))?;
    full.preset.character_id = identity.character_id;
    Ok(Some(full))
}

/// Core of the aggregate write, kept connection-generic so tests can prove
/// atomicity and validation without a Tauri `State`. Test wrapper with an
/// empty CDN catalog (structural/CP/duplicate checks only).
#[cfg(test)]
fn save_preset_full_in_conn(
    conn: &Connection,
    preset_id: i64,
    input: &SavePresetFullInput,
) -> Result<BuildPresetFull, String> {
    save_preset_full_in_conn_with_catalog(conn, preset_id, input, &GameData::empty())
}

fn save_preset_full_in_conn_with_catalog(
    conn: &Connection,
    preset_id: i64,
    input: &SavePresetFullInput,
    game_data: &GameData,
) -> Result<BuildPresetFull, String> {
    let owner: Option<String> = conn
        .query_row(
            "SELECT character_id FROM build_presets WHERE id = ?1",
            [preset_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Preset lookup failed: {e}"))?;
    let owner = owner.ok_or_else(|| format!("build preset {preset_id} does not exist"))?;
    let owner_identity = CanonicalCharacterIdentity::from_character_id(conn, &owner)
        .map_err(|e| format!("Failed to resolve preset owner identity: {e}"))?;
    let requested_identity =
        CanonicalCharacterIdentity::from_character_id(conn, &input.character_id)
            .map_err(|e| format!("Failed to resolve requested character identity: {e}"))?;
    if owner_identity.character_id != requested_identity.character_id {
        return Err(format!(
            "preset {preset_id} belongs to {owner}, not {}",
            input.character_id
        ));
    }
    reconcile_planner_character_identity(conn, &owner_identity)
        .map_err(|e| format!("Failed to reconcile character identity: {e}"))?;

    // Validate before touching any row. Pre-existing reject issues in the
    // stored preset are tolerated so legacy invalid rows can be repaired by
    // removing the offending child instead of blocking every save.
    let previous = full_from_conn(conn, preset_id)?
        .ok_or_else(|| format!("build preset {preset_id} disappeared during save"))?;
    let current_issues = validate_save_input(input, game_data);
    let previous_issues = validate_build_preset_full(&previous, game_data);
    finish_validation(current_issues, &previous_issues)?;

    // The slot-item PK (preset_id, equip_slot) remains the DB backstop; the
    // surrounding transaction rolls the deletes back on any mid-batch failure.

    conn.execute(
        "DELETE FROM build_preset_slot_items WHERE preset_id = ?1",
        [preset_id],
    )
    .map_err(|e| format!("Failed to clear slot items: {e}"))?;
    conn.execute(
        "DELETE FROM build_preset_mods WHERE preset_id = ?1",
        [preset_id],
    )
    .map_err(|e| format!("Failed to clear mods: {e}"))?;
    conn.execute(
        "DELETE FROM build_preset_abilities WHERE preset_id = ?1",
        [preset_id],
    )
    .map_err(|e| format!("Failed to clear abilities: {e}"))?;
    conn.execute(
        "DELETE FROM build_preset_cp_recipes WHERE preset_id = ?1",
        [preset_id],
    )
    .map_err(|e| format!("Failed to clear CP recipes: {e}"))?;

    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO build_preset_slot_items
                    (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity,
                     is_crafted, is_masterwork, slot_skill_primary, slot_skill_secondary)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )
            .map_err(|e| format!("Failed to prepare slot item insert: {e}"))?;
        for slot in &input.slot_items {
            stmt.execute(rusqlite::params![
                preset_id,
                slot.equip_slot,
                slot.item_id,
                slot.item_name,
                slot.slot_level,
                slot.slot_rarity,
                slot.is_crafted as i32,
                slot.is_masterwork as i32,
                slot.slot_skill_primary,
                slot.slot_skill_secondary,
            ])
            .map_err(|e| format!("Failed to insert slot item: {e}"))?;
        }
    }
    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO build_preset_mods
                    (preset_id, equip_slot, power_name, tier, is_augment, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .map_err(|e| format!("Failed to prepare mod insert: {e}"))?;
        for m in &input.mods {
            stmt.execute(rusqlite::params![
                preset_id,
                m.equip_slot,
                m.power_name,
                m.tier,
                m.is_augment as i32,
                m.sort_order,
            ])
            .map_err(|e| format!("Failed to insert mod: {e}"))?;
        }
    }
    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO build_preset_abilities
                    (preset_id, bar, slot_position, ability_id, ability_name)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .map_err(|e| format!("Failed to prepare ability insert: {e}"))?;
        for a in &input.abilities {
            stmt.execute(rusqlite::params![
                preset_id,
                a.bar,
                a.slot_position,
                a.ability_id,
                a.ability_name,
            ])
            .map_err(|e| format!("Failed to insert ability: {e}"))?;
        }
    }
    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO build_preset_cp_recipes
                    (preset_id, equip_slot, recipe_id, recipe_name, cp_cost,
                     effect_type, effect_key, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .map_err(|e| format!("Failed to prepare CP recipe insert: {e}"))?;
        for r in &input.cp_recipes {
            stmt.execute(rusqlite::params![
                preset_id,
                r.equip_slot,
                r.recipe_id,
                r.recipe_name,
                r.cp_cost,
                r.effect_type,
                r.effect_key,
                r.sort_order,
            ])
            .map_err(|e| format!("Failed to insert CP recipe: {e}"))?;
        }
    }

    conn.execute(
        "UPDATE build_presets
         SET character_id = ?1, name = ?2, skill_primary = ?3, skill_secondary = ?4,
             target_level = ?5, target_rarity = ?6, notes = ?7,
             updated_at = datetime('now')
         WHERE id = ?8",
        rusqlite::params![
            owner_identity.character_id,
            input.name,
            input.skill_primary,
            input.skill_secondary,
            input.target_level,
            input.target_rarity,
            input.notes,
            preset_id,
        ],
    )
    .map_err(|e| format!("Failed to update build preset: {e}"))?;

    full_from_conn(conn, preset_id)?
        .ok_or_else(|| format!("build preset {preset_id} disappeared during save"))
}

/// One IPC call writes the complete preset state in a single `BEGIN IMMEDIATE`
/// transaction and returns the resulting aggregate from the same snapshot.
#[tauri::command]
pub async fn save_preset_full(
    db: State<'_, DbPool>,
    game_data: State<'_, GameDataState>,
    preset_id: i64,
    input: SavePresetFullInput,
) -> Result<BuildPresetFull, String> {
    let data = game_data.read().await;
    let mut conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin aggregate save: {e}"))?;
    let result = save_preset_full_in_conn_with_catalog(&tx, preset_id, &input, &data)?;
    tx.commit()
        .map_err(|e| format!("Failed to commit aggregate save: {e}"))?;
    Ok(result)
}

#[tauri::command]
pub fn delete_build_preset(db: State<'_, DbPool>, preset_id: i64) -> Result<(), String> {
    let conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;

    conn.execute("DELETE FROM build_presets WHERE id = ?1", [preset_id])
        .map_err(|e| format!("Failed to delete build preset: {e}"))?;

    Ok(())
}

// Per-part reads go through get_build_preset_full; the former per-part GET
// commands had no consumer after that refactor and were removed.

// ── Import equipped gear ────────────────────────────────────────────────────

/// A mod pulled from an equipped item's TSys powers (or its imbued augment).
#[derive(Clone, Deserialize, Serialize, specta::Type)]
pub struct EquippedGearMod {
    pub power_name: String,
    pub tier: Option<i32>,
    pub is_augment: bool,
}

/// One candidate item that could be worn in a given planner slot.
///
/// The Storage report has no "currently equipped" flag — worn gear and spare
/// equippables are both just inventory items with an equip slot. We surface every
/// candidate per slot (best-first) so the user confirms the loadout, and expose the
/// two signals that hint at which is actually worn: `is_worn` (the item has a
/// durability value, i.e. it has been used) and `is_attuned` (bound to this character).
#[derive(Clone, Deserialize, Serialize, specta::Type)]
pub struct EquippedCandidate {
    #[specta(type = u32)]
    pub item_id: i64,
    pub item_name: Option<String>,
    pub slot_level: i32,
    pub slot_rarity: String,
    pub is_crafted: bool,
    pub is_worn: bool,
    pub is_attuned: bool,
    pub mods: Vec<EquippedGearMod>,
    /// True when the mod list does not match the expected shape (missing augment
    /// flag, imbue conflict, powers a planner slot cannot display, or no power
    /// removal yields a valid regular split/skill-cap shape), so the picker asks
    /// for manual review instead of guessing.
    pub augment_uncertain: bool,
    /// True when more than one power removal yields a legal crafted
    /// distribution or satisfies the validator caps. The picker keeps the
    /// item selectable and asks the user to confirm the pre-selected augment.
    pub augment_ambiguous: bool,
}

/// All candidate items for one build-planner slot, ordered best-guess first.
#[derive(Serialize, specta::Type)]
pub struct EquippedSlotCandidates {
    /// Build-planner slot id (e.g. "Belt", not the game's "Waist").
    pub equip_slot: String,
    pub candidates: Vec<EquippedCandidate>,
}

/// Map a game equipment-slot name to the build planner's slot id.
/// Slots the planner doesn't model (mount, banner, saddle…) return None.
fn planner_slot_for(game_slot: &str) -> Option<&'static str> {
    Some(match game_slot {
        "Head" => "Head",
        "Chest" => "Chest",
        "Legs" => "Legs",
        "Hands" => "Hands",
        "Feet" => "Feet",
        "MainHand" => "MainHand",
        "OffHand" => "OffHand",
        "Ring" => "Ring",
        "Necklace" => "Necklace",
        "Waist" => "Belt",
        "Racial" => "Racial",
        _ => return None,
    })
}

fn rarity_rank(rarity: &str) -> i32 {
    match rarity {
        "Uncommon" => 1,
        "Rare" => 2,
        "Exceptional" => 3,
        "Epic" => 4,
        "Legendary" => 5,
        _ => 0, // Common / unknown
    }
}

/// Base mod slots by rarity, mirroring `RARITY_DEFS` in `src/types/buildPlanner.ts`.
/// An augmented item carries exactly one extra power in the report's
/// `TSysPowers` list; the game does not expose a separate field for it.
fn base_mod_count(rarity: &str) -> Option<usize> {
    match rarity {
        "Common" => Some(0),
        "Uncommon" | "Rare" | "Exceptional" => Some(3),
        "Epic" => Some(4),
        "Legendary" => Some(5),
        _ => None,
    }
}

/// Base mod capacity by slot and rarity, mirroring `getSlotModCapacity` in TS.
/// Belts cap at Uncommon with exactly one slot (Common: zero); every other
/// slot keeps the rarity's `base_mod_count` (Uncommon stays 3).
fn slot_mod_capacity(slot: &str, rarity: &str) -> Option<usize> {
    if slot == "Belt" {
        return match rarity {
            "Common" => Some(0),
            "Uncommon" | "Rare" | "Exceptional" | "Epic" | "Legendary" => Some(1),
            _ => None,
        };
    }
    base_mod_count(rarity)
}

/// Infer a candidate's rarity when a legacy/partial snapshot row has no
/// reported rarity. The report rarity is authoritative when present; assuming
/// Epic for a missing value would give Legendary items only 4 mod slots and
/// flag their 5 regular mods as over-capacity, so recover the minimum rarity
/// consistent with the row's mod shape instead.
fn infer_equipped_rarity(
    planner_slot: &str,
    is_augmented: bool,
    tsys_powers: Option<&str>,
    imbue_power: Option<&str>,
) -> &'static str {
    if planner_slot == "Belt" {
        return "Uncommon";
    }
    if planner_slot == "Racial" {
        return "Common";
    }
    use super::inventory_commands::TsysPower;
    let power_count = tsys_powers
        .and_then(|json| serde_json::from_str::<Vec<TsysPower>>(json).ok())
        .map_or(0, |powers| powers.len());
    let has_imbue = imbue_power.is_some_and(|power| !power.is_empty());
    let regular_mods = if has_imbue {
        // An explicit imbue is a separate augment on top of the regular mods.
        power_count
    } else if is_augmented && power_count > 0 {
        // `IsAugmented` items include their augment in `TSysPowers`.
        power_count - 1
    } else {
        power_count
    };
    if regular_mods >= 5 {
        "Legendary"
    } else if regular_mods == 4 {
        "Epic"
    } else {
        "Uncommon"
    }
}

/// Skill pool used to check the crafted two-skill split for augment detection.
/// Generic/Endurance pools count as pools here (unlike the validator's filler
/// rule), matching how crafted items are balanced across their two crystals.
fn augment_balance_pool(game_data: &GameData, power_name: &str) -> Option<String> {
    let Some(Some(skill)) = resolve_power_skill(game_data, power_name) else {
        return None;
    };
    let trimmed = skill.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("Unknown") {
        None
    } else if trimmed.eq_ignore_ascii_case("AnySkill") || trimmed.eq_ignore_ascii_case("Any Skill")
    {
        Some("AnySkill".to_string())
    } else {
        Some(trimmed.to_string())
    }
}

/// Whether removing `augment_index` leaves the crafted two-pool balance the
/// game generates for a regular mod set (3/2 on Legendary, 2/2 on Epic, 2/1
/// on 3-mod rarities). Unresolved powers cannot prove balance.
fn regular_mod_balance_valid(
    game_data: &GameData,
    mods: &[EquippedGearMod],
    augment_index: usize,
    base: usize,
) -> bool {
    if base == 0 || mods.len() != base + 1 {
        return false;
    }
    let mut pools: BTreeMap<String, i64> = BTreeMap::new();
    for (index, item) in mods.iter().enumerate() {
        if index == augment_index {
            continue;
        }
        let Some(pool) = augment_balance_pool(game_data, &item.power_name) else {
            return false;
        };
        *pools.entry(pool).or_insert(0) += 1;
    }
    if pools.len() != 2 || pools.values().sum::<i64>() != base as i64 {
        return false;
    }
    let max_side = base.div_ceil(2) as i64;
    pools.values().all(|count| *count <= max_side) && pools.values().any(|count| *count == max_side)
}

/// Validator-level regular mod distribution check (max two combat skills,
/// max `MAX_MODS_PER_SKILL` per skill; generic/unknown fillers ignored).
fn regular_mod_distribution_valid(
    game_data: &GameData,
    mods: &[EquippedGearMod],
    augment_index: usize,
) -> bool {
    let mut skill_counts: BTreeMap<String, i64> = BTreeMap::new();
    for (index, item) in mods.iter().enumerate() {
        if index == augment_index {
            continue;
        }
        if let Some(Some(skill)) = resolve_power_skill(game_data, &item.power_name)
            && !is_generic_skill_name(Some(&skill))
        {
            *skill_counts.entry(skill).or_insert(0) += 1;
        }
    }
    skill_counts.len() <= 2
        && skill_counts
            .values()
            .all(|count| *count <= MAX_MODS_PER_SKILL as i64)
}

/// Pick the power that represents the item's augment. The report has no
/// explicit augment position (post-augment transmutes can leave a regular mod
/// after the augment), so prefer the latest power whose removal leaves a
/// game-balanced 3/2 (or 2/2 / 2/1) regular split, then the latest power whose
/// removal satisfies validator skill caps. Returns `None` when no removal
/// yields a legal shape so the caller flags the fallback for manual review.
fn choose_equipped_augment_index(
    game_data: &GameData,
    mods: &[EquippedGearMod],
    base: usize,
) -> Option<(usize, bool)> {
    let balanced: Vec<usize> = (0..mods.len())
        .rev()
        .filter(|&index| regular_mod_balance_valid(game_data, mods, index, base))
        .collect();
    if !balanced.is_empty() {
        return Some((balanced[0], balanced.len() > 1));
    }
    let capped: Vec<usize> = (0..mods.len())
        .rev()
        .filter(|&index| regular_mod_distribution_valid(game_data, mods, index))
        .collect();
    if !capped.is_empty() {
        return Some((capped[0], capped.len() > 1));
    }
    None
}

/// Translate one stored item row's power fields into planner mods.
/// Returns `(mods, uncertain)`: uncertain means the report claims an augment
/// but its position could not be proven, so the caller must flag the item.
#[cfg(test)]
fn classify_equipped_mods_with_catalog(
    planner_slot: &str,
    is_augmented: bool,
    tsys_powers: Option<&str>,
    imbue_power: Option<&str>,
    imbue_tier: Option<i64>,
    rarity: &str,
    game_data: &GameData,
) -> (Vec<EquippedGearMod>, bool) {
    let (mods, uncertain, _) = classify_equipped_mods_detailed(
        planner_slot,
        is_augmented,
        tsys_powers,
        imbue_power,
        imbue_tier,
        rarity,
        game_data,
    );
    (mods, uncertain)
}

fn classify_equipped_mods_detailed(
    planner_slot: &str,
    is_augmented: bool,
    tsys_powers: Option<&str>,
    imbue_power: Option<&str>,
    imbue_tier: Option<i64>,
    rarity: &str,
    game_data: &GameData,
) -> (Vec<EquippedGearMod>, bool, bool) {
    use super::inventory_commands::TsysPower;

    let mut mods = Vec::new();
    if let Some(json) = tsys_powers
        && let Ok(powers) = serde_json::from_str::<Vec<TsysPower>>(json)
    {
        for p in powers {
            mods.push(EquippedGearMod {
                power_name: p.power,
                tier: Some(p.tier as i32),
                is_augment: false,
            });
        }
    }

    // `TSysImbuePower` is an explicit augment signal; it wins over the count
    // heuristic. If both signals exist, surface the conflict to the user.
    if let Some(imbue) = imbue_power
        && !imbue.is_empty()
    {
        let uncertain = match slot_mod_capacity(planner_slot, rarity) {
            Some(base) if base > 0 => mods.len() > base,
            // Common has zero mod slots in the planner; an imbue alone is not
            // a confidently displayable augment shape.
            _ => true,
        };
        mods.push(EquippedGearMod {
            power_name: imbue.to_string(),
            tier: imbue_tier.map(|t| t as i32),
            is_augment: true,
        });
        return (mods, uncertain, false);
    }

    if !is_augmented {
        // Legacy rows can omit IsAugmented. An over-full item still has an
        // unaccounted augment, so flag it instead of importing a wrong mod list.
        let uncertain =
            slot_mod_capacity(planner_slot, rarity).is_some_and(|base| mods.len() > base);
        return (mods, uncertain, false);
    }
    // Belts and fixed-effect slots have no augment slot: keep every reported
    // power as a regular mod (legacy over-capacity rows stay visible/removable)
    // and flag the odd shape instead of inventing an augment.
    if planner_slot == "Belt" || planner_slot == "Racial" {
        return (mods, true, false);
    }
    match slot_mod_capacity(planner_slot, rarity) {
        Some(base) if base > 0 && mods.len() == base + 1 => {
            match choose_equipped_augment_index(game_data, &mods, base) {
                Some((augment_index, ambiguous)) => {
                    mods[augment_index].is_augment = true;
                    (mods, false, ambiguous)
                }
                // Odd/legacy shapes stay visible with the last power marked,
                // but are flagged uncertain so the picker asks for review.
                None => {
                    let last = mods.len().saturating_sub(1);
                    mods[last].is_augment = true;
                    (mods, true, false)
                }
            }
        }
        _ => (mods, true, false),
    }
}

#[cfg(test)]
fn classify_equipped_mods(
    planner_slot: &str,
    is_augmented: bool,
    tsys_powers: Option<&str>,
    imbue_power: Option<&str>,
    imbue_tier: Option<i64>,
    rarity: &str,
) -> (Vec<EquippedGearMod>, bool) {
    classify_equipped_mods_with_catalog(
        planner_slot,
        is_augmented,
        tsys_powers,
        imbue_power,
        imbue_tier,
        rarity,
        &GameData::empty(),
    )
}

/// Strip mods a planner slot cannot display. Belts have no augment slot; Racial
/// items have no mod slots at all. Anything stripped — and Common on a normal
/// equipment slot, which the planner cannot represent — is surfaced as
/// uncertainty so the picker asks for manual review instead of hiding state.
fn mods_for_planner_slot(
    planner_slot: &str,
    rarity: &str,
    mut mods: Vec<EquippedGearMod>,
    mut uncertain: bool,
    mut ambiguous: bool,
) -> (Vec<EquippedGearMod>, bool, bool) {
    if planner_slot == "Belt" {
        let before = mods.len();
        mods.retain(|m| !m.is_augment);
        uncertain |= mods.len() != before;
    } else if planner_slot == "Racial" && !mods.is_empty() {
        mods.clear();
        uncertain = true;
    }
    if !matches!(planner_slot, "Belt" | "Racial") && rarity == "Common" {
        uncertain = true;
    }
    if uncertain {
        ambiguous = false;
    }
    (mods, uncertain, ambiguous)
}

/// Stable identity for an owned copy: type id, name, rarity and a sorted mod
/// signature. Two copies of the same type with different mods no longer collide.
fn gear_fingerprint(item: &EquippedCandidate) -> String {
    let mut mods: Vec<String> = item
        .mods
        .iter()
        .map(|m| {
            format!(
                "{}:{}:{}",
                m.power_name,
                m.tier.map(|t| t.to_string()).unwrap_or_default(),
                if m.is_augment { 1 } else { 0 }
            )
        })
        .collect();
    mods.sort();
    format!(
        "{}|{}|{}|{}",
        item.item_id,
        item.item_name.as_deref().unwrap_or(""),
        item.slot_rarity,
        mods.join(",")
    )
}

fn classify_mods_for_rarity(
    planner_slot: &str,
    rarity: &str,
    is_augmented: bool,
    tsys_powers: Option<&str>,
    imbue_power: Option<&str>,
    imbue_tier: Option<i64>,
    game_data: &GameData,
) -> (Vec<EquippedGearMod>, bool, bool) {
    let (classified_mods, augment_uncertain, augment_ambiguous) = classify_equipped_mods_detailed(
        planner_slot,
        is_augmented,
        tsys_powers,
        imbue_power,
        imbue_tier,
        rarity,
        game_data,
    );
    mods_for_planner_slot(
        planner_slot,
        rarity,
        classified_mods,
        augment_uncertain,
        augment_ambiguous,
    )
}

fn equipped_candidates_from_conn_with_catalog(
    conn: &impl DbRead,
    character_name: &str,
    server_name: Option<&str>,
    game_data: &GameData,
) -> Result<Vec<EquippedSlotCandidates>, String> {
    use std::collections::HashMap;

    // Latest snapshot id for this character. When scoped to a resolved real
    // server, prefer that server's latest snapshot, then fall back to the
    // latest non-real/Unknown-server snapshot for the character (unique-user
    // server resolution with only Unknown snapshots is valid). Other real
    // servers are never borrowed.
    let snapshot_id: Option<i64> = if let Some(server) = server_name {
        let exact: Option<i64> = conn
            .query_row(
                "SELECT id FROM character_item_snapshots
                 WHERE character_name = ?1 AND TRIM(server_name, ' ' || char(9) || char(10) || char(13) || char(11) || char(12)) = ?2
                 ORDER BY snapshot_timestamp DESC, id DESC LIMIT 1",
                rusqlite::params![character_name, server],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Snapshot lookup failed: {e}"))?;
        match exact {
            Some(id) => Some(id),
            None => conn
                .query_row(
                    "SELECT id FROM character_item_snapshots
                     WHERE character_name = ?1
                       AND (TRIM(server_name, ' ' || char(9) || char(10) || char(13) || char(11) || char(12)) = '' OR LOWER(TRIM(server_name, ' ' || char(9) || char(10) || char(13) || char(11) || char(12))) = 'unknown')
                     ORDER BY snapshot_timestamp DESC, id DESC LIMIT 1",
                    rusqlite::params![character_name],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| format!("Snapshot lookup failed: {e}"))?,
        }
    } else {
        conn.query_row(
            "SELECT id FROM character_item_snapshots
             WHERE character_name = ?1
             ORDER BY snapshot_timestamp DESC, id DESC LIMIT 1",
            rusqlite::params![character_name],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Snapshot lookup failed: {e}"))?
    };

    let Some(snapshot_id) = snapshot_id else {
        return Ok(Vec::new());
    };

    let mut stmt = conn
        .prepare(
            "SELECT type_id, item_name, rarity, slot, level, is_crafted,
                tsys_powers, tsys_imbue_power, tsys_imbue_power_tier,
                durability, attuned_to, is_augmented
         FROM character_snapshot_items
            WHERE item_snapshot_id = ?1
            AND slot IS NOT NULL
            AND (storage_vault IS NULL OR storage_vault = '')",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    struct RawRow {
        type_id: i64,
        item_name: Option<String>,
        rarity: Option<String>,
        slot: String,
        level: Option<i64>,
        is_crafted: bool,
        tsys_powers: Option<String>,
        imbue_power: Option<String>,
        imbue_tier: Option<i64>,
        durability: Option<f64>,
        attuned_to: Option<String>,
        is_augmented: bool,
    }

    let rows = stmt
        .query_map([snapshot_id], |row| {
            Ok(RawRow {
                type_id: row.get(0)?,
                item_name: row.get(1)?,
                rarity: row.get(2)?,
                slot: row.get(3)?,
                level: row.get(4)?,
                is_crafted: row.get::<_, i32>(5).map(|v| v != 0)?,
                tsys_powers: row.get(6)?,
                imbue_power: row.get(7)?,
                imbue_tier: row.get(8)?,
                durability: row.get(9)?,
                attuned_to: row.get(10)?,
                is_augmented: row
                    .get::<_, Option<i32>>(11)?
                    .map(|v| v != 0)
                    .unwrap_or(false),
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    let mut by_slot: HashMap<&'static str, Vec<EquippedCandidate>> = HashMap::new();

    for row in rows {
        let row = row.map_err(|e| format!("Row parse error: {e}"))?;
        let Some(planner_slot) = planner_slot_for(&row.slot) else {
            continue;
        };

        let slot_rarity = match row.rarity.as_deref() {
            Some(rarity) if !rarity.is_empty() => rarity.to_string(),
            _ => infer_equipped_rarity(
                planner_slot,
                row.is_augmented,
                row.tsys_powers.as_deref(),
                row.imbue_power.as_deref(),
            )
            .to_string(),
        };
        let slot_level = row.level.unwrap_or(90) as i32;
        let is_attuned = row
            .attuned_to
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(character_name));

        let (mods, augment_uncertain, augment_ambiguous) = classify_mods_for_rarity(
            planner_slot,
            &slot_rarity,
            row.is_augmented,
            row.tsys_powers.as_deref(),
            row.imbue_power.as_deref(),
            row.imbue_tier,
            game_data,
        );
        by_slot
            .entry(planner_slot)
            .or_default()
            .push(EquippedCandidate {
                item_id: row.type_id,
                item_name: row.item_name,
                slot_level,
                slot_rarity,
                is_crafted: row.is_crafted,
                is_worn: row.durability.is_some(),
                is_attuned,
                mods,
                augment_uncertain,
                augment_ambiguous,
            });
    }

    let mut out: Vec<EquippedSlotCandidates> = by_slot
        .into_iter()
        .map(|(slot, mut candidates)| {
            candidates.sort_by(|a, b| {
                let key = |c: &EquippedCandidate| {
                    (
                        c.is_worn,
                        c.is_attuned,
                        c.slot_level,
                        rarity_rank(&c.slot_rarity),
                        c.mods.len() as i32,
                    )
                };
                key(b).cmp(&key(a))
            });
            EquippedSlotCandidates {
                equip_slot: slot.to_string(),
                candidates,
            }
        })
        .collect();
    out.sort_by(|a, b| a.equip_slot.cmp(&b.equip_slot));
    Ok(out)
}

#[cfg(test)]
fn equipped_candidates_from_conn(
    conn: &impl DbRead,
    character_name: &str,
    server_name: Option<&str>,
) -> Result<Vec<EquippedSlotCandidates>, String> {
    equipped_candidates_from_conn_with_catalog(
        conn,
        character_name,
        server_name,
        &GameData::empty(),
    )
}

fn equipped_gear_candidates_with_remembered(
    conn: &impl DbRead,
    character_name: &str,
    server_name: Option<&str>,
    game_data: &GameData,
) -> Result<Vec<EquippedSlotCandidates>, String> {
    let identity = CanonicalCharacterIdentity::resolve(conn, character_name, server_name)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
    let snapshot_scope = real_server_name(&identity.server_name);
    let mut slot_candidates = equipped_candidates_from_conn_with_catalog(
        conn,
        &identity.character_name,
        snapshot_scope,
        game_data,
    )?;
    let remembered = remembered_gear_for_identity(conn, &identity)?;
    for row in &remembered {
        if let Some(slot) = slot_candidates
            .iter_mut()
            .find(|slot| slot.equip_slot == row.equip_slot)
        {
            apply_remembered_augment_override(&mut slot.candidates, row);
        }
    }
    Ok(slot_candidates)
}

/// Collect every equippable item from the character's latest items snapshot,
/// grouped by build-planner slot, for the "Import Equipped" loadout picker.
///
/// Equipped/equippable items are those with an equip slot and no storage vault
/// (worn or carried, not stashed in a chest). The report can't tell worn gear from
/// spares, so we return all candidates per slot ordered best-guess first
/// (worn → attuned → level → rarity → mod count) and let the user confirm.
#[tauri::command]
pub async fn get_equipped_gear_candidates(
    db: State<'_, DbPool>,
    game_data: State<'_, GameDataState>,
    character_name: String,
    server_name: Option<String>,
) -> Result<Vec<EquippedSlotCandidates>, String> {
    let data = game_data.read().await;
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    equipped_gear_candidates_with_remembered(&conn, &character_name, server_name.as_deref(), &data)
}

/// Resolve the canonical build-planner identity for a character scope. The
/// frontend waits for this before loading or writing planner rows so it never
/// invents a `Name@Unknown` key or guesses among server scopes.
#[tauri::command]
pub fn resolve_build_planner_character_identity(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: Option<String>,
) -> Result<CanonicalCharacterIdentity, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    CanonicalCharacterIdentity::resolve(&conn, &character_name, server_name.as_deref())
        .map_err(|e| format!("Failed to resolve character identity: {e}"))
}

// ── Ability bar / CP recipe persistence ────────────────────────────────────
// (Reads via get_build_preset_full; writes via save_preset_full.)

/// Clone a build preset and all its associated data (mods, slot items, abilities, CP recipes).
#[tauri::command]
pub fn clone_build_preset(
    db: State<'_, DbPool>,
    preset_id: i64,
    new_name: String,
) -> Result<i64, String> {
    let mut conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let conn = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;

    // Get the source preset
    let source = conn
        .query_row(
            "SELECT character_id, skill_primary, skill_secondary, target_level, target_rarity, notes
             FROM build_presets WHERE id = ?1",
            [preset_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i32>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            },
        )
        .map_err(|e| format!("Source preset not found: {e}"))?;

    let (character_id, skill_primary, skill_secondary, target_level, target_rarity, notes) = source;
    let source_identity = CanonicalCharacterIdentity::from_character_id(&*conn, &character_id)
        .map_err(|e| format!("Failed to resolve source character identity: {e}"))?;
    reconcile_planner_character_identity(&conn, &source_identity)
        .map_err(|e| format!("Failed to reconcile character identity: {e}"))?;
    let character_id = source_identity.character_id;

    // Create the new preset
    conn.execute(
        "INSERT INTO build_presets (character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![character_id, new_name, skill_primary, skill_secondary, target_level, target_rarity, notes],
    )
    .map_err(|e| format!("Failed to create cloned preset: {e}"))?;

    let new_id = conn.last_insert_rowid();

    // Clone mods
    conn.execute(
        "INSERT INTO build_preset_mods (preset_id, equip_slot, power_name, tier, is_augment, sort_order)
         SELECT ?1, equip_slot, power_name, tier, is_augment, sort_order
         FROM build_preset_mods WHERE preset_id = ?2",
        rusqlite::params![new_id, preset_id],
    )
    .map_err(|e| format!("Failed to clone mods: {e}"))?;

    // Clone slot items
    conn.execute(
        "INSERT INTO build_preset_slot_items (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork, slot_skill_primary, slot_skill_secondary)
         SELECT ?1, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork, slot_skill_primary, slot_skill_secondary
         FROM build_preset_slot_items WHERE preset_id = ?2",
        rusqlite::params![new_id, preset_id],
    )
    .map_err(|e| format!("Failed to clone slot items: {e}"))?;

    // Clone abilities
    conn.execute(
        "INSERT INTO build_preset_abilities (preset_id, bar, slot_position, ability_id, ability_name)
         SELECT ?1, bar, slot_position, ability_id, ability_name
         FROM build_preset_abilities WHERE preset_id = ?2",
        rusqlite::params![new_id, preset_id],
    )
    .map_err(|e| format!("Failed to clone abilities: {e}"))?;

    // Clone CP recipes
    conn.execute(
        "INSERT INTO build_preset_cp_recipes (preset_id, equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order)
         SELECT ?1, equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order
         FROM build_preset_cp_recipes WHERE preset_id = ?2",
        rusqlite::params![new_id, preset_id],
    )
    .map_err(|e| format!("Failed to clone CP recipes: {e}"))?;

    conn.commit()
        .map_err(|e| format!("Failed to commit transaction: {e}"))?;
    Ok(new_id)
}

// ── Import/Export Commands ─────────────────────────────────────────────────

/// Portable build format for sharing between players
#[derive(Serialize, Deserialize)]
struct ExportedBuild {
    version: u32,
    name: String,
    skill_primary: Option<String>,
    skill_secondary: Option<String>,
    target_level: i32,
    target_rarity: String,
    notes: Option<String>,
    mods: Vec<ExportedMod>,
    slot_items: Vec<ExportedSlotItem>,
    abilities: Vec<ExportedAbility>,
    cp_recipes: Vec<ExportedCpRecipe>,
}

#[derive(Serialize, Deserialize)]
struct ExportedMod {
    equip_slot: String,
    power_name: String,
    tier: Option<i32>,
    is_augment: bool,
    sort_order: i32,
}

#[derive(Serialize, Deserialize)]
struct ExportedSlotItem {
    equip_slot: String,
    item_id: i64,
    item_name: Option<String>,
    slot_level: i32,
    slot_rarity: String,
    is_crafted: bool,
    is_masterwork: bool,
    slot_skill_primary: Option<String>,
    slot_skill_secondary: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct ExportedAbility {
    bar: String,
    slot_position: i32,
    ability_id: i64,
    ability_name: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct ExportedCpRecipe {
    equip_slot: String,
    recipe_id: i64,
    recipe_name: Option<String>,
    cp_cost: i32,
    effect_type: String,
    effect_key: String,
    sort_order: i32,
}

#[tauri::command]
pub fn export_build_preset(db: State<'_, DbPool>, preset_id: i64) -> Result<String, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    // One read snapshot for header + all children: a save committing between
    // the five reads would otherwise export a mixed revision.
    let tx = conn
        .transaction()
        .map_err(|e| format!("Failed to begin read snapshot: {e}"))?;
    export_build_preset_in_conn(&*tx, preset_id)
}

/// Core of the export, kept connection-generic so a test can pin that the
/// exported code carries every child row the aggregate write stored.
fn export_build_preset_in_conn<C: DbRead + ?Sized>(
    conn: &C,
    preset_id: i64,
) -> Result<String, String> {
    let (name, skill_primary, skill_secondary, target_level, target_rarity, notes) = conn
        .query_row(
            "SELECT name, skill_primary, skill_secondary, target_level, target_rarity, notes
             FROM build_presets WHERE id = ?1",
            [preset_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i32>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            },
        )
        .map_err(|e| format!("Preset not found: {e}"))?;

    let mut stmt = conn
        .prepare("SELECT equip_slot, power_name, tier, is_augment, sort_order FROM build_preset_mods WHERE preset_id = ?1 ORDER BY equip_slot, sort_order")
        .map_err(|e| format!("Failed to query mods: {e}"))?;
    let mods: Vec<ExportedMod> = stmt
        .query_map([preset_id], |row| {
            Ok(ExportedMod {
                equip_slot: row.get(0)?,
                power_name: row.get(1)?,
                tier: row.get(2)?,
                is_augment: row.get::<_, i32>(3).map(|v| v != 0)?,
                sort_order: row.get(4)?,
            })
        })
        .map_err(|e| format!("Mod query failed: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Mod parse error: {e}"))?;

    let mut stmt = conn
        .prepare("SELECT equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork, slot_skill_primary, slot_skill_secondary FROM build_preset_slot_items WHERE preset_id = ?1")
        .map_err(|e| format!("Failed to query slot items: {e}"))?;
    let slot_items: Vec<ExportedSlotItem> = stmt
        .query_map([preset_id], |row| {
            Ok(ExportedSlotItem {
                equip_slot: row.get(0)?,
                item_id: row.get(1)?,
                item_name: row.get(2)?,
                slot_level: row.get(3)?,
                slot_rarity: row.get(4)?,
                is_crafted: row.get::<_, i32>(5).map(|v| v != 0)?,
                is_masterwork: row.get::<_, i32>(6).map(|v| v != 0)?,
                slot_skill_primary: row.get(7)?,
                slot_skill_secondary: row.get(8)?,
            })
        })
        .map_err(|e| format!("Slot item query failed: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Slot item parse error: {e}"))?;

    let mut stmt = conn
        .prepare("SELECT bar, slot_position, ability_id, ability_name FROM build_preset_abilities WHERE preset_id = ?1 ORDER BY bar, slot_position")
        .map_err(|e| format!("Failed to query abilities: {e}"))?;
    let abilities: Vec<ExportedAbility> = stmt
        .query_map([preset_id], |row| {
            Ok(ExportedAbility {
                bar: row.get(0)?,
                slot_position: row.get(1)?,
                ability_id: row.get(2)?,
                ability_name: row.get(3)?,
            })
        })
        .map_err(|e| format!("Ability query failed: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Ability parse error: {e}"))?;

    let mut stmt = conn
        .prepare("SELECT equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order FROM build_preset_cp_recipes WHERE preset_id = ?1 ORDER BY equip_slot, sort_order")
        .map_err(|e| format!("Failed to query CP recipes: {e}"))?;
    let cp_recipes: Vec<ExportedCpRecipe> = stmt
        .query_map([preset_id], |row| {
            Ok(ExportedCpRecipe {
                equip_slot: row.get(0)?,
                recipe_id: row.get(1)?,
                recipe_name: row.get(2)?,
                cp_cost: row.get(3)?,
                effect_type: row.get(4)?,
                effect_key: row.get(5)?,
                sort_order: row.get(6)?,
            })
        })
        .map_err(|e| format!("CP recipe query failed: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("CP recipe parse error: {e}"))?;

    let exported = ExportedBuild {
        version: 1,
        name,
        skill_primary,
        skill_secondary,
        target_level,
        target_rarity,
        notes,
        mods,
        slot_items,
        abilities,
        cp_recipes,
    };

    let json = serde_json::to_string(&exported).map_err(|e| format!("Serialization error: {e}"))?;
    Ok(BASE64.encode(json.as_bytes()))
}

#[tauri::command]
pub async fn import_build_preset(
    db: State<'_, DbPool>,
    game_data: State<'_, GameDataState>,
    character_id: String,
    encoded: String,
) -> Result<i64, String> {
    let json_bytes = BASE64
        .decode(encoded.trim())
        .map_err(|e| format!("Invalid build code: {e}"))?;
    let json_str = String::from_utf8(json_bytes).map_err(|e| format!("Invalid UTF-8: {e}"))?;
    let build: ExportedBuild =
        serde_json::from_str(&json_str).map_err(|e| format!("Invalid build data: {e}"))?;

    if build.version != 1 {
        return Err(format!(
            "Unsupported build version {} (this app supports version 1)",
            build.version
        ));
    }

    {
        let data = game_data.read().await;
        let issues = validate_exported_build(&build, &data);
        finish_validation(issues, &[])?;
    }

    let mut conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let conn = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;

    let identity = CanonicalCharacterIdentity::from_character_id(&*conn, &character_id)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
    reconcile_planner_character_identity(&conn, &identity)
        .map_err(|e| format!("Failed to reconcile character identity: {e}"))?;
    conn.execute(
        "INSERT INTO build_presets (character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            identity.character_id,
            build.name,
            build.skill_primary,
            build.skill_secondary,
            build.target_level,
            build.target_rarity,
            build.notes,
        ],
    )
    .map_err(|e| format!("Failed to create preset: {e}"))?;

    let new_id = conn.last_insert_rowid();

    {
        let mut stmt = conn
            .prepare("INSERT INTO build_preset_mods (preset_id, equip_slot, power_name, tier, is_augment, sort_order) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
            .map_err(|e| format!("Failed to prepare mod insert: {e}"))?;
        for m in &build.mods {
            stmt.execute(rusqlite::params![
                new_id,
                m.equip_slot,
                m.power_name,
                m.tier,
                m.is_augment as i32,
                m.sort_order
            ])
            .map_err(|e| format!("Failed to insert mod: {e}"))?;
        }
    }

    {
        let mut stmt = conn
            .prepare("INSERT INTO build_preset_slot_items (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork, slot_skill_primary, slot_skill_secondary) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)")
            .map_err(|e| format!("Failed to prepare slot item insert: {e}"))?;
        for si in &build.slot_items {
            stmt.execute(rusqlite::params![
                new_id,
                si.equip_slot,
                si.item_id,
                si.item_name,
                si.slot_level,
                si.slot_rarity,
                si.is_crafted as i32,
                si.is_masterwork as i32,
                si.slot_skill_primary,
                si.slot_skill_secondary
            ])
            .map_err(|e| format!("Failed to insert slot item: {e}"))?;
        }
    }

    {
        let mut stmt = conn
            .prepare("INSERT INTO build_preset_abilities (preset_id, bar, slot_position, ability_id, ability_name) VALUES (?1, ?2, ?3, ?4, ?5)")
            .map_err(|e| format!("Failed to prepare ability insert: {e}"))?;
        for a in &build.abilities {
            stmt.execute(rusqlite::params![
                new_id,
                a.bar,
                a.slot_position,
                a.ability_id,
                a.ability_name
            ])
            .map_err(|e| format!("Failed to insert ability: {e}"))?;
        }
    }

    {
        let mut stmt = conn
            .prepare("INSERT INTO build_preset_cp_recipes (preset_id, equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")
            .map_err(|e| format!("Failed to prepare CP recipe insert: {e}"))?;
        for r in &build.cp_recipes {
            stmt.execute(rusqlite::params![
                new_id,
                r.equip_slot,
                r.recipe_id,
                r.recipe_name,
                r.cp_cost,
                r.effect_type,
                r.effect_key,
                r.sort_order
            ])
            .map_err(|e| format!("Failed to insert CP recipe: {e}"))?;
        }
    }

    conn.commit()
        .map_err(|e| format!("Failed to commit transaction: {e}"))?;
    Ok(new_id)
}

// ── Remembered gear ─────────────────────────────────────────────────────────

/// Apply a remembered augment-power override to matching candidate copies for
/// one slot. The stored fingerprint was computed with this override, so for
/// each copy sharing the remembered item id try every mod index carrying the
/// remembered power, marking only that index augment, and adopt the clone only
/// when its recomputed fingerprint equals the remembered one. Trying each index
/// preserves a legal same-power regular+augment shape; unmatched copies and
/// powers no longer on the item stay untouched.
fn apply_remembered_augment_override(
    candidates: &mut [EquippedCandidate],
    remembered: &RememberedGearSlot,
) {
    let Some(augment_power) = remembered
        .augment_power
        .as_deref()
        .filter(|power| !power.is_empty())
    else {
        return;
    };
    for candidate in candidates {
        if candidate.item_id != remembered.item_id {
            continue;
        }
        let mut adopted = None;
        for augment_index in 0..candidate.mods.len() {
            if candidate.mods[augment_index].power_name != augment_power {
                continue;
            }
            let mut trial = candidate.clone();
            for (index, mod_row) in trial.mods.iter_mut().enumerate() {
                mod_row.is_augment = index == augment_index;
            }
            if gear_fingerprint(&trial) == remembered.fingerprint {
                adopted = Some(trial);
                break;
            }
        }
        if let Some(mut rewritten) = adopted {
            rewritten.augment_uncertain = false;
            rewritten.augment_ambiguous = false;
            *candidate = rewritten;
        }
    }
}

fn remembered_gear_for_identity(
    conn: &impl DbRead,
    identity: &CanonicalCharacterIdentity,
) -> Result<Vec<RememberedGearSlot>, String> {
    let mut rows = remembered_gear_from_conn(conn, &identity.character_id)?;
    let alias = planner_legacy_fallback_alias(conn, identity)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
    if let Some(alias) = alias {
        for row in remembered_gear_from_conn(conn, &alias)? {
            if !rows
                .iter()
                .any(|existing| existing.equip_slot == row.equip_slot)
            {
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| a.equip_slot.cmp(&b.equip_slot));
    }
    Ok(rows)
}

fn remembered_gear_from_conn(
    conn: &impl DbRead,
    character_id: &str,
) -> Result<Vec<RememberedGearSlot>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT equip_slot, item_id, fingerprint, augment_power FROM build_remembered_gear
             WHERE character_id = ?1 ORDER BY equip_slot",
        )
        .map_err(|e| format!("Failed to prepare remembered gear query: {e}"))?;
    let rows = stmt
        .query_map([character_id], |row| {
            Ok(RememberedGearSlot {
                equip_slot: row.get(0)?,
                item_id: row.get(1)?,
                fingerprint: row.get(2)?,
                augment_power: row.get(3)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| format!("Row parse error: {e}"))?);
    }
    Ok(out)
}

fn remember_gear_in_conn(
    conn: &Connection,
    character_id: &str,
    selections: &[RememberedGearInput],
) -> Result<(), String> {
    let mut stmt = conn
        .prepare(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint, augment_power)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(character_id, equip_slot)
             DO UPDATE SET item_id = excluded.item_id,
                           fingerprint = excluded.fingerprint,
                           augment_power = excluded.augment_power,
                           updated_at = datetime('now')",
        )
        .map_err(|e| format!("Failed to prepare remembered gear upsert: {e}"))?;
    for selection in selections {
        let augment_power = selection
            .item
            .mods
            .iter()
            .find(|mod_row| mod_row.is_augment)
            .map(|mod_row| mod_row.power_name.as_str());
        stmt.execute(rusqlite::params![
            character_id,
            selection.equip_slot,
            selection.item.item_id,
            gear_fingerprint(&selection.item),
            augment_power
        ])
        .map_err(|e| format!("Failed to remember gear: {e}"))?;
    }
    Ok(())
}

/// Check that a resolved planner identity has a known data source. Real server
/// scopes accept an exact trimmed `(character_name, server_name)` row in
/// either `user_characters` or `character_item_snapshots`; the canonical
/// `Unknown` fallback accepts any `user_characters` or snapshot row for the
/// character name (including non-real snapshots).
fn character_exists(conn: &impl DbRead, character_id: &str) -> Result<bool, String> {
    let identity = CanonicalCharacterIdentity::from_character_id(conn, character_id)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
    let exists: i64 = if real_server_name(&identity.server_name).is_some() {
        conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM user_characters
                WHERE character_name = ?1 AND TRIM(server_name, ' ' || char(9) || char(10) || char(13) || char(11) || char(12)) = ?2
                UNION ALL
                SELECT 1 FROM character_item_snapshots
                WHERE character_name = ?1 AND TRIM(server_name, ' ' || char(9) || char(10) || char(13) || char(11) || char(12)) = ?2
             )",
            rusqlite::params![identity.character_name, identity.server_name],
            |row| row.get(0),
        )
    } else {
        conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM user_characters WHERE character_name = ?1
                UNION ALL
                SELECT 1 FROM character_item_snapshots WHERE character_name = ?1
             )",
            rusqlite::params![identity.character_name],
            |row| row.get(0),
        )
    }
    .map_err(|e| format!("Failed to check character identity: {e}"))?;
    Ok(exists > 0)
}

/// Read the confirmed loadout so the picker pre-selects it instead of asking again.
#[tauri::command]
pub fn get_remembered_build_gear(
    db: State<'_, DbPool>,
    character_id: String,
) -> Result<Vec<RememberedGearSlot>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let identity = CanonicalCharacterIdentity::from_character_id(&conn, &character_id)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
    remembered_gear_for_identity(&conn, &identity)
}

fn remember_build_gear_in_conn(
    conn: &mut Connection,
    character_id: &str,
    selections: &[RememberedGearInput],
) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin remembered gear transaction: {e}"))?;
    let identity = CanonicalCharacterIdentity::from_character_id(&*tx, character_id)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
    reconcile_planner_character_identity(&tx, &identity)
        .map_err(|e| format!("Failed to reconcile character identity: {e}"))?;
    let character_id = identity.character_id;
    if !character_exists(&*tx, &character_id)? {
        return Err(format!(
            "cannot remember gear for unknown character {character_id}"
        ));
    }
    remember_gear_in_conn(&tx, &character_id, selections)?;
    tx.commit()
        .map_err(|e| format!("Failed to commit remembered gear: {e}"))
}

/// Persist a confirmed loadout. Called after the user accepts the picker.
#[tauri::command]
pub fn remember_build_gear(
    db: State<'_, DbPool>,
    character_id: String,
    selections: Vec<RememberedGearInput>,
) -> Result<(), String> {
    let mut conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;
    remember_build_gear_in_conn(&mut conn, &character_id, &selections)
}

/// Resolve the remembered loadout against the latest snapshot and apply every
/// unambiguous copy in one transaction. Fingerprints make two owned copies of
/// the same type distinguishable.
#[tauri::command]
pub async fn apply_remembered_gear(
    db: State<'_, DbPool>,
    game_data: State<'_, GameDataState>,
    preset_id: i64,
    character: String,
) -> Result<RememberedGearApplyResult, String> {
    let data = game_data.read().await;
    let mut conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin remembered gear apply: {e}"))?;
    let result = apply_remembered_gear_in_conn_with_catalog(&tx, preset_id, &character, &data)?;
    tx.commit()
        .map_err(|e| format!("Failed to commit remembered gear apply: {e}"))?;
    Ok(result)
}

/// Core of the remembered-gear apply, kept connection-generic so tests can
/// exercise fingerprint resolution, skip reasons and partial writes directly.
#[cfg(test)]
fn apply_remembered_gear_in_conn(
    conn: &Connection,
    preset_id: i64,
    character: &str,
) -> Result<RememberedGearApplyResult, String> {
    apply_remembered_gear_in_conn_with_catalog(conn, preset_id, character, &GameData::empty())
}

fn apply_remembered_gear_in_conn_with_catalog(
    conn: &Connection,
    preset_id: i64,
    character: &str,
    game_data: &GameData,
) -> Result<RememberedGearApplyResult, String> {
    let (preset_character, target_rarity): (String, String) = conn
        .query_row(
            "SELECT character_id, target_rarity FROM build_presets WHERE id = ?1",
            [preset_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| format!("Preset lookup failed: {e}"))?
        .ok_or_else(|| format!("build preset {preset_id} does not exist"))?;
    let preset_identity = CanonicalCharacterIdentity::from_character_id(conn, &preset_character)
        .map_err(|e| format!("Failed to resolve preset owner identity: {e}"))?;
    let requested_identity = CanonicalCharacterIdentity::from_character_id(conn, character)
        .map_err(|e| format!("Failed to resolve requested character identity: {e}"))?;
    if preset_identity.character_id != requested_identity.character_id {
        return Err(format!(
            "preset {preset_id} belongs to {preset_character}, not {character}"
        ));
    }
    reconcile_planner_character_identity(conn, &requested_identity)
        .map_err(|e| format!("Failed to reconcile character identity: {e}"))?;

    let remembered = remembered_gear_for_identity(conn, &requested_identity)?;
    let snapshot_scope = real_server_name(&requested_identity.server_name);
    let mut candidates = equipped_candidates_from_conn_with_catalog(
        conn,
        &requested_identity.character_name,
        snapshot_scope,
        game_data,
    )?;
    for row in &remembered {
        if let Some(slot) = candidates
            .iter_mut()
            .find(|slot| slot.equip_slot == row.equip_slot)
        {
            apply_remembered_augment_override(&mut slot.candidates, row);
        }
    }

    let mut by_slot = std::collections::HashMap::new();
    for slot in &candidates {
        by_slot.insert(slot.equip_slot.as_str(), slot);
    }

    let mut selections: Vec<(String, EquippedCandidate)> = Vec::new();
    let mut skipped: Vec<RememberedGearSkip> = Vec::new();
    for row in remembered {
        let Some(slot) = by_slot.get(row.equip_slot.as_str()) else {
            skipped.push(RememberedGearSkip {
                slot: row.equip_slot,
                reason: "no-candidate".to_string(),
            });
            continue;
        };
        let mut matches = slot
            .candidates
            .iter()
            .filter(|candidate| gear_fingerprint(candidate) == row.fingerprint);
        let candidate = match (matches.next(), matches.next()) {
            (Some(candidate), None) => candidate,
            (Some(_), Some(_)) => {
                skipped.push(RememberedGearSkip {
                    slot: row.equip_slot,
                    reason: "ambiguous-type".to_string(),
                });
                continue;
            }
            (None, _) => {
                skipped.push(RememberedGearSkip {
                    slot: row.equip_slot,
                    reason: "no-candidate".to_string(),
                });
                continue;
            }
        };
        if candidate.augment_uncertain {
            skipped.push(RememberedGearSkip {
                slot: row.equip_slot,
                reason: "augment-uncertain".to_string(),
            });
            continue;
        }
        selections.push((row.equip_slot, candidate.clone()));
    }

    // Validate each new slot row before writing; an invalid candidate is
    // skipped with a report instead of aborting the whole apply.
    let scoped_target_rarity = if rarity_index(&target_rarity).is_some() {
        target_rarity.as_str()
    } else {
        "Epic"
    };
    let mut valid_selections: Vec<(String, EquippedCandidate)> = Vec::new();
    for (slot, item) in selections {
        let slot_item = SlotItemRow {
            equip_slot: &slot,
            item_id: item.item_id,
            slot_rarity: &item.slot_rarity,
            is_crafted: item.is_crafted,
            is_masterwork: false,
        };
        let mods: Vec<ModRow> = item
            .mods
            .iter()
            .map(|m| ModRow {
                equip_slot: &slot,
                power_name: &m.power_name,
                is_augment: m.is_augment,
                tier: m.tier,
            })
            .collect();
        let issues = validate_preset_rows(
            scoped_target_rarity,
            &[slot_item],
            &mods,
            &[],
            &[],
            game_data,
        );
        if finish_validation(issues, &[]).is_err() {
            skipped.push(RememberedGearSkip {
                slot,
                reason: "invalid-state".to_string(),
            });
            continue;
        }
        valid_selections.push((slot, item));
    }

    for (slot, item) in &valid_selections {
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(preset_id, equip_slot) DO UPDATE SET item_id = ?3, item_name = ?4,
                slot_level = ?5, slot_rarity = ?6, is_crafted = ?7, is_masterwork = ?8",
            rusqlite::params![
                preset_id,
                slot,
                item.item_id,
                item.item_name,
                item.slot_level,
                item.slot_rarity,
                item.is_crafted as i32,
                false as i32,
            ],
         )
        .map_err(|e| format!("Failed to apply remembered slot item: {e}"))?;
        conn.execute(
            "DELETE FROM build_preset_cp_recipes WHERE preset_id = ?1 AND equip_slot = ?2",
            rusqlite::params![preset_id, slot],
        )
        .map_err(|e| format!("Failed to clear slot CP recipes: {e}"))?;
    }

    for (slot, item) in &valid_selections {
        conn.execute(
            "DELETE FROM build_preset_mods WHERE preset_id = ?1 AND equip_slot = ?2",
            rusqlite::params![preset_id, slot],
        )
        .map_err(|e| format!("Failed to clear slot mods: {e}"))?;
        for (i, m) in item.mods.iter().enumerate() {
            conn.execute(
                "INSERT INTO build_preset_mods
                    (preset_id, equip_slot, power_name, tier, is_augment, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    preset_id,
                    slot,
                    m.power_name,
                    m.tier,
                    m.is_augment as i32,
                    i as i32,
                ],
            )
            .map_err(|e| format!("Failed to insert remembered mod: {e}"))?;
        }
    }

    // A no-op apply must not reorder the preset in the selector.
    if !valid_selections.is_empty() {
        conn.execute(
            "UPDATE build_presets SET updated_at = datetime('now') WHERE id = ?1",
            [preset_id],
        )
        .map_err(|e| format!("Failed to touch preset: {e}"))?;
    }

    Ok(RememberedGearApplyResult {
        applied: valid_selections.len() as i32,
        skipped,
    })
}

#[cfg(test)]
mod preset_validation_tests {
    use super::*;
    use std::collections::HashMap;

    fn game_data_with_powers(powers: &[(&str, Option<&str>)]) -> GameData {
        let mut data = GameData::empty();
        for (i, (name, skill)) in powers.iter().enumerate() {
            let key = format!("power_{i}");
            data.tsys.client_info.insert(
                key.clone(),
                TsysClientInfo {
                    internal_name: Some((*name).to_string()),
                    skill: skill.map(|s| s.to_string()),
                    slots: vec![],
                    prefix: None,
                    suffix: None,
                    tiers: HashMap::new(),
                    is_unavailable: None,
                    is_hidden_from_transmutation: None,
                    raw_json: serde_json::Value::Null,
                },
            );
            data.tsys_internal_name_index
                .insert((*name).to_string(), key);
        }
        data
    }

    fn add_power_tiers(data: &mut GameData, name: &str, tier_ids: &[String]) {
        let Some(key) = data.tsys_internal_name_index.get(name).cloned() else {
            return;
        };
        let Some(info) = data.tsys.client_info.get_mut(&key) else {
            return;
        };
        for tier_id in tier_ids {
            info.tiers.insert(
                tier_id.clone(),
                crate::game_data::TsysTierInfo {
                    effect_descs: vec![],
                    min_level: None,
                    max_level: None,
                    min_rarity: None,
                    skill_level_prereq: None,
                },
            );
        }
    }

    fn set_power_slots(data: &mut GameData, name: &str, slots: &[&str]) {
        let Some(key) = data.tsys_internal_name_index.get(name).cloned() else {
            return;
        };
        if let Some(info) = data.tsys.client_info.get_mut(&key) {
            info.slots = slots.iter().map(|s| s.to_string()).collect();
        }
    }

    fn slot_item(
        slot: &str,
        rarity: &str,
        is_crafted: bool,
        is_masterwork: bool,
    ) -> SaveSlotItemInput {
        SaveSlotItemInput {
            equip_slot: slot.to_string(),
            item_id: 1,
            item_name: Some(format!("{slot} item")),
            slot_level: 90,
            slot_rarity: rarity.to_string(),
            is_crafted,
            is_masterwork,
            slot_skill_primary: None,
            slot_skill_secondary: None,
        }
    }

    fn mod_row(slot: &str, power: &str, is_augment: bool) -> BuildPresetModInput {
        BuildPresetModInput {
            equip_slot: slot.to_string(),
            power_name: power.to_string(),
            tier: Some(1),
            is_augment,
            sort_order: 0,
        }
    }

    fn cp_row(
        slot: &str,
        recipe_id: i64,
        cp_cost: i32,
        effect_type: &str,
        sort_order: i32,
    ) -> BuildPresetCpRecipeInput {
        BuildPresetCpRecipeInput {
            equip_slot: slot.to_string(),
            recipe_id,
            recipe_name: Some(format!("R{recipe_id}")),
            cp_cost,
            effect_type: effect_type.to_string(),
            effect_key: format!("key{recipe_id}"),
            sort_order,
        }
    }

    fn save_input() -> SavePresetFullInput {
        SavePresetFullInput {
            character_id: "Alice@Dreva".to_string(),
            name: "Build".to_string(),
            skill_primary: Some("Fire".to_string()),
            skill_secondary: None,
            target_level: 90,
            target_rarity: "Epic".to_string(),
            notes: None,
            slot_items: vec![slot_item("Head", "Epic", false, false)],
            mods: vec![],
            abilities: vec![],
            cp_recipes: vec![],
        }
    }

    fn has_issue(issues: &[PresetIssue], code: &str, severity: ValidationSeverity) -> bool {
        issues
            .iter()
            .any(|issue| issue.code == code && issue.severity == severity)
    }

    #[test]
    fn rejects_duplicate_rows_and_cp_over_budget() {
        let data = game_data_with_powers(&[("FireA", Some("Fire")), ("FireB", Some("Fire"))]);
        let mut duplicate_mods = save_input();
        duplicate_mods.mods = vec![
            mod_row("Head", "FireA", false),
            mod_row("Head", "FireA", false),
        ];
        let issues = validate_save_input(&duplicate_mods, &data);
        assert!(has_issue(
            &issues,
            "duplicate-mod",
            ValidationSeverity::Reject
        ));

        let mut duplicate_cp = save_input();
        duplicate_cp.cp_recipes = vec![
            cp_row("Head", 1, 10, "crafting_enhancement", 0),
            cp_row("Head", 1, 10, "crafting_enhancement", 0),
        ];
        let issues = validate_save_input(&duplicate_cp, &data);
        assert!(has_issue(
            &issues,
            "duplicate-cp-recipe",
            ValidationSeverity::Reject
        ));

        let mut over_budget = save_input();
        over_budget.mods = vec![mod_row("Head", "FireA", true)];
        over_budget.cp_recipes = vec![cp_row("Head", 1, 5, "crafting_enhancement", 0)];
        let issues = validate_save_input(&over_budget, &data);
        assert!(has_issue(
            &issues,
            "cp-over-budget",
            ValidationSeverity::Reject
        ));

        let mut multiple_infusions = save_input();
        multiple_infusions.slot_items = vec![slot_item("Head", "Epic", true, false)];
        multiple_infusions.cp_recipes = vec![
            cp_row("Head", 1, 10, "shamanic_infusion", 0),
            cp_row("Head", 2, 10, "shamanic_infusion", 1),
        ];
        let issues = validate_save_input(&multiple_infusions, &data);
        assert!(has_issue(
            &issues,
            "multiple-infusions",
            ValidationSeverity::Reject
        ));
    }

    #[test]
    fn duplicate_slot_items_use_first_row_for_budget_and_rarity() {
        let data = game_data_with_powers(&[("FireA", Some("Fire"))]);
        let mut input = save_input();
        input.slot_items = vec![
            slot_item("Head", "Common", false, false),
            slot_item("Head", "Legendary", true, false),
        ];
        input.mods = vec![mod_row("Head", "FireA", false)];
        input.cp_recipes = vec![cp_row("Head", 1, 110, "crafting_enhancement", 0)];
        let issues = validate_save_input(&input, &data);
        assert!(has_issue(
            &issues,
            "duplicate-slot-item",
            ValidationSeverity::Reject
        ));
        let capacity = issues
            .iter()
            .find(|issue| issue.code == "mod-capacity-exceeded")
            .expect("first duplicate row rarity must drive mod capacity");
        assert_eq!(capacity.severity, ValidationSeverity::Warn);
        assert_eq!(capacity.amount, Some(1));
        let over_budget = issues
            .iter()
            .find(|issue| issue.code == "cp-over-budget")
            .expect("first duplicate row crafted flag must drive CP budget");
        assert_eq!(over_budget.severity, ValidationSeverity::Reject);
        assert_eq!(over_budget.amount, Some(10));
    }

    #[test]
    fn placeholder_slot_item_rows_have_zero_cp_budget() {
        let data = game_data_with_powers(&[("FireA", Some("Fire"))]);
        let mut placeholder = slot_item("Head", "Epic", false, false);
        placeholder.item_id = 0;

        let mut placeholder_recipe = save_input();
        placeholder_recipe.slot_items = vec![placeholder.clone()];
        placeholder_recipe.cp_recipes = vec![cp_row("Head", 1, 1, "crafting_enhancement", 0)];
        let issues = validate_save_input(&placeholder_recipe, &data);
        let cp_issue = issues
            .iter()
            .find(|issue| {
                issue.code == "cp-over-budget" && issue.severity == ValidationSeverity::Reject
            })
            .expect("placeholder slot must have a 0 CP budget for recipes");
        assert_eq!(cp_issue.amount, Some(1));

        let mut placeholder_augment = save_input();
        placeholder_augment.slot_items = vec![placeholder];
        placeholder_augment.mods = vec![mod_row("Head", "FireA", true)];
        let issues = validate_save_input(&placeholder_augment, &data);
        let cp_issue = issues
            .iter()
            .find(|issue| {
                issue.code == "cp-over-budget" && issue.severity == ValidationSeverity::Reject
            })
            .expect("placeholder slot must have a 0 CP budget for an augment");
        assert_eq!(cp_issue.amount, Some(100));
    }

    #[test]
    fn cp_overage_comparison_rejects_budget_lowering() {
        let data = game_data_with_powers(&[]);
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn.execute(
            "INSERT INTO build_presets
                (id, character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
             VALUES (1, 'Alice@Dreva', 'Legacy', 'Fire', NULL, 90, 'Epic', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (1, 'Head', 7, 'Helm', 90, 'Epic', 1, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_cp_recipes
                (preset_id, equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order)
             VALUES (1, 'Head', 1, 'R1', 130, 'crafting_enhancement', 'k', 0)",
            [],
        )
        .unwrap();

        let mut input = save_input();
        input.slot_items = vec![slot_item("Head", "Epic", true, false)];
        input.cp_recipes = vec![cp_row("Head", 1, 130, "crafting_enhancement", 0)];
        save_preset_full_in_conn_with_catalog(&conn, 1, &input, &data)
            .expect("preserving legacy overage must be tolerated");

        input.slot_items = vec![slot_item("Head", "Epic", false, false)];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &input, &data)
            .err()
            .expect("lowering the CP budget while keeping spend must fail");
        assert!(err.contains("130 CP over its 100 CP budget"));

        let mut cleared = save_input();
        let mut placeholder = slot_item("Head", "Epic", false, false);
        placeholder.item_id = 0;
        cleared.slot_items = vec![placeholder];
        cleared.cp_recipes = vec![cp_row("Head", 1, 130, "crafting_enhancement", 0)];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &cleared, &data)
            .err()
            .expect("clearing the base item must worsen CP over-budget");
        assert!(err.contains("130 CP over its 0 CP budget"));
    }

    fn ability_row(bar: &str, slot_position: i32, ability_id: i64) -> BuildPresetAbilityInput {
        BuildPresetAbilityInput {
            bar: bar.to_string(),
            slot_position,
            ability_id,
            ability_name: Some(format!("Ability {ability_id}")),
        }
    }

    #[test]
    fn negative_cp_tolerance_identifies_row_and_magnitude() {
        let data = game_data_with_powers(&[]);
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn.execute(
            "INSERT INTO build_presets
                (id, character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
             VALUES (1, 'Alice@Dreva', 'Legacy', 'Fire', NULL, 90, 'Epic', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (1, 'Head', 7, 'Helm', 90, 'Epic', 0, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_cp_recipes
                (preset_id, equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order)
             VALUES (1, 'Head', 1, 'R1', -1, 'crafting_enhancement', 'k', 0)",
            [],
        )
        .unwrap();

        let mut preserved = save_input();
        preserved.cp_recipes = vec![cp_row("Head", 1, -1, "crafting_enhancement", 0)];
        save_preset_full_in_conn_with_catalog(&conn, 1, &preserved, &data)
            .expect("preserving the legacy negative-cost row must be tolerated");

        let mut worsened = save_input();
        worsened.cp_recipes = vec![
            cp_row("Head", 1, -1000, "crafting_enhancement", 0),
            cp_row("Head", 2, 1000, "crafting_enhancement", 1),
        ];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &worsened, &data)
            .err()
            .expect("worsening the legacy negative CP row must fail");
        assert!(err.contains("negative cost -1000"));

        let mut new_row = save_input();
        new_row.cp_recipes = vec![
            cp_row("Head", 1, -1, "crafting_enhancement", 0),
            cp_row("Head", 1, -1000, "crafting_enhancement", 1),
            cp_row("Head", 2, 1000, "crafting_enhancement", 2),
        ];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &new_row, &data)
            .err()
            .expect("a different negative CP row must fail");
        assert!(err.contains("negative cost -1000"));
    }

    #[test]
    fn negative_cp_rows_do_not_credit_slot_budget() {
        let data = game_data_with_powers(&[("FireA", Some("Fire"))]);
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn.execute(
            "INSERT INTO build_presets
                (id, character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
             VALUES (1, 'Alice@Dreva', 'Legacy', 'Fire', NULL, 90, 'Epic', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (1, 'Head', 1, 'Helm', 90, 'Epic', 0, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_cp_recipes
                (preset_id, equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order)
             VALUES (1, 'Head', 1, 'R1', -50, 'crafting_enhancement', 'k', 0)",
            [],
        )
        .unwrap();

        let mut with_augment = save_input();
        with_augment.mods = vec![mod_row("Head", "FireA", true)];
        with_augment.cp_recipes = vec![
            cp_row("Head", 1, -50, "crafting_enhancement", 0),
            cp_row("Head", 2, 50, "crafting_enhancement", 1),
        ];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &with_augment, &data)
            .err()
            .expect("negative legacy row must not credit augment CP budget");
        assert!(err.contains("150 CP over its 100 CP budget"));

        let mut recipes_only = save_input();
        recipes_only.cp_recipes = vec![
            cp_row("Head", 1, -50, "crafting_enhancement", 0),
            cp_row("Head", 2, 100, "shamanic_infusion", 1),
            cp_row("Head", 3, 50, "crafting_enhancement", 2),
        ];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &recipes_only, &data)
            .err()
            .expect("negative legacy row must not credit recipe CP budget");
        assert!(err.contains("150 CP over its 100 CP budget"));
    }

    #[test]
    fn ability_range_tolerance_identifies_ability_row() {
        let data = game_data_with_powers(&[]);
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn.execute(
            "INSERT INTO build_presets
                (id, character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
             VALUES (1, 'Alice@Dreva', 'Legacy', 'Fire', NULL, 90, 'Epic', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (1, 'Head', 7, 'Helm', 90, 'Epic', 0, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_abilities
                (preset_id, bar, slot_position, ability_id, ability_name)
             VALUES (1, 'primary', 9, 1, 'Legacy')",
            [],
        )
        .unwrap();

        let mut preserved = save_input();
        preserved.abilities = vec![ability_row("primary", 9, 1)];
        save_preset_full_in_conn_with_catalog(&conn, 1, &preserved, &data)
            .expect("preserving the legacy out-of-range ability row must be tolerated");

        let mut moved = save_input();
        moved.abilities = vec![ability_row("primary", 10, 1)];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &moved, &data)
            .err()
            .expect("moving the legacy out-of-range ability must fail");
        assert!(err.contains("position 10 is out of range"));

        let mut changed = save_input();
        changed.abilities = vec![ability_row("primary", 9, 2)];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &changed, &data)
            .err()
            .expect("changing the legacy out-of-range ability id must fail");
        assert!(err.contains("ability 2 position 9 is out of range"));
    }

    #[test]
    fn legacy_tolerance_consumes_one_previous_reject_per_occurrence() {
        let data = game_data_with_powers(&[]);
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn.execute(
            "INSERT INTO build_presets
                (id, character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
             VALUES (1, 'Alice@Dreva', 'Legacy', 'Fire', NULL, 90, 'Epic', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (1, 'Head', 7, 'Helm', 90, 'Epic', 0, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_abilities
                (preset_id, bar, slot_position, ability_id, ability_name)
             VALUES (1, 'bogus', 0, 1, 'Legacy')",
            [],
        )
        .unwrap();

        let mut preserved = save_input();
        preserved.abilities = vec![ability_row("bogus", 0, 1)];
        save_preset_full_in_conn_with_catalog(&conn, 1, &preserved, &data)
            .expect("preserving the single legacy unknown-bar row must be tolerated");

        let mut two_rows = save_input();
        two_rows.abilities = vec![ability_row("bogus", 0, 1), ability_row("bogus", 1, 2)];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &two_rows, &data)
            .err()
            .expect("adding a second unknown-bar reject occurrence must fail");
        assert!(err.contains("unknown ability bar 'bogus'"));
    }

    #[test]
    fn resolves_cdn_skills_for_skill_caps_and_warns_unknown_powers() {
        let data = game_data_with_powers(&[
            ("Fire1", Some("Fire")),
            ("Fire2", Some("Fire")),
            ("Fire3", Some("Fire")),
            ("Fire4", Some("Fire")),
            ("Ice1", Some("Ice")),
            ("Light1", Some("Light")),
        ]);
        let mut capped = save_input();
        capped.slot_items = vec![slot_item("Head", "Legendary", false, false)];
        capped.mods = vec![
            mod_row("Head", "Fire1", false),
            mod_row("Head", "Fire2", false),
            mod_row("Head", "Fire3", false),
            mod_row("Head", "Fire4", false),
        ];
        let issues = validate_save_input(&capped, &data);
        assert!(issues.iter().any(|issue| {
            issue.severity == ValidationSeverity::Reject
                && issue.code == "skill-cap-exceeded"
                && issue.subject.as_deref() == Some("Fire")
                && issue.amount == Some(4)
        }));

        let mut three_skills = save_input();
        three_skills.slot_items = vec![slot_item("Head", "Legendary", false, false)];
        three_skills.mods = vec![
            mod_row("Head", "Fire1", false),
            mod_row("Head", "Ice1", false),
            mod_row("Head", "Light1", false),
        ];
        let issues = validate_save_input(&three_skills, &data);
        assert!(has_issue(
            &issues,
            "too-many-skills",
            ValidationSeverity::Reject
        ));

        let mut unknown = save_input();
        unknown.mods = vec![mod_row("Head", "MysteryPower", false)];
        let issues = validate_save_input(&unknown, &data);
        assert!(has_issue(
            &issues,
            "unknown-power-skill",
            ValidationSeverity::Warn
        ));
        assert!(
            !issues
                .iter()
                .any(|issue| issue.severity == ValidationSeverity::Reject)
        );
    }

    #[test]
    fn belt_uses_waist_filter_one_slot_capacity_and_rejects_augment_cp() {
        let mut data = game_data_with_powers(&[
            ("WaistGen1", None),
            ("WaistGen2", None),
            ("WaistEndurance", Some("Endurance")),
            ("WaistUnknown", Some("Unknown")),
            ("WaistFire", Some("Fire")),
            ("HeadFire", Some("Fire")),
        ]);
        set_power_slots(&mut data, "WaistGen1", &["Waist"]);
        set_power_slots(&mut data, "WaistGen2", &["Waist"]);
        set_power_slots(&mut data, "WaistEndurance", &["Waist"]);
        set_power_slots(&mut data, "WaistUnknown", &["Waist"]);
        set_power_slots(&mut data, "WaistFire", &["Waist"]);
        set_power_slots(&mut data, "HeadFire", &["Head"]);

        // Uncommon Belt: one Waist-eligible mod is valid.
        let mut one_mod = save_input();
        one_mod
            .slot_items
            .push(slot_item("Belt", "Uncommon", false, false));
        one_mod.mods = vec![mod_row("Belt", "WaistGen1", false)];
        let issues = validate_save_input(&one_mod, &data);
        assert!(issues.is_empty(), "unexpected issues: {issues:?}");

        // Waist filter is the authority: belt-specific Unknown-skill,
        // skill-specific, and endurance Waist powers all pass.
        for power in ["WaistUnknown", "WaistFire", "WaistEndurance"] {
            let mut belt = save_input();
            belt.slot_items
                .push(slot_item("Belt", "Uncommon", false, false));
            belt.mods = vec![mod_row("Belt", power, false)];
            let issues = validate_save_input(&belt, &data);
            assert!(issues.is_empty(), "{power}: {issues:?}");
        }

        // Two regular mods exceed the real Belt capacity (1): warn, not reject.
        let mut two_mods = save_input();
        two_mods
            .slot_items
            .push(slot_item("Belt", "Uncommon", false, false));
        two_mods.mods = vec![
            mod_row("Belt", "WaistGen1", false),
            mod_row("Belt", "WaistGen2", false),
        ];
        let issues = validate_save_input(&two_mods, &data);
        assert!(has_issue(
            &issues,
            "mod-capacity-exceeded",
            ValidationSeverity::Warn
        ));
        assert_eq!(issues.len(), 1);
        assert!(
            !issues
                .iter()
                .any(|issue| issue.severity == ValidationSeverity::Reject)
        );

        // Common Belt has zero mod capacity.
        let mut common = save_input();
        common
            .slot_items
            .push(slot_item("Belt", "Common", false, false));
        common.mods = vec![mod_row("Belt", "WaistGen1", false)];
        let issues = validate_save_input(&common, &data);
        let capacity = issues
            .iter()
            .find(|issue| issue.code == "mod-capacity-exceeded")
            .expect("common belt mod exceeds capacity");
        assert_eq!(capacity.severity, ValidationSeverity::Warn);
        assert_eq!(capacity.amount, Some(1));

        // Non-Waist power on Belt rejects by slot membership, not skill name.
        let mut non_waist = save_input();
        non_waist
            .slot_items
            .push(slot_item("Belt", "Uncommon", false, false));
        non_waist.mods = vec![mod_row("Belt", "HeadFire", false)];
        let issues = validate_save_input(&non_waist, &data);
        assert!(has_issue(
            &issues,
            "belt-non-waist-mod",
            ValidationSeverity::Reject
        ));
        assert_eq!(issues.len(), 1);

        // Augment + CP gates unchanged on Belt (zero CP budget).
        let mut belt_augment = save_input();
        belt_augment
            .slot_items
            .push(slot_item("Belt", "Uncommon", false, false));
        belt_augment.mods = vec![mod_row("Belt", "WaistGen1", true)];
        let issues = validate_save_input(&belt_augment, &data);
        assert!(has_issue(
            &issues,
            "augment-on-belt",
            ValidationSeverity::Reject
        ));
        assert!(has_issue(
            &issues,
            "cp-over-budget",
            ValidationSeverity::Reject
        ));

        let mut belt_cp = save_input();
        belt_cp
            .slot_items
            .push(slot_item("Belt", "Uncommon", false, false));
        belt_cp.cp_recipes = vec![cp_row("Belt", 1, 10, "crafting_enhancement", 0)];
        let issues = validate_save_input(&belt_cp, &data);
        assert!(has_issue(
            &issues,
            "cp-recipe-on-belt",
            ValidationSeverity::Reject
        ));
        assert_eq!(issues.len(), 1);

        let mut belt_zero_cp = save_input();
        belt_zero_cp
            .slot_items
            .push(slot_item("Belt", "Uncommon", false, false));
        belt_zero_cp.cp_recipes = vec![cp_row("Belt", 2, 0, "crafting_enhancement", 0)];
        let issues = validate_save_input(&belt_zero_cp, &data);
        assert!(has_issue(
            &issues,
            "cp-recipe-on-belt",
            ValidationSeverity::Reject
        ));
        assert_eq!(issues.len(), 1);

        // Flagged-picker over-capacity shape: warn only, not reject.
        let mut over_capacity = save_input();
        over_capacity.mods = (1..=5)
            .map(|n| mod_row("Head", &format!("G{n}"), false))
            .collect();
        let issues = validate_save_input(&over_capacity, &data);
        assert!(has_issue(
            &issues,
            "mod-capacity-exceeded",
            ValidationSeverity::Warn
        ));
        assert!(
            !issues
                .iter()
                .any(|issue| issue.severity == ValidationSeverity::Reject)
        );
    }

    #[test]
    fn save_tolerates_preexisting_violation_repairs_but_rejects_new_ones() {
        let data = game_data_with_powers(&[("FireA", Some("Fire"))]);
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn.execute(
            "INSERT INTO build_presets
                (id, character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
             VALUES (1, 'Alice@Dreva', 'Legacy', 'Fire', NULL, 90, 'Epic', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (1, 'Head', 7, 'Helm', 90, 'Epic', 0, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_cp_recipes
                (preset_id, equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order)
             VALUES (1, 'Head', 1, 'R1', 150, 'crafting_enhancement', 'k', 0)",
            [],
        )
        .unwrap();

        let mut input = save_input();
        input.cp_recipes = vec![cp_row("Head", 1, 140, "crafting_enhancement", 0)];
        let saved = save_preset_full_in_conn_with_catalog(&conn, 1, &input, &data).unwrap();
        assert_eq!(saved.cp_recipes[0].cp_cost, 140);

        input.cp_recipes = vec![cp_row("Head", 1, 160, "crafting_enhancement", 0)];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &input, &data)
            .err()
            .expect("worsened CP total must fail");
        assert!(err.contains("160 CP over its 100 CP budget"));

        input.cp_recipes = vec![];
        input.mods = vec![
            mod_row("Head", "FireA", false),
            mod_row("Head", "FireA", false),
        ];
        let err = save_preset_full_in_conn_with_catalog(&conn, 1, &input, &data)
            .err()
            .expect("duplicate mod rows must fail");
        assert!(err.contains("duplicate mod 'FireA'"));
    }

    #[test]
    fn import_and_apply_paths_use_the_shared_validator() {
        let data = game_data_with_powers(&[("FireA", Some("Fire"))]);
        let build = ExportedBuild {
            version: 1,
            name: "Shared".to_string(),
            skill_primary: None,
            skill_secondary: None,
            target_level: 90,
            target_rarity: "Epic".to_string(),
            notes: None,
            mods: vec![
                ExportedMod {
                    equip_slot: "Head".to_string(),
                    power_name: "FireA".to_string(),
                    tier: Some(1),
                    is_augment: false,
                    sort_order: 0,
                },
                ExportedMod {
                    equip_slot: "Head".to_string(),
                    power_name: "FireA".to_string(),
                    tier: Some(1),
                    is_augment: false,
                    sort_order: 1,
                },
            ],
            slot_items: vec![ExportedSlotItem {
                equip_slot: "Head".to_string(),
                item_id: 1,
                item_name: Some("Helm".to_string()),
                slot_level: 90,
                slot_rarity: "Epic".to_string(),
                is_crafted: false,
                is_masterwork: false,
                slot_skill_primary: None,
                slot_skill_secondary: None,
            }],
            abilities: vec![],
            cp_recipes: vec![],
        };
        let issues = validate_exported_build(&build, &data);
        let err = finish_validation(issues, &[]).unwrap_err();
        assert!(err.contains("duplicate mod 'FireA'"));

        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn.execute(
            "INSERT INTO build_presets (id, character_id, name, target_level, target_rarity)
             VALUES (1, 'Alice@Dreva', 'Build', 90, 'Epic')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (1, 'Head', 7, 'Helm', 90, 'Epic', 0, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_cp_recipes
                (preset_id, equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order)
             VALUES (1, 'Head', 1, 'R1', 10, 'crafting_enhancement', 'k', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice', 'Dreva', 1, '{}')",
            [],
        )
        .unwrap();
        let snapshot_id = conn.last_insert_rowid();
        let powers = serde_json::to_string(&vec![crate::db::inventory_commands::TsysPower {
            power: "FireA".to_string(),
            tier: 1,
        }])
        .unwrap();
        conn.execute(
            "INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, stack_size, item_name, slot, level, rarity, tsys_powers)
             VALUES (?1, 42, 1, 'Helm', 'Head', 90, 'Epic', ?2)",
            rusqlite::params![snapshot_id, powers],
        )
        .unwrap();
        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let candidate = candidates[0].candidates[0].clone();
        remember_gear_in_conn(
            &conn,
            "Alice@Dreva",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: candidate,
            }],
        )
        .unwrap();
        let result =
            apply_remembered_gear_in_conn_with_catalog(&conn, 1, "Alice@Dreva", &data).unwrap();
        assert_eq!(result.applied, 1);
        assert!(result.skipped.is_empty());
        let head_recipes: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM build_preset_cp_recipes
                 WHERE preset_id = 1 AND equip_slot = 'Head'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(head_recipes, 0);

        // Duplicate candidate mods are skipped as invalid-state.
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice', 'Dreva', 2, '{}')",
            [],
        )
        .unwrap();
        let snapshot_id = conn.last_insert_rowid();
        let duplicate_powers = serde_json::to_string(&vec![
            crate::db::inventory_commands::TsysPower {
                power: "DupPower".to_string(),
                tier: 1,
            },
            crate::db::inventory_commands::TsysPower {
                power: "DupPower".to_string(),
                tier: 1,
            },
        ])
        .unwrap();
        conn.execute(
            "INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, stack_size, item_name, slot, level, rarity, tsys_powers)
             VALUES (?1, 43, 1, 'DupHelm', 'Head', 90, 'Epic', ?2)",
            rusqlite::params![snapshot_id, duplicate_powers],
        )
        .unwrap();
        conn.execute(
            "DELETE FROM build_remembered_gear WHERE character_id = 'Alice@Dreva'",
            [],
        )
        .unwrap();
        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let candidate = candidates[0].candidates[0].clone();
        assert!(!candidate.augment_uncertain);
        remember_gear_in_conn(
            &conn,
            "Alice@Dreva",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: candidate,
            }],
        )
        .unwrap();
        let result =
            apply_remembered_gear_in_conn_with_catalog(&conn, 1, "Alice@Dreva", &data).unwrap();
        assert_eq!(result.applied, 0);
        assert_eq!(result.skipped[0].reason, "invalid-state");
    }

    fn default_parity_item_id() -> i64 {
        1
    }

    fn default_parity_rarity() -> String {
        "Epic".to_string()
    }

    fn default_parity_effect_type() -> String {
        "crafting_enhancement".to_string()
    }

    #[derive(Deserialize)]
    struct ParityFixture {
        powers: BTreeMap<String, Option<String>>,
        #[serde(default)]
        power_tiers: BTreeMap<String, Vec<String>>,
        #[serde(default)]
        power_slots: BTreeMap<String, Vec<String>>,
        cases: Vec<ParityCase>,
    }

    #[derive(Deserialize)]
    struct ParityCase {
        name: String,
        input: ParityInput,
        previous: Option<ParityInput>,
        expected: Vec<ParityExpectedIssue>,
        expected_new: Option<Vec<ParityExpectedIssue>>,
    }

    #[derive(Deserialize)]
    struct ParityInput {
        #[serde(default = "default_parity_rarity")]
        target_rarity: String,
        #[serde(default)]
        slot_items: Vec<ParitySlotItem>,
        #[serde(default)]
        mods: Vec<ParityMod>,
        #[serde(default)]
        cp_recipes: Vec<ParityCpRecipe>,
        #[serde(default)]
        abilities: Vec<ParityAbility>,
    }

    #[derive(Deserialize)]
    struct ParitySlotItem {
        equip_slot: String,
        #[serde(default = "default_parity_item_id")]
        item_id: i64,
        #[serde(default = "default_parity_rarity")]
        slot_rarity: String,
        #[serde(default)]
        is_crafted: bool,
        #[serde(default)]
        is_masterwork: bool,
    }

    #[derive(Deserialize)]
    struct ParityMod {
        equip_slot: String,
        power_name: String,
        #[serde(default)]
        tier: Option<i32>,
        #[serde(default)]
        is_augment: bool,
        #[serde(default)]
        sort_order: i32,
    }

    #[derive(Deserialize)]
    struct ParityCpRecipe {
        equip_slot: String,
        recipe_id: i64,
        #[serde(default)]
        cp_cost: i32,
        #[serde(default = "default_parity_effect_type")]
        effect_type: String,
        #[serde(default)]
        sort_order: i32,
    }

    #[derive(Deserialize)]
    struct ParityAbility {
        bar: String,
        slot_position: i32,
        ability_id: i64,
    }

    #[derive(Deserialize)]
    struct ParityExpectedIssue {
        severity: String,
        code: String,
        slot: Option<String>,
        subject: Option<String>,
        amount: Option<i64>,
    }

    fn parity_input(raw: &ParityInput) -> SavePresetFullInput {
        SavePresetFullInput {
            character_id: "Alice@Dreva".to_string(),
            name: "Build".to_string(),
            skill_primary: Some("Fire".to_string()),
            skill_secondary: None,
            target_level: 90,
            target_rarity: raw.target_rarity.clone(),
            notes: None,
            slot_items: raw
                .slot_items
                .iter()
                .map(|item| SaveSlotItemInput {
                    equip_slot: item.equip_slot.clone(),
                    item_id: item.item_id,
                    item_name: Some(format!("{} item", item.equip_slot)),
                    slot_level: 90,
                    slot_rarity: item.slot_rarity.clone(),
                    is_crafted: item.is_crafted,
                    is_masterwork: item.is_masterwork,
                    slot_skill_primary: None,
                    slot_skill_secondary: None,
                })
                .collect(),
            mods: raw
                .mods
                .iter()
                .map(|row| BuildPresetModInput {
                    equip_slot: row.equip_slot.clone(),
                    power_name: row.power_name.clone(),
                    tier: row.tier,
                    is_augment: row.is_augment,
                    sort_order: row.sort_order,
                })
                .collect(),
            abilities: raw
                .abilities
                .iter()
                .map(|ability| BuildPresetAbilityInput {
                    bar: ability.bar.clone(),
                    slot_position: ability.slot_position,
                    ability_id: ability.ability_id,
                    ability_name: Some(format!("Ability {}", ability.ability_id)),
                })
                .collect(),
            cp_recipes: raw
                .cp_recipes
                .iter()
                .map(|recipe| BuildPresetCpRecipeInput {
                    equip_slot: recipe.equip_slot.clone(),
                    recipe_id: recipe.recipe_id,
                    recipe_name: Some(format!("R{}", recipe.recipe_id)),
                    cp_cost: recipe.cp_cost,
                    effect_type: recipe.effect_type.clone(),
                    effect_key: format!("key{}", recipe.recipe_id),
                    sort_order: recipe.sort_order,
                })
                .collect(),
        }
    }

    type NormalizedIssue = (String, String, Option<String>, Option<String>, Option<i64>);

    fn normalize_issue(issue: &PresetIssue) -> NormalizedIssue {
        let severity = match issue.severity {
            ValidationSeverity::Reject => "reject",
            ValidationSeverity::Warn => "warn",
        };
        (
            severity.to_string(),
            issue.code.to_string(),
            issue.slot.clone(),
            issue.subject.clone(),
            issue.amount,
        )
    }

    fn canonical_issues(issues: &[PresetIssue]) -> Vec<NormalizedIssue> {
        let mut normalized: Vec<NormalizedIssue> = issues.iter().map(normalize_issue).collect();
        normalized.sort();
        normalized
    }

    fn canonical_refs(issues: &[&PresetIssue]) -> Vec<NormalizedIssue> {
        let mut normalized: Vec<NormalizedIssue> =
            issues.iter().map(|issue| normalize_issue(issue)).collect();
        normalized.sort();
        normalized
    }

    fn canonical_expected(expected: &[ParityExpectedIssue]) -> Vec<NormalizedIssue> {
        let mut normalized: Vec<NormalizedIssue> = expected
            .iter()
            .map(|issue| {
                (
                    issue.severity.clone(),
                    issue.code.clone(),
                    issue.slot.clone(),
                    issue.subject.clone(),
                    issue.amount,
                )
            })
            .collect();
        normalized.sort();
        normalized
    }

    #[test]
    fn validator_matches_shared_parity_fixture() {
        let fixture: ParityFixture = serde_json::from_str(include_str!(
            "../../../test_data/build_planner_validator_parity.json"
        ))
        .expect("shared validator parity fixture must parse");
        assert!(!fixture.cases.is_empty());
        let powers: Vec<(&str, Option<&str>)> = fixture
            .powers
            .iter()
            .map(|(name, skill)| (name.as_str(), skill.as_deref()))
            .collect();
        let mut data = game_data_with_powers(&powers);
        for (name, tier_ids) in &fixture.power_tiers {
            add_power_tiers(&mut data, name, tier_ids);
        }
        for (name, slot_names) in &fixture.power_slots {
            let slot_refs: Vec<&str> = slot_names.iter().map(String::as_str).collect();
            set_power_slots(&mut data, name, &slot_refs);
        }

        for case in &fixture.cases {
            let input = parity_input(&case.input);
            let issues = validate_save_input(&input, &data);
            assert_eq!(
                canonical_issues(&issues),
                canonical_expected(&case.expected),
                "case '{}' full issue set",
                case.name
            );
            let Some(previous_input) = &case.previous else {
                continue;
            };
            let expected_new = case
                .expected_new
                .as_ref()
                .unwrap_or_else(|| panic!("case '{}' missing expected_new", case.name));
            let previous_issues = validate_save_input(&parity_input(previous_input), &data);
            let new_rejects = new_validation_rejects(&issues, &previous_issues);
            assert_eq!(
                canonical_refs(&new_rejects),
                canonical_expected(expected_new),
                "case '{}' new-reject set after legacy tolerance",
                case.name
            );
        }
    }
}

#[cfg(test)]
mod remembered_gear_tests {
    use super::*;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn
    }

    fn candidate(id: i64) -> EquippedCandidate {
        EquippedCandidate {
            item_id: id,
            item_name: Some(format!("Item {id}")),
            slot_level: 90,
            slot_rarity: "Epic".to_string(),
            is_crafted: false,
            is_worn: false,
            is_attuned: false,
            mods: Vec::new(),
            augment_uncertain: false,
            augment_ambiguous: false,
        }
    }

    #[test]
    fn fingerprint_distinguishes_owned_copies_of_one_type() {
        let plain = candidate(42);
        let mut modded = candidate(42);
        modded.mods.push(EquippedGearMod {
            power_name: "FirePower".to_string(),
            tier: Some(4),
            is_augment: false,
        });
        assert_ne!(gear_fingerprint(&plain), gear_fingerprint(&modded));
        assert_eq!(gear_fingerprint(&plain), "42|Item 42|Epic|");
        assert_eq!(gear_fingerprint(&modded), "42|Item 42|Epic|FirePower:4:0");
    }

    #[test]
    fn fingerprint_sorts_mods_by_unicode_code_point() {
        let mut item = candidate(42);
        item.mods = vec![
            EquippedGearMod {
                power_name: "\u{1F600}Astral".to_string(),
                tier: Some(2),
                is_augment: true,
            },
            EquippedGearMod {
                power_name: "\u{FF01}Bmp".to_string(),
                tier: None,
                is_augment: false,
            },
            EquippedGearMod {
                power_name: "\u{E000}Private".to_string(),
                tier: Some(1),
                is_augment: false,
            },
            EquippedGearMod {
                power_name: "Alpha".to_string(),
                tier: Some(3),
                is_augment: false,
            },
        ];
        assert_eq!(
            gear_fingerprint(&item),
            "42|Item 42|Epic|Alpha:3:0,\u{E000}Private:1:0,\u{FF01}Bmp::0,\u{1F600}Astral:2:1"
        );
    }

    #[test]
    fn remembering_requires_an_existing_character() {
        let conn = setup();
        assert!(!character_exists(&conn, "Alice@Dreva").unwrap());
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES ('Alice','Dreva','manual')",
            [],
        )
        .unwrap();
        assert!(character_exists(&conn, "Alice@Dreva").unwrap());
    }

    #[test]
    fn remember_build_gear_accepts_unknown_server_identity() {
        let mut conn = setup();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES ('Alice','Dreva','manual')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_presets (id, character_id, name, target_level, target_rarity)
             VALUES (1, 'Alice@Unknown', 'Build', 90, 'Epic')",
            [],
        )
        .unwrap();
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        let data = GameData::empty();
        let raw = equipped_gear_candidates_with_remembered(&conn, "Alice", None, &data).unwrap();
        let head = candidate_for(&raw, "Head");
        assert!(character_exists(&conn, "Alice@Unknown").unwrap());
        assert!(character_exists(&conn, "Alice@Dreva").unwrap());
        assert!(!character_exists(&conn, "Alice@Other").unwrap());
        assert!(!character_exists(&conn, "Bob@Unknown").unwrap());

        remember_build_gear_in_conn(
            &mut conn,
            "Alice@Unknown",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: head.clone(),
            }],
        )
        .unwrap();
        let rows = remembered_gear_from_conn(&conn, "Alice@Dreva").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            remembered_gear_from_conn(&conn, "Alice@Unknown")
                .unwrap()
                .len(),
            0,
            "legacy alias request normalizes before persisting"
        );
        assert_eq!(rows[0].equip_slot, "Head");
        assert_eq!(rows[0].item_id, 42);
        assert_eq!(rows[0].fingerprint, gear_fingerprint(&head));

        let overridden =
            equipped_gear_candidates_with_remembered(&conn, "Alice", None, &data).unwrap();
        let picked = candidate_for(&overridden, "Head");
        assert_eq!(picked.mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(!picked.augment_ambiguous);
        assert_eq!(gear_fingerprint(&picked), rows[0].fingerprint);

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Unknown").unwrap();
        assert_eq!(result.applied, 1);
        assert!(result.skipped.is_empty());
        let applied_item_id: i64 = conn
            .query_row(
                "SELECT item_id FROM build_preset_slot_items
                 WHERE preset_id = 1 AND equip_slot = 'Head'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(applied_item_id, 42);
    }

    #[test]
    fn remembers_and_replaces_a_slot_choice() {
        let conn = setup();
        remember_gear_in_conn(
            &conn,
            "TwinkleofToes@Dreva",
            &[
                RememberedGearInput {
                    equip_slot: "Head".to_string(),
                    item: candidate(42096),
                },
                RememberedGearInput {
                    equip_slot: "Chest".to_string(),
                    item: candidate(41344),
                },
            ],
        )
        .unwrap();
        remember_gear_in_conn(
            &conn,
            "TwinkleofToes@Dreva",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: candidate(99999),
            }],
        )
        .unwrap();

        let rows = remembered_gear_from_conn(&conn, "TwinkleofToes@Dreva").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows.iter()
                .find(|r| r.equip_slot == "Head")
                .unwrap()
                .item_id,
            99999
        );
        assert_eq!(
            rows.iter()
                .find(|r| r.equip_slot == "Chest")
                .unwrap()
                .item_id,
            41344
        );
        // Fingerprints are exact golden values, not merely non-empty: the
        // stored encoding is the contract the apply path matches against.
        assert_eq!(
            rows.iter()
                .find(|r| r.equip_slot == "Head")
                .unwrap()
                .fingerprint,
            gear_fingerprint(&candidate(99999))
        );
        assert_eq!(
            rows.iter()
                .find(|r| r.equip_slot == "Chest")
                .unwrap()
                .fingerprint,
            "41344|Item 41344|Epic|"
        );
    }

    #[test]
    fn remember_stores_augment_power_from_selected_mod_flags() {
        let conn = setup();
        let mut item = candidate(42096);
        item.mods = vec![
            EquippedGearMod {
                power_name: "WerewolfBoost".to_string(),
                tier: Some(18),
                is_augment: false,
            },
            EquippedGearMod {
                power_name: "PackAttackDmgMod".to_string(),
                tier: Some(18),
                is_augment: true,
            },
            EquippedGearMod {
                power_name: "MambaStrikeEvasion".to_string(),
                tier: Some(18),
                is_augment: false,
            },
        ];
        remember_gear_in_conn(
            &conn,
            "Alice@Dreva",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item,
            }],
        )
        .unwrap();
        let rows = remembered_gear_from_conn(&conn, "Alice@Dreva").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].augment_power.as_deref(), Some("PackAttackDmgMod"));
    }

    #[test]
    fn remembered_augment_override_leaves_other_copies_untouched() {
        let mut with_power = candidate(53029);
        with_power.mods = vec![
            EquippedGearMod {
                power_name: "SeeRedBleed".to_string(),
                tier: Some(18),
                is_augment: false,
            },
            EquippedGearMod {
                power_name: "GenericBoostTrauma".to_string(),
                tier: Some(20),
                is_augment: true,
            },
        ];
        // Alternate copy sharing item_id + power but a different mod shape:
        // rewriting it would change its fingerprint away from the remembered one.
        let mut alternate_with_power = candidate(53029);
        alternate_with_power.mods = vec![
            EquippedGearMod {
                power_name: "GenericBoostTrauma".to_string(),
                tier: Some(12),
                is_augment: false,
            },
            EquippedGearMod {
                power_name: "UnarmedAccuracy".to_string(),
                tier: Some(18),
                is_augment: false,
            },
        ];
        alternate_with_power.augment_ambiguous = true;
        let mut without_power = candidate(53029);
        without_power.mods = vec![
            EquippedGearMod {
                power_name: "UnarmedAccuracy".to_string(),
                tier: Some(18),
                is_augment: true,
            },
            EquippedGearMod {
                power_name: "UnarmedMeleeEvasion".to_string(),
                tier: Some(18),
                is_augment: false,
            },
        ];
        without_power.augment_ambiguous = true;
        let remembered = RememberedGearSlot {
            equip_slot: "MainHand".to_string(),
            item_id: 53029,
            fingerprint: "53029|Item 53029|Epic|GenericBoostTrauma:20:1,SeeRedBleed:18:0"
                .to_string(),
            augment_power: Some("GenericBoostTrauma".to_string()),
        };
        let mut candidates = vec![with_power, alternate_with_power, without_power];
        apply_remembered_augment_override(&mut candidates, &remembered);
        assert!(candidates[0].mods[1].is_augment);
        assert!(!candidates[0].mods[0].is_augment);
        assert!(!candidates[0].augment_ambiguous);
        assert_eq!(gear_fingerprint(&candidates[0]), remembered.fingerprint);
        // The alternate copy's overridden fingerprint never matched, so its
        // inferred flags and uncertainty stay untouched.
        assert!(!candidates[1].mods[0].is_augment);
        assert!(!candidates[1].mods[1].is_augment);
        assert!(candidates[1].augment_ambiguous);
        assert_eq!(
            gear_fingerprint(&candidates[1]),
            "53029|Item 53029|Epic|GenericBoostTrauma:12:0,UnarmedAccuracy:18:0"
        );
        assert!(candidates[2].mods[0].is_augment);
        assert!(!candidates[2].mods[1].is_augment);
        assert!(candidates[2].augment_ambiguous);
    }

    #[test]
    fn remembered_augment_override_rewrites_candidate_flags_for_matching() {
        let mut item = candidate(42096);
        item.mods = vec![
            EquippedGearMod {
                power_name: "WerewolfBoost".to_string(),
                tier: Some(18),
                is_augment: false,
            },
            EquippedGearMod {
                power_name: "PackAttackDmgMod".to_string(),
                tier: Some(18),
                is_augment: true,
            },
            EquippedGearMod {
                power_name: "MambaStrikeEvasion".to_string(),
                tier: Some(18),
                is_augment: false,
            },
        ];
        item.augment_ambiguous = true;
        let remembered = RememberedGearSlot {
            equip_slot: "Head".to_string(),
            item_id: 42096,
            fingerprint: "42096|Item 42096|Epic|MambaStrikeEvasion:18:0,PackAttackDmgMod:18:0,WerewolfBoost:18:1"
                .to_string(),
            augment_power: Some("WerewolfBoost".to_string()),
        };
        let mut candidates = vec![item];
        apply_remembered_augment_override(&mut candidates, &remembered);
        let mods = &candidates[0].mods;
        assert!(mods[0].is_augment);
        assert!(!mods[1].is_augment);
        assert!(!mods[2].is_augment);
        assert!(!candidates[0].augment_ambiguous);
        assert!(!candidates[0].augment_uncertain);
        assert_eq!(gear_fingerprint(&candidates[0]), remembered.fingerprint);
    }

    #[test]
    fn remembered_augment_override_keeps_same_power_regular_and_augment_shape() {
        let mut item = candidate(42096);
        item.mods = vec![
            EquippedGearMod {
                power_name: "WerewolfBoost".to_string(),
                tier: Some(18),
                is_augment: false,
            },
            EquippedGearMod {
                power_name: "WerewolfBoost".to_string(),
                tier: Some(12),
                is_augment: false,
            },
            EquippedGearMod {
                power_name: "MambaStrikeEvasion".to_string(),
                tier: Some(18),
                is_augment: false,
            },
        ];
        item.augment_ambiguous = true;
        item.augment_uncertain = true;
        let remembered = RememberedGearSlot {
            equip_slot: "Head".to_string(),
            item_id: 42096,
            fingerprint: "42096|Item 42096|Epic|MambaStrikeEvasion:18:0,WerewolfBoost:12:0,WerewolfBoost:18:1"
                .to_string(),
            augment_power: Some("WerewolfBoost".to_string()),
        };
        let mut candidates = vec![item];
        apply_remembered_augment_override(&mut candidates, &remembered);
        let mods = &candidates[0].mods;
        assert_eq!(mods.len(), 3);
        assert_eq!(
            mods.iter().filter(|m| m.is_augment).count(),
            1,
            "only the matching same-power index becomes augment"
        );
        assert!(mods[0].is_augment);
        assert!(!mods[1].is_augment);
        assert_eq!(mods[0].power_name, "WerewolfBoost");
        assert_eq!(mods[1].power_name, "WerewolfBoost");
        assert!(!candidates[0].augment_ambiguous);
        assert!(!candidates[0].augment_uncertain);
        assert_eq!(gear_fingerprint(&candidates[0]), remembered.fingerprint);
    }

    #[test]
    fn remembered_augment_override_blank_power_does_not_override_empty_named_mod() {
        // Mutant-killing pin for the blank `augment_power` filter in
        // `apply_remembered_augment_override`: a corrupt empty-named mod
        // (malformed TSysPowers JSON) paired with a blank stored remembered
        // augment must leave the candidate untouched. Without the filter the
        // empty mod would be marked augment (fingerprint below matches that
        // trial), the named mod would lose augment, and the flags cleared.
        let mut item = candidate(42096);
        item.mods = vec![
            EquippedGearMod {
                power_name: String::new(),
                tier: Some(18),
                is_augment: false,
            },
            EquippedGearMod {
                power_name: "PackAttackDmgMod".to_string(),
                tier: Some(18),
                is_augment: true,
            },
        ];
        item.augment_ambiguous = true;
        item.augment_uncertain = true;
        let remembered = RememberedGearSlot {
            equip_slot: "Head".to_string(),
            item_id: 42096,
            // Fingerprint of the trial that marks the empty-named mod augment.
            fingerprint: "42096|Item 42096|Epic|:18:1,PackAttackDmgMod:18:0".to_string(),
            augment_power: Some(String::new()),
        };
        let mut candidates = vec![item];
        apply_remembered_augment_override(&mut candidates, &remembered);
        let mods = &candidates[0].mods;
        assert!(
            !mods[0].is_augment,
            "blank remembered power must not augment the empty-named mod"
        );
        assert!(mods[1].is_augment, "named mod keeps its augment flag");
        assert!(candidates[0].augment_ambiguous);
        assert!(candidates[0].augment_uncertain);
        assert_eq!(
            gear_fingerprint(&candidates[0]),
            "42096|Item 42096|Epic|:18:0,PackAttackDmgMod:18:1"
        );
    }

    #[test]
    fn apply_with_unknown_server_identity_uses_latest_snapshot() {
        let mut conn = setup();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES ('Alice','Dreva','manual')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_presets (id, character_id, name, target_level, target_rarity)
             VALUES (1, 'Alice@Unknown', 'Build', 90, 'Epic')",
            [],
        )
        .unwrap();
        // The report carries a real server, while the frontend's unset active
        // server still keys the character as Alice@Unknown.
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice', 'Dreva', 1, '{}')",
            [],
        )
        .unwrap();
        let snapshot_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, stack_size, item_name, slot, level, rarity,
                 tsys_powers, is_augmented)
             VALUES (?1, 42, 1, 'Helm', 'Head', 90, 'Epic', ?2, 1)",
            rusqlite::params![
                snapshot_id,
                powers_json(&[("A", 1), ("B", 2), ("C", 3), ("D", 4), ("E", 5)])
            ],
        )
        .unwrap();
        assert!(character_exists(&conn, "Alice@Unknown").unwrap());
        let candidates = equipped_candidates_from_conn(&conn, "Alice", None).unwrap();
        let head = candidate_for(&candidates, "Head");
        remember_build_gear_in_conn(
            &mut conn,
            "Alice@Unknown",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: head,
            }],
        )
        .unwrap();

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Unknown").unwrap();
        assert_eq!(result.applied, 1);
        assert!(result.skipped.is_empty());
    }

    #[test]
    fn picker_identity_and_remembered_override_use_canonical_snapshot_server() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        for requested in [None, Some(""), Some("Unknown"), Some("Dreva")] {
            let identity = CanonicalCharacterIdentity::resolve(&conn, "Alice", requested).unwrap();
            assert_eq!(identity.character_id, "Alice@Dreva");
            assert_eq!(
                identity.source,
                if requested == Some("Dreva") {
                    super::super::character_identity::CharacterIdentitySource::RequestedServer
                } else {
                    super::super::character_identity::CharacterIdentitySource::LatestSnapshot
                }
            );
        }

        let data = GameData::empty();
        let raw = equipped_gear_candidates_with_remembered(&conn, "Alice", None, &data).unwrap();
        let head = candidate_for(&raw, "Head");
        assert!(
            head.augment_ambiguous,
            "unknown powers leave many valid removals"
        );
        let chosen_index = 0;
        let mut chosen = head.clone();
        for (index, mod_row) in chosen.mods.iter_mut().enumerate() {
            mod_row.is_augment = index == chosen_index;
        }
        chosen.augment_ambiguous = false;
        chosen.augment_uncertain = false;
        let fingerprint = gear_fingerprint(&chosen);
        conn.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint, augment_power)
             VALUES ('Alice@Dreva', 'Head', 42, ?1, ?2)",
            rusqlite::params![fingerprint, &chosen.mods[chosen_index].power_name],
        )
        .unwrap();

        let overridden =
            equipped_gear_candidates_with_remembered(&conn, "Alice", None, &data).unwrap();
        let picked = candidate_for(&overridden, "Head");
        assert_eq!(picked.mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(picked.mods[chosen_index].is_augment);
        assert!(!picked.augment_ambiguous);
        assert_eq!(gear_fingerprint(&picked), fingerprint);
    }

    #[test]
    fn picker_uses_unknown_server_snapshot_when_unique_user_server_resolves() {
        let conn = setup();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES ('Alice','Dreva','manual')",
            [],
        )
        .unwrap();
        let snapshot_id = seed_rarity_snapshot_for(&conn, "Alice", "Unknown");
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        let data = GameData::empty();
        let raw = equipped_gear_candidates_with_remembered(&conn, "Alice", None, &data).unwrap();
        let head = candidate_for(&raw, "Head");
        assert_eq!(head.item_id, 42);
    }

    #[test]
    fn apply_uses_unknown_server_snapshot_when_unique_user_server_resolves() {
        let conn = setup();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES ('Alice','Dreva','manual')",
            [],
        )
        .unwrap();
        seed_preset(&conn);
        let snapshot_id = seed_rarity_snapshot_for(&conn, "Alice", "Unknown");
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        let candidates = equipped_candidates_from_conn(&conn, "Alice", None).unwrap();
        let head = candidate_for(&candidates, "Head");
        remember_fingerprint(
            &conn,
            "Alice@Dreva",
            "Head",
            head.item_id,
            &gear_fingerprint(&head),
        );
        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();
        assert_eq!(result.applied, 1);
        assert!(result.skipped.is_empty());
        let applied_item_id: i64 = conn
            .query_row(
                "SELECT item_id FROM build_preset_slot_items
                 WHERE preset_id = 1 AND equip_slot = 'Head'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(applied_item_id, 42);
    }

    #[test]
    fn planner_queries_trim_stored_server_names() {
        let conn = setup();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES ('Alice',' Dreva ','manual')",
            [],
        )
        .unwrap();
        let snapshot_id = seed_rarity_snapshot_for(&conn, "Alice", " Dreva ");
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        assert!(character_exists(&conn, "Alice@Dreva").unwrap());
        let data = GameData::empty();
        let raw = equipped_gear_candidates_with_remembered(&conn, "Alice", None, &data).unwrap();
        let head = candidate_for(&raw, "Head");
        assert_eq!(head.item_id, 42);
    }

    #[test]
    fn apply_uses_remembered_augment_override_for_matching_and_mods() {
        let conn = setup();
        seed_preset(&conn);
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Legendary"),
            6,
            None,
            Some(true),
        );
        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let mut head = candidate_for(&candidates, "Head");
        let inferred = head
            .mods
            .iter()
            .position(|m| m.is_augment)
            .expect("inference marks one augment");
        let chosen_index = if inferred == 0 { 1 } else { 0 };
        let chosen_name = head.mods[chosen_index].power_name.clone();
        for m in &mut head.mods {
            m.is_augment = m.power_name == chosen_name;
        }
        head.augment_ambiguous = false;
        remember_gear_in_conn(
            &conn,
            "Alice@Dreva",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: head,
            }],
        )
        .unwrap();

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();
        assert_eq!(result.applied, 1);
        assert!(result.skipped.is_empty());
        let mut stmt = conn
            .prepare(
                "SELECT power_name, is_augment FROM build_preset_mods
                 WHERE preset_id = 1 AND equip_slot = 'Head' ORDER BY sort_order",
            )
            .unwrap();
        let rows: Vec<(String, i32)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows.len(), 6);
        let augment_names: Vec<&str> = rows
            .iter()
            .filter(|(_, is_aug)| *is_aug != 0)
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(augment_names, vec![chosen_name.as_str()]);
    }

    #[test]
    fn remembered_gear_is_scoped_by_character() {
        let conn = setup();
        remember_gear_in_conn(
            &conn,
            "Alice@Dreva",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: candidate(1),
            }],
        )
        .unwrap();
        assert!(
            remembered_gear_from_conn(&conn, "Bob@Dreva")
                .unwrap()
                .is_empty()
        );
    }

    use crate::db::inventory_commands::TsysPower;

    fn powers_json(powers: &[(&str, i64)]) -> String {
        serde_json::to_string(
            &powers
                .iter()
                .map(|(power, tier)| TsysPower {
                    power: (*power).to_string(),
                    tier: *tier,
                })
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }

    fn seed_snapshot(conn: &Connection, powers: &[(&str, i64)]) {
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice', 'Dreva', 1, '{}')",
            [],
        )
        .unwrap();
        let snapshot_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, stack_size, item_name, slot, level, rarity, tsys_powers)
             VALUES (?1, 42, 1, 'Helm', 'Head', 90, 'Epic', ?2)",
            rusqlite::params![snapshot_id, powers_json(powers)],
        )
        .unwrap();
    }

    fn seed_preset(conn: &Connection) {
        conn.execute(
            "INSERT INTO build_presets (id, character_id, name, target_level, target_rarity)
             VALUES (1, 'Alice@Dreva', 'Build', 90, 'Epic')",
            [],
        )
        .unwrap();
    }

    fn seed_rarity_snapshot(conn: &Connection) -> i64 {
        seed_rarity_snapshot_for(conn, "Alice", "Dreva")
    }

    fn seed_rarity_snapshot_for(conn: &Connection, name: &str, server: &str) -> i64 {
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES (?1, ?2, 1, '{}')",
            rusqlite::params![name, server],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn seed_rarity_item_raw(
        conn: &Connection,
        snapshot_id: i64,
        slot: &str,
        rarity: Option<&str>,
        tsys_powers: Option<&str>,
        imbue: Option<&str>,
        is_augmented: Option<bool>,
    ) {
        conn.execute(
            "INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, stack_size, item_name, slot, level, rarity,
                 tsys_powers, tsys_imbue_power, is_augmented)
             VALUES (?1, 42, 1, 'Item', ?2, 90, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                snapshot_id,
                slot,
                rarity,
                tsys_powers,
                imbue,
                is_augmented.map(|v| v as i32),
            ],
        )
        .unwrap();
    }

    fn seed_rarity_item(
        conn: &Connection,
        snapshot_id: i64,
        slot: &str,
        rarity: Option<&str>,
        power_count: usize,
        imbue: Option<&str>,
        is_augmented: Option<bool>,
    ) {
        let powers = serde_json::to_string(
            &(0..power_count)
                .map(|i| TsysPower {
                    power: format!("Power{i}"),
                    tier: i as i64 + 1,
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
        seed_rarity_item_raw(
            conn,
            snapshot_id,
            slot,
            rarity,
            Some(&powers),
            imbue,
            is_augmented,
        );
    }

    fn candidate_for(candidates: &[EquippedSlotCandidates], slot: &str) -> EquippedCandidate {
        candidates
            .iter()
            .find(|entry| entry.equip_slot == slot)
            .unwrap_or_else(|| panic!("missing candidate slot {slot}"))
            .candidates[0]
            .clone()
    }

    fn remember_fingerprint(
        conn: &Connection,
        character_id: &str,
        equip_slot: &str,
        item_id: i64,
        fingerprint: &str,
    ) {
        conn.execute(
            "INSERT INTO build_remembered_gear (character_id, equip_slot, item_id, fingerprint)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(character_id, equip_slot) DO UPDATE SET
                item_id = excluded.item_id,
                fingerprint = excluded.fingerprint,
                updated_at = datetime('now')",
            rusqlite::params![character_id, equip_slot, item_id, fingerprint],
        )
        .unwrap();
    }

    fn stored_fingerprint(conn: &Connection, character_id: &str, equip_slot: &str) -> String {
        conn.query_row(
            "SELECT fingerprint FROM build_remembered_gear
             WHERE character_id = ?1 AND equip_slot = ?2",
            rusqlite::params![character_id, equip_slot],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn missing_rarity_infers_from_mod_shape() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot(&conn);
        // 5 regular mods, unaugmented -> Legendary.
        seed_rarity_item(&conn, snapshot_id, "Head", None, 5, None, Some(false));
        seed_rarity_item(&conn, snapshot_id, "Ring", None, 5, None, None);
        // 4 regular mods -> Epic (IsAugmented null).
        seed_rarity_item(&conn, snapshot_id, "Chest", None, 4, None, None);
        // 3 regular mods -> Uncommon.
        seed_rarity_item(&conn, snapshot_id, "Legs", None, 3, None, Some(false));
        // 6 powers with IsAugmented true -> 5 regular + augment, Legendary.
        seed_rarity_item(&conn, snapshot_id, "Feet", None, 6, None, Some(true));
        // 5 powers with IsAugmented true -> 4 regular + augment, Epic.
        seed_rarity_item(&conn, snapshot_id, "Hands", None, 5, None, Some(true));
        // 6 powers with missing IsAugmented -> Legendary, still flagged.
        seed_rarity_item(&conn, snapshot_id, "MainHand", None, 6, None, None);
        // Explicit imbue is separate from the regular mods.
        seed_rarity_item(
            &conn,
            snapshot_id,
            "OffHand",
            None,
            5,
            Some("ImbuePower"),
            None,
        );
        // Empty-string rarity is missing, not a rarity to keep verbatim.
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Necklace",
            Some(""),
            5,
            None,
            Some(false),
        );

        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();

        let head = candidate_for(&candidates, "Head");
        assert_eq!(head.slot_rarity, "Legendary");
        assert_eq!(head.mods.len(), 5);
        assert!(!head.augment_uncertain);
        assert!(!head.mods.iter().any(|m| m.is_augment));

        let ring = candidate_for(&candidates, "Ring");
        assert_eq!(ring.slot_rarity, "Legendary");
        assert_eq!(ring.mods.len(), 5);
        assert!(!ring.augment_uncertain);
        assert!(!ring.mods.iter().any(|m| m.is_augment));

        let chest = candidate_for(&candidates, "Chest");
        assert_eq!(chest.slot_rarity, "Epic");
        assert_eq!(chest.mods.len(), 4);
        assert!(!chest.augment_uncertain);

        let legs = candidate_for(&candidates, "Legs");
        assert_eq!(legs.slot_rarity, "Uncommon");
        assert_eq!(legs.mods.len(), 3);
        assert!(!legs.augment_uncertain);

        let feet = candidate_for(&candidates, "Feet");
        assert_eq!(feet.slot_rarity, "Legendary");
        assert_eq!(feet.mods.len(), 6);
        assert_eq!(feet.mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(!feet.augment_uncertain);

        let hands = candidate_for(&candidates, "Hands");
        assert_eq!(hands.slot_rarity, "Epic");
        assert_eq!(hands.mods.len(), 5);
        assert_eq!(hands.mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(!hands.augment_uncertain);

        let main_hand = candidate_for(&candidates, "MainHand");
        assert_eq!(main_hand.slot_rarity, "Legendary");
        assert_eq!(main_hand.mods.len(), 6);
        assert!(!main_hand.mods.iter().any(|m| m.is_augment));
        assert!(
            main_hand.augment_uncertain,
            "missing IsAugmented still flags the over-capacity shape"
        );

        let off_hand = candidate_for(&candidates, "OffHand");
        assert_eq!(off_hand.slot_rarity, "Legendary");
        assert_eq!(off_hand.mods.len(), 6);
        assert_eq!(off_hand.mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(!off_hand.augment_uncertain);

        let necklace = candidate_for(&candidates, "Necklace");
        assert_eq!(necklace.slot_rarity, "Legendary");
        assert_eq!(necklace.mods.len(), 5);
        assert!(!necklace.augment_uncertain);
    }

    #[test]
    fn missing_rarity_belt_and_racial_use_slot_defaults() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(&conn, snapshot_id, "Waist", None, 1, None, Some(false));
        seed_rarity_item(&conn, snapshot_id, "Racial", None, 0, None, Some(false));

        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();

        let belt = candidate_for(&candidates, "Belt");
        assert_eq!(belt.slot_rarity, "Uncommon");
        assert_eq!(belt.mods.len(), 1);
        assert!(!belt.augment_uncertain);

        let racial = candidate_for(&candidates, "Racial");
        assert_eq!(racial.slot_rarity, "Common");
        assert!(racial.mods.is_empty());
    }

    #[test]
    fn explicit_rarity_is_preserved_even_with_fewer_powers() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Legendary"),
            2,
            None,
            Some(false),
        );
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Chest",
            Some("ReportRarity"),
            0,
            None,
            None,
        );

        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();

        let head = candidate_for(&candidates, "Head");
        assert_eq!(head.slot_rarity, "Legendary");
        assert_eq!(head.mods.len(), 2);
        assert!(!head.augment_uncertain);

        let chest = candidate_for(&candidates, "Chest");
        assert_eq!(chest.slot_rarity, "ReportRarity");
    }

    #[test]
    fn missing_rarity_belt_with_many_powers_stays_uncommon() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Waist",
            None,
            4,
            Some("BeltImbue"),
            Some(false),
        );

        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let belt = candidate_for(&candidates, "Belt");
        assert_eq!(belt.slot_rarity, "Uncommon");
        assert_eq!(belt.mods.len(), 4, "imbue augment is stripped on Belt");
        assert!(!belt.mods.iter().any(|m| m.is_augment));
        assert!(belt.augment_uncertain);
    }

    #[test]
    fn missing_rarity_imbue_takes_precedence_over_is_augmented() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            None,
            5,
            Some("ImbuePower"),
            Some(true),
        );
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Chest",
            None,
            4,
            Some("ImbuePower"),
            Some(true),
        );

        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();

        let head = candidate_for(&candidates, "Head");
        assert_eq!(head.slot_rarity, "Legendary");
        assert_eq!(head.mods.len(), 6);
        assert_eq!(head.mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(!head.augment_uncertain);

        let chest = candidate_for(&candidates, "Chest");
        assert_eq!(chest.slot_rarity, "Epic");
        assert_eq!(chest.mods.len(), 5);
        assert_eq!(chest.mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(!chest.augment_uncertain);
    }

    #[test]
    fn missing_rarity_handles_empty_and_malformed_power_json() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item_raw(&conn, snapshot_id, "Head", None, Some(""), None, Some(true));
        seed_rarity_item_raw(
            &conn,
            snapshot_id,
            "Chest",
            None,
            Some("not-json"),
            None,
            Some(true),
        );
        seed_rarity_item_raw(
            &conn,
            snapshot_id,
            "Legs",
            None,
            Some("[]"),
            None,
            Some(true),
        );
        seed_rarity_item_raw(
            &conn,
            snapshot_id,
            "Feet",
            None,
            Some(""),
            None,
            Some(false),
        );
        seed_rarity_item_raw(
            &conn,
            snapshot_id,
            "Hands",
            None,
            Some("not-json"),
            None,
            Some(false),
        );
        seed_rarity_item_raw(&conn, snapshot_id, "Necklace", None, None, None, Some(true));

        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();

        for slot in ["Head", "Chest", "Legs", "Necklace"] {
            let candidate = candidate_for(&candidates, slot);
            assert_eq!(candidate.slot_rarity, "Uncommon", "{slot}");
            assert!(candidate.mods.is_empty(), "{slot}");
            assert!(
                candidate.augment_uncertain,
                "{slot}: augmented row with unreadable powers stays flagged"
            );
        }
        for slot in ["Feet", "Hands"] {
            let candidate = candidate_for(&candidates, slot);
            assert_eq!(candidate.slot_rarity, "Uncommon", "{slot}");
            assert!(candidate.mods.is_empty(), "{slot}");
            assert!(!candidate.augment_uncertain, "{slot}");
        }
    }

    #[test]
    fn missing_rarity_zero_powers_augmented_is_uncommon_and_flagged() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(&conn, snapshot_id, "Head", None, 0, None, Some(true));

        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let head = candidate_for(&candidates, "Head");
        assert_eq!(head.slot_rarity, "Uncommon");
        assert!(head.mods.is_empty());
        assert!(head.augment_uncertain);
    }

    #[test]
    fn equipped_candidates_use_game_data_to_pick_balanced_augment() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot(&conn);
        let powers = powers_json(&[
            ("WerewolfBoost", 18),
            ("SeeRedCheaper", 18),
            ("SanguineFangsBoost", 18),
            ("UnarmedMeleeEvasion", 18),
            ("PackAttackDmgMod", 18),
            ("MambaStrikeEvasion", 18),
        ]);
        seed_rarity_item_raw(
            &conn,
            snapshot_id,
            "Head",
            Some("Legendary"),
            Some(&powers),
            None,
            Some(true),
        );

        let mut data = GameData::empty();
        for (i, (name, skill)) in [
            ("WerewolfBoost", "Werewolf"),
            ("SeeRedCheaper", "Werewolf"),
            ("SanguineFangsBoost", "Werewolf"),
            ("UnarmedMeleeEvasion", "Unarmed"),
            ("PackAttackDmgMod", "Werewolf"),
            ("MambaStrikeEvasion", "Unarmed"),
        ]
        .into_iter()
        .enumerate()
        {
            let key = format!("power_{i}");
            data.tsys.client_info.insert(
                key.clone(),
                TsysClientInfo {
                    internal_name: Some(name.to_string()),
                    skill: Some(skill.to_string()),
                    slots: vec![],
                    prefix: None,
                    suffix: None,
                    tiers: std::collections::HashMap::new(),
                    is_unavailable: None,
                    is_hidden_from_transmutation: None,
                    raw_json: serde_json::Value::Null,
                },
            );
            data.tsys_internal_name_index.insert(name.to_string(), key);
        }

        let candidates =
            equipped_candidates_from_conn_with_catalog(&conn, "Alice", Some("Dreva"), &data)
                .unwrap();
        let head = candidate_for(&candidates, "Head");
        assert_eq!(head.mods.len(), 6);
        assert_eq!(head.mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(head.mods[4].is_augment);
        assert_eq!(head.mods[4].power_name, "PackAttackDmgMod");
        assert!(!head.mods[5].is_augment);
    }

    #[test]
    fn apply_old_epic_fingerprint_is_no_candidate() {
        let conn = setup();
        seed_preset(&conn);
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(&conn, snapshot_id, "Head", None, 5, None, Some(false));
        let stale = "42|Item|Epic|Power0:1:0,Power1:2:0,Power2:3:0,Power3:4:0,Power4:5:0";
        remember_fingerprint(&conn, "Alice@Dreva", "Head", 42, stale);

        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let head = candidate_for(&candidates, "Head");
        assert_eq!(head.slot_rarity, "Legendary");
        assert_eq!(
            gear_fingerprint(&head),
            "42|Item|Legendary|Power0:1:0,Power1:2:0,Power2:3:0,Power3:4:0,Power4:5:0"
        );

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();

        assert_eq!(result.applied, 0);
        assert_eq!(result.skipped.len(), 1);
        assert_eq!(result.skipped[0].reason, "no-candidate");
        assert_eq!(stored_fingerprint(&conn, "Alice@Dreva", "Head"), stale);
    }

    #[test]
    fn apply_old_empty_rarity_fingerprint_is_no_candidate() {
        let conn = setup();
        seed_preset(&conn);
        let snapshot_id = seed_rarity_snapshot(&conn);
        // Legacy rows can carry a blank reported rarity (`Some("")`) instead
        // of NULL. The old fingerprint path kept that blank verbatim
        // (None alone fell back to "Epic"), so an old stored fingerprint has
        // an empty rarity segment. Current candidates run blank rarity
        // through inference like NULL: 5 regular mods infer Legendary —
        // never Epic-by-default, never the blank verbatim.
        seed_rarity_item(&conn, snapshot_id, "Head", Some(""), 5, None, Some(false));
        let stale = "42|Item||Power0:1:0,Power1:2:0,Power2:3:0,Power3:4:0,Power4:5:0";
        remember_fingerprint(&conn, "Alice@Dreva", "Head", 42, stale);

        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let head = candidate_for(&candidates, "Head");
        assert_eq!(head.slot_rarity, "Legendary");
        assert_eq!(
            gear_fingerprint(&head),
            "42|Item|Legendary|Power0:1:0,Power1:2:0,Power2:3:0,Power3:4:0,Power4:5:0"
        );

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();

        assert_eq!(result.applied, 0);
        assert_eq!(result.skipped.len(), 1);
        assert_eq!(result.skipped[0].reason, "no-candidate");
        assert_eq!(stored_fingerprint(&conn, "Alice@Dreva", "Head"), stale);
    }

    #[test]
    fn blank_imbue_power_is_treated_as_absent_for_inference_and_classification() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot(&conn);
        // A blank TSysImbuePower is not an augment signal: 5 powers with
        // IsAugmented true means 4 regular + augment -> Epic, and the
        // classifier marks only the last reported power as the augment.
        seed_rarity_item(&conn, snapshot_id, "Head", None, 5, Some(""), Some(true));
        // Blank imbue on a non-augmented row: 4 regular mods, no augment.
        seed_rarity_item(&conn, snapshot_id, "Chest", None, 4, Some(""), Some(false));

        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();

        let head = candidate_for(&candidates, "Head");
        assert_eq!(
            head.slot_rarity, "Epic",
            "blank imbue must not count as an explicit augment in inference"
        );
        assert_eq!(head.mods.len(), 5);
        assert_eq!(head.mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(head.mods.last().unwrap().is_augment);
        assert!(
            !head.mods.iter().any(|m| m.power_name.is_empty()),
            "blank imbue must not be pushed as an augment mod"
        );
        assert!(!head.augment_uncertain);

        let chest = candidate_for(&candidates, "Chest");
        assert_eq!(chest.slot_rarity, "Epic");
        assert_eq!(chest.mods.len(), 4);
        assert!(!chest.mods.iter().any(|m| m.is_augment));
        assert!(!chest.mods.iter().any(|m| m.power_name.is_empty()));
        assert!(!chest.augment_uncertain);
    }

    #[test]
    fn apply_stale_fingerprint_is_no_candidate() {
        let conn = setup();
        seed_preset(&conn);
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(&conn, snapshot_id, "Head", None, 5, None, Some(false));
        remember_fingerprint(
            &conn,
            "Alice@Dreva",
            "Head",
            42,
            "42|Item|Epic|OtherPower:1:0",
        );

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();

        assert_eq!(result.applied, 0);
        assert_eq!(result.skipped.len(), 1);
        assert_eq!(result.skipped[0].reason, "no-candidate");
        assert_eq!(
            stored_fingerprint(&conn, "Alice@Dreva", "Head"),
            "42|Item|Epic|OtherPower:1:0"
        );
        let rows = remembered_gear_from_conn(&conn, "Alice@Dreva").unwrap();
        assert_eq!(rows[0].fingerprint, "42|Item|Epic|OtherPower:1:0");
    }

    #[test]
    fn explicit_rarity_fingerprint_match_stays_unchanged() {
        let conn = setup();
        seed_preset(&conn);
        let snapshot_id = seed_rarity_snapshot(&conn);
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Legendary"),
            5,
            None,
            Some(false),
        );
        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let head = candidate_for(&candidates, "Head");
        let fingerprint = gear_fingerprint(&head);
        remember_fingerprint(&conn, "Alice@Dreva", "Head", 42, &fingerprint);

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();
        assert_eq!(result.applied, 1);
        assert!(result.skipped.is_empty());
        assert_eq!(
            stored_fingerprint(&conn, "Alice@Dreva", "Head"),
            fingerprint
        );

        // Any fingerprint mismatch is no-candidate, even for explicit rarity.
        remember_fingerprint(
            &conn,
            "Alice@Dreva",
            "Head",
            42,
            "42|Item|Legendary|OtherPower:1:0",
        );
        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();
        assert_eq!(result.applied, 0);
        assert_eq!(result.skipped[0].reason, "no-candidate");
    }

    #[test]
    fn apply_resolves_a_fingerprinted_copy_among_same_type_items() {
        let conn = setup();
        seed_preset(&conn);
        // Two owned copies of type 42; only the Ice copy is remembered.
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice', 'Dreva', 1, '{}')",
            [],
        )
        .unwrap();
        let snapshot_id = conn.last_insert_rowid();
        for powers in [
            powers_json(&[("FirePower", 4)]),
            powers_json(&[("IcePower", 2)]),
        ] {
            conn.execute(
                "INSERT INTO character_snapshot_items
                    (item_snapshot_id, type_id, stack_size, item_name, slot, level, rarity, tsys_powers)
                 VALUES (?1, 42, 1, 'Helm', 'Head', 90, 'Epic', ?2)",
                rusqlite::params![snapshot_id, powers],
            )
            .unwrap();
        }
        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let ice = candidates[0]
            .candidates
            .iter()
            .find(|c| c.mods.iter().any(|m| m.power_name == "IcePower"))
            .unwrap();
        remember_gear_in_conn(
            &conn,
            "Alice@Dreva",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: (*ice).clone(),
            }],
        )
        .unwrap();

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();
        assert_eq!(result.applied, 1);
        assert!(result.skipped.is_empty());
        let (item_id, item_name, item_level): (i64, String, i32) = conn
            .query_row(
                "SELECT item_id, item_name, slot_level FROM build_preset_slot_items
                 WHERE preset_id = 1 AND equip_slot = 'Head'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(item_id, 42);
        assert_eq!(item_name, "Helm");
        assert_eq!(item_level, 90);
        let mods: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM build_preset_mods WHERE preset_id = 1 AND power_name = 'IcePower'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(mods, 1);
    }

    #[test]
    fn apply_reports_skip_reasons_and_partial_success() {
        let conn = setup();
        seed_preset(&conn);
        seed_snapshot(&conn, &[("FirePower", 4)]);
        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let head = candidates[0].candidates[0].clone();
        remember_gear_in_conn(
            &conn,
            "Alice@Dreva",
            &[
                RememberedGearInput {
                    equip_slot: "Head".to_string(),
                    item: head,
                },
                RememberedGearInput {
                    equip_slot: "Ring".to_string(),
                    item: candidate(99),
                },
            ],
        )
        .unwrap();

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();
        assert_eq!(result.applied, 1);
        assert_eq!(result.skipped.len(), 1);
        assert_eq!(result.skipped[0].slot, "Ring");
        assert_eq!(result.skipped[0].reason, "no-candidate");
    }

    #[test]
    fn apply_refuses_a_preset_for_another_character() {
        let conn = setup();
        seed_preset(&conn);
        assert!(
            apply_remembered_gear_in_conn(&conn, 1, "Bob@Dreva")
                .unwrap_err()
                .contains("belongs to")
        );
    }

    #[test]
    fn apply_skips_augment_uncertain_candidate() {
        let conn = setup();
        seed_preset(&conn);
        // Epic base is 4; five powers with no augment flag is over-full, so
        // the candidate is flagged and must be reported, not imported (M1).
        seed_snapshot(&conn, &[("A", 1), ("B", 2), ("C", 3), ("D", 4), ("E", 5)]);
        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let head = candidates[0].candidates[0].clone();
        assert!(head.augment_uncertain);
        remember_gear_in_conn(
            &conn,
            "Alice@Dreva",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: head,
            }],
        )
        .unwrap();

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();
        assert_eq!(result.applied, 0);
        assert_eq!(result.skipped.len(), 1);
        assert_eq!(result.skipped[0].slot, "Head");
        assert_eq!(result.skipped[0].reason, "augment-uncertain");
        let slot_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM build_preset_slot_items WHERE preset_id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(slot_rows, 0);
    }

    #[test]
    fn fingerprint_match_with_identical_copies_is_ambiguous() {
        let conn = setup();
        seed_preset(&conn);
        seed_snapshot(&conn, &[("FirePower", 4)]);
        // A second copy with the same fingerprint collides by design.
        let snapshot_id: i64 = conn
            .query_row(
                "SELECT id FROM character_item_snapshots LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, stack_size, item_name, slot, level, rarity, tsys_powers)
             VALUES (?1, 42, 1, 'Helm', 'Head', 90, 'Epic', ?2)",
            rusqlite::params![snapshot_id, powers_json(&[("FirePower", 4)])],
        )
        .unwrap();
        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let head = candidates[0].candidates[0].clone();
        remember_gear_in_conn(
            &conn,
            "Alice@Dreva",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: head,
            }],
        )
        .unwrap();

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();
        assert_eq!(result.applied, 0);
        assert_eq!(result.skipped.len(), 1);
        assert_eq!(result.skipped[0].slot, "Head");
        assert_eq!(result.skipped[0].reason, "ambiguous-type");
    }

    #[test]
    fn apply_preserves_untouched_slots() {
        let conn = setup();
        seed_preset(&conn);
        seed_snapshot(&conn, &[("FirePower", 4)]);
        // A Chest slot with its own mod must survive a Head-only apply.
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (1, 'Chest', 7, 'Cuirass', 90, 'Epic', 0, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_mods
                (preset_id, equip_slot, power_name, tier, is_augment, sort_order)
             VALUES (1, 'Chest', 'KeepMe', 3, 0, 0)",
            [],
        )
        .unwrap();
        let candidates = equipped_candidates_from_conn(&conn, "Alice", Some("Dreva")).unwrap();
        let head = candidates[0].candidates[0].clone();
        remember_gear_in_conn(
            &conn,
            "Alice@Dreva",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: head,
            }],
        )
        .unwrap();

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Dreva").unwrap();
        assert_eq!(result.applied, 1);
        let (item_id, item_name): (i64, String) = conn
            .query_row(
                "SELECT item_id, item_name FROM build_preset_slot_items
                 WHERE preset_id = 1 AND equip_slot = 'Chest'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(item_id, 7);
        assert_eq!(item_name, "Cuirass");
        let kept: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM build_preset_mods
                 WHERE preset_id = 1 AND equip_slot = 'Chest' AND power_name = 'KeepMe'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1);
    }

    #[test]
    fn apply_without_server_uses_latest_snapshot() {
        let conn = setup();
        conn.execute(
            "INSERT INTO build_presets (id, character_id, name, target_level, target_rarity)
             VALUES (1, 'Alice', 'Build', 90, 'Epic')",
            [],
        )
        .unwrap();
        // Older Dreva snapshot holds item 42; newer Zoltan snapshot holds 99.
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice', 'Dreva', 1, '{}')",
            [],
        )
        .unwrap();
        let old_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, stack_size, item_name, slot, level, rarity, tsys_powers)
             VALUES (?1, 42, 1, 'OldHelm', 'Head', 90, 'Epic', ?2)",
            rusqlite::params![old_id, powers_json(&[("FirePower", 4)])],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice', 'Zoltan', 2, '{}')",
            [],
        )
        .unwrap();
        let new_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, stack_size, item_name, slot, level, rarity, tsys_powers)
             VALUES (?1, 99, 1, 'NewHelm', 'Head', 90, 'Epic', ?2)",
            rusqlite::params![new_id, powers_json(&[("IcePower", 2)])],
        )
        .unwrap();
        let candidates = equipped_candidates_from_conn(&conn, "Alice", None).unwrap();
        let head = candidates[0].candidates[0].clone();
        assert_eq!(head.item_id, 99);
        let identity = CanonicalCharacterIdentity::resolve(&conn, "Alice", None).unwrap();
        assert_eq!(identity.character_id, "Alice@Zoltan");
        remember_gear_in_conn(
            &conn,
            &identity.character_id,
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: head,
            }],
        )
        .unwrap();

        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Unknown").unwrap();
        assert_eq!(result.applied, 1);
        let item_id: i64 = conn
            .query_row(
                "SELECT item_id FROM build_preset_slot_items
                 WHERE preset_id = 1 AND equip_slot = 'Head'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(item_id, 99);
    }

    #[test]
    fn character_exists_accepts_snapshot_sources() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot_for(&conn, "Alice", "Dreva");
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        assert!(character_exists(&conn, "Alice@Dreva").unwrap());
        assert!(!character_exists(&conn, "Alice@Other").unwrap());

        let unknown_snapshot = seed_rarity_snapshot_for(&conn, "Bob", "Unknown");
        seed_rarity_item(
            &conn,
            unknown_snapshot,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        assert!(
            character_exists(&conn, "Bob@Unknown").unwrap(),
            "Unknown fallback accepts a snapshot-only character"
        );
    }

    /// Whitespace alignment (TODO 55): a tab/newline-padded stored server
    /// resolves real in Rust (`real_server_name` trims Unicode whitespace)
    /// and must be found by the SQL existence check too — SQLite `TRIM`
    /// is spaces-only unless given an explicit character set.
    #[test]
    fn character_exists_accepts_tab_padded_server_row() {
        let conn = setup();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES ('Alice','\tDreva\n','manual')",
            [],
        )
        .unwrap();
        assert!(character_exists(&conn, "Alice@Dreva").unwrap());
    }

    /// Whitespace alignment (TODO 55): the remembered-gear wrapper must
    /// query snapshots under the RESOLVED (trimmed) identity name, not the
    /// raw padded argument — resolve() trims, but the exact-match snapshot
    /// SQL needs the trimmed value too.
    #[test]
    fn equipped_candidates_use_trimmed_identity_name() {
        let conn = setup();
        let snapshot_id = seed_rarity_snapshot_for(&conn, "Alice", "Dreva");
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        let data = GameData::empty();
        let raw = equipped_gear_candidates_with_remembered(&conn, " Alice ", Some("Dreva"), &data)
            .unwrap();
        let head = candidate_for(&raw, "Head");
        assert_eq!(head.slot_rarity, "Epic");
    }

    #[test]
    fn remember_build_gear_accepts_snapshot_only_real_identity() {
        let mut conn = setup();
        let snapshot_id = seed_rarity_snapshot_for(&conn, "Alice", "Dreva");
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        let data = GameData::empty();
        let raw = equipped_gear_candidates_with_remembered(&conn, "Alice", None, &data).unwrap();
        let head = candidate_for(&raw, "Head");

        remember_build_gear_in_conn(
            &mut conn,
            "Alice@Unknown",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: head.clone(),
            }],
        )
        .unwrap();
        let rows = remembered_gear_from_conn(&conn, "Alice@Dreva").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].equip_slot, "Head");
        assert_eq!(rows[0].item_id, 42);
        assert_eq!(rows[0].fingerprint, gear_fingerprint(&head));
    }

    #[test]
    fn remember_build_gear_accepts_unknown_user_row_with_real_snapshot() {
        let mut conn = setup();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source)
             VALUES ('Alice','Unknown','manual')",
            [],
        )
        .unwrap();
        let snapshot_id = seed_rarity_snapshot_for(&conn, "Alice", "Dreva");
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        let data = GameData::empty();
        let raw = equipped_gear_candidates_with_remembered(&conn, "Alice", None, &data).unwrap();
        let head = candidate_for(&raw, "Head");

        remember_build_gear_in_conn(
            &mut conn,
            "Alice@Unknown",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: head,
            }],
        )
        .unwrap();
        assert_eq!(
            remembered_gear_from_conn(&conn, "Alice@Dreva")
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn picker_apply_and_remember_persist_snapshot_only_canonical_identity() {
        let mut conn = setup();
        conn.execute(
            "INSERT INTO build_presets (id, character_id, name, target_level, target_rarity)
             VALUES (1, 'Alice@Unknown', 'Build', 90, 'Epic')",
            [],
        )
        .unwrap();
        let snapshot_id = seed_rarity_snapshot_for(&conn, "Alice", "Dreva");
        seed_rarity_item(
            &conn,
            snapshot_id,
            "Head",
            Some("Epic"),
            5,
            None,
            Some(true),
        );
        let data = GameData::empty();
        let raw = equipped_gear_candidates_with_remembered(&conn, "Alice", None, &data).unwrap();
        let head = candidate_for(&raw, "Head");
        remember_build_gear_in_conn(
            &mut conn,
            "Alice@Unknown",
            &[RememberedGearInput {
                equip_slot: "Head".to_string(),
                item: head.clone(),
            }],
        )
        .unwrap();
        let result = apply_remembered_gear_in_conn(&conn, 1, "Alice@Unknown").unwrap();
        assert_eq!(result.applied, 1);
        assert!(result.skipped.is_empty());
        assert_eq!(
            remembered_gear_from_conn(&conn, "Alice@Dreva")
                .unwrap()
                .len(),
            1
        );
        let owner: String = conn
            .query_row(
                "SELECT character_id FROM build_presets WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(owner, "Alice@Dreva");
    }
}

#[cfg(test)]
mod aggregate_save_tests {
    use super::*;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn
    }

    fn seed_preset(conn: &Connection, id: i64, character: &str) {
        conn.execute(
            "INSERT INTO build_presets
                (id, character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
             VALUES (?1, ?2, 'Original', 'Fire', NULL, 90, 'Epic', NULL)",
            rusqlite::params![id, character],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (?1, 'Head', 7, 'Existing', 90, 'Epic', 0, 0)",
            [id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_mods
                (preset_id, equip_slot, power_name, tier, is_augment, sort_order)
             VALUES (?1, 'Chest', 'KeepMe', 3, 0, 0)",
            [id],
        )
        .unwrap();
    }

    fn input(character: &str) -> SavePresetFullInput {
        SavePresetFullInput {
            character_id: character.to_string(),
            name: "Saved".to_string(),
            skill_primary: Some("Fire".to_string()),
            skill_secondary: None,
            target_level: 95,
            target_rarity: "Legendary".to_string(),
            notes: Some("note".to_string()),
            slot_items: vec![SaveSlotItemInput {
                equip_slot: "Head".to_string(),
                item_id: 42,
                item_name: Some("Helm".to_string()),
                slot_level: 95,
                slot_rarity: "Legendary".to_string(),
                is_crafted: false,
                is_masterwork: true,
                slot_skill_primary: Some("Fire".to_string()),
                slot_skill_secondary: None,
            }],
            mods: vec![BuildPresetModInput {
                equip_slot: "Head".to_string(),
                power_name: "Blaze".to_string(),
                tier: Some(4),
                is_augment: false,
                sort_order: 0,
            }],
            abilities: vec![BuildPresetAbilityInput {
                bar: "primary".to_string(),
                slot_position: 0,
                ability_id: 9,
                ability_name: Some("Fireball".to_string()),
            }],
            cp_recipes: vec![BuildPresetCpRecipeInput {
                equip_slot: "Head".to_string(),
                recipe_id: 3,
                recipe_name: Some("R".to_string()),
                cp_cost: 2,
                effect_type: "shamanic_infusion".to_string(),
                effect_key: "k".to_string(),
                sort_order: 0,
            }],
        }
    }

    #[test]
    fn aggregate_save_resolves_canonical_identity_for_unset_server() {
        let conn = setup();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES ('Alice','Dreva','manual')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice','Dreva',1,'{}')",
            [],
        )
        .unwrap();
        seed_preset(&conn, 1, "Alice@Dreva");

        let full = save_preset_full_in_conn(&conn, 1, &input("Alice@Unknown")).unwrap();
        assert_eq!(full.preset.character_id, "Alice@Dreva");

        let err = save_preset_full_in_conn(&conn, 1, &input("Alice@Other"))
            .err()
            .unwrap();
        assert!(err.contains("belongs to"), "unexpected error: {err}");
    }

    #[test]
    fn aggregate_save_replaces_children_and_matches_followup_read() {
        let conn = setup();
        seed_preset(&conn, 1, "Alice@Dreva");

        let full = save_preset_full_in_conn(&conn, 1, &input("Alice@Dreva")).unwrap();
        assert_eq!(full.preset.name, "Saved");
        assert_eq!(full.preset.target_level, 95);
        assert_eq!(full.slot_items.len(), 1);
        assert_eq!(full.slot_items[0].item_id, 42);
        assert_eq!(
            full.slot_items[0].slot_skill_primary.as_deref(),
            Some("Fire")
        );
        assert_eq!(full.mods.len(), 1);
        assert_eq!(full.mods[0].power_name, "Blaze");
        assert_eq!(full.abilities.len(), 1);
        assert_eq!(full.cp_recipes.len(), 1);

        let read = full_from_conn(&conn, 1).unwrap().unwrap();
        assert_eq!(read.preset.name, full.preset.name);
        assert_eq!(read.slot_items.len(), full.slot_items.len());
        assert_eq!(read.mods.len(), full.mods.len());
        assert_eq!(read.abilities.len(), full.abilities.len());
        assert_eq!(read.cp_recipes.len(), full.cp_recipes.len());
        let chest: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM build_preset_mods
                 WHERE preset_id = 1 AND equip_slot = 'Chest'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(chest, 0);
    }

    #[test]
    fn export_carries_every_child_row_after_aggregate_save() {
        let conn = setup();
        seed_preset(&conn, 1, "Alice@Dreva");
        save_preset_full_in_conn(&conn, 1, &input("Alice@Dreva")).unwrap();

        let code = export_build_preset_in_conn(&conn, 1).unwrap();
        let json = BASE64.decode(code.as_bytes()).unwrap();
        let exported: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert_eq!(exported["name"], "Saved");
        assert_eq!(exported["target_level"], 95);
        assert_eq!(exported["mods"].as_array().unwrap().len(), 1);
        assert_eq!(exported["mods"][0]["power_name"], "Blaze");
        assert_eq!(exported["slot_items"][0]["item_id"], 42);
        assert_eq!(exported["abilities"][0]["ability_name"], "Fireball");
        assert_eq!(exported["cp_recipes"][0]["recipe_id"], 3);
    }

    #[test]
    fn aggregate_save_rolls_back_on_mid_batch_failure() {
        let mut conn = setup();
        seed_preset(&conn, 1, "Alice@Dreva");
        // Force a DB failure after the deletes and slot-item INSERT have run.
        conn.execute_batch(
            "CREATE TRIGGER fail_mod_insert BEFORE INSERT ON build_preset_mods
             BEGIN SELECT RAISE(ABORT, 'forced mid-batch failure'); END;",
        )
        .unwrap();

        let err = {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .unwrap();
            let err = save_preset_full_in_conn(&tx, 1, &input("Alice@Dreva"))
                .err()
                .expect("forced mid-batch failure must fail the save");
            // Dropping the uncommitted tx rolls the whole batch back.
            err
        };
        assert!(err.contains("forced mid-batch failure"));

        let (item_id, item_name, chest_mods): (i64, String, i64) = conn
            .query_row(
                "SELECT (SELECT item_id FROM build_preset_slot_items
                          WHERE preset_id = 1 AND equip_slot = 'Head'),
                        (SELECT item_name FROM build_preset_slot_items
                          WHERE preset_id = 1 AND equip_slot = 'Head'),
                        (SELECT COUNT(*) FROM build_preset_mods
                          WHERE preset_id = 1 AND equip_slot = 'Chest')",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(item_id, 7);
        assert_eq!(item_name, "Existing");
        assert_eq!(chest_mods, 1);
        let name: String = conn
            .query_row("SELECT name FROM build_presets WHERE id = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(name, "Original");
    }

    #[test]
    fn aggregate_save_refuses_wrong_character_and_leaves_both_presets_untouched() {
        let conn = setup();
        seed_preset(&conn, 1, "Alice@Dreva");
        seed_preset(&conn, 2, "Bob@Dreva");

        let err = save_preset_full_in_conn(&conn, 1, &input("Bob@Dreva"))
            .err()
            .expect("wrong character must fail");
        assert!(err.contains("belongs to"));

        for (id, expected) in [(1, "Original"), (2, "Original")] {
            let name: String = conn
                .query_row(
                    "SELECT name FROM build_presets WHERE id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(name, expected);
            let items: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM build_preset_slot_items WHERE preset_id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(items, 1);
        }
    }

    #[test]
    fn aggregate_save_refuses_missing_preset() {
        let conn = setup();
        let err = save_preset_full_in_conn(&conn, 99, &input("Alice@Dreva"))
            .err()
            .expect("missing preset must fail");
        assert!(err.contains("does not exist"));
    }

    #[test]
    fn aggregate_save_rekeys_fallback_rows_after_identity_discovery() {
        let conn = setup();
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('Alice','Dreva',1,'{}')",
            [],
        )
        .unwrap();
        seed_preset(&conn, 1, "Alice@Unknown");
        conn.execute_batch(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES
                ('Alice@Unknown','Head',1,'1|OldHead|Epic|'),
                ('Alice@Unknown','Chest',2,'2|Chest|Epic|'),
                ('Alice@Dreva','Head',9,'9|RealHead|Epic|');",
        )
        .unwrap();

        let full = save_preset_full_in_conn(&conn, 1, &input("Alice@Dreva")).unwrap();
        assert_eq!(full.preset.character_id, "Alice@Dreva");
        let owner: String = conn
            .query_row(
                "SELECT character_id FROM build_presets WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(owner, "Alice@Dreva");

        let remembered: Vec<(String, String, i64)> = conn
            .prepare(
                "SELECT character_id, equip_slot, item_id
                 FROM build_remembered_gear ORDER BY equip_slot",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            remembered,
            vec![
                ("Alice@Dreva".into(), "Chest".into(), 2),
                ("Alice@Dreva".into(), "Head".into(), 9),
            ],
            "fallback rows move and the existing real-server row wins conflicts"
        );
        // Repeated canonical saves are idempotent.
        let full = save_preset_full_in_conn(&conn, 1, &input("Alice@Dreva")).unwrap();
        assert_eq!(full.preset.character_id, "Alice@Dreva");
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM build_remembered_gear", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn aggregate_save_rewrites_noncanonical_owner_key() {
        let conn = setup();
        seed_preset(&conn, 1, "Alice@ Dreva ");
        let full = save_preset_full_in_conn(&conn, 1, &input("Alice@Dreva")).unwrap();
        assert_eq!(full.preset.character_id, "Alice@Dreva");
        let owner: String = conn
            .query_row(
                "SELECT character_id FROM build_presets WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(owner, "Alice@Dreva");
    }
}

#[cfg(test)]
mod equipped_gear_tests {
    use super::*;
    use crate::db::inventory_commands::TsysPower;

    fn powers_json(powers: &[(&str, i64)]) -> String {
        serde_json::to_string(
            &powers
                .iter()
                .map(|(power, tier)| TsysPower {
                    power: (*power).to_string(),
                    tier: *tier,
                })
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }

    fn game_data_with_powers(powers: &[(&str, Option<&str>)]) -> GameData {
        let mut data = GameData::empty();
        for (i, (name, skill)) in powers.iter().enumerate() {
            let key = format!("power_{i}");
            data.tsys.client_info.insert(
                key.clone(),
                TsysClientInfo {
                    internal_name: Some((*name).to_string()),
                    skill: skill.map(|s| s.to_string()),
                    slots: vec![],
                    prefix: None,
                    suffix: None,
                    tiers: std::collections::HashMap::new(),
                    is_unavailable: None,
                    is_hidden_from_transmutation: None,
                    raw_json: serde_json::Value::Null,
                },
            );
            data.tsys_internal_name_index
                .insert((*name).to_string(), key);
        }
        data
    }

    #[test]
    fn maps_game_slots_to_planner_slots() {
        assert_eq!(planner_slot_for("Waist"), Some("Belt"));
        assert_eq!(planner_slot_for("MainHand"), Some("MainHand"));
        assert_eq!(planner_slot_for("Ring"), Some("Ring"));
        assert_eq!(planner_slot_for("Racial"), Some("Racial"));
        // Slots the planner doesn't model are skipped.
        assert_eq!(planner_slot_for("MountGlamour"), None);
        assert_eq!(planner_slot_for("Banner"), None);
        assert_eq!(planner_slot_for("Saddle"), None);
    }

    #[test]
    fn rarity_rank_orders_ascending() {
        assert!(rarity_rank("Legendary") > rarity_rank("Epic"));
        assert!(rarity_rank("Epic") > rarity_rank("Rare"));
        assert!(rarity_rank("Rare") > rarity_rank("Uncommon"));
        assert_eq!(rarity_rank("Common"), 0);
        assert_eq!(rarity_rank("nonsense"), 0);
    }

    /// Real row: "Infuriating Truffle Hat of Bovinity" from the 2026-12-10
    /// Storage report. Legendary has 5 base slots; the 6th power is the
    /// augment (confirmed against the in-game item card by the user).
    #[test]
    fn augmented_legendary_marks_last_extra_power_as_augment() {
        use crate::db::inventory_commands::TsysPower;
        let powers = serde_json::to_string(&vec![
            TsysPower {
                tier: 18,
                power: "CowTauntBoost".to_string(),
            },
            TsysPower {
                tier: 18,
                power: "UnarmedMeleeEvasion".to_string(),
            },
            TsysPower {
                tier: 12,
                power: "InfuriatingFistEliteMitigation".to_string(),
            },
            TsysPower {
                tier: 6,
                power: "CowStampedeMitigation".to_string(),
            },
            TsysPower {
                tier: 18,
                power: "UnarmedTaunt".to_string(),
            },
            TsysPower {
                tier: 9,
                power: "CowBoost".to_string(),
            },
        ])
        .unwrap();

        let (mods, uncertain) =
            classify_equipped_mods("Head", true, Some(&powers), None, None, "Legendary");

        assert!(!uncertain);
        assert_eq!(mods.len(), 6);
        assert_eq!(mods.iter().filter(|m| m.is_augment).count(), 1);
        assert_eq!(mods[5].power_name, "CowBoost");
        assert!(mods[5].is_augment);
        assert!(mods[..5].iter().all(|m| !m.is_augment));
    }

    /// Real row: "Incredible Werewolf Champron of Lycanthropy" (report
    /// 2026-12-12). The in-game tooltip's AUGMENT is PackAttackDmgMod (index
    /// 4), while a post-augment transmute left the regular Unarmed mod last
    /// in TSysPowers — treating the last entry as augment creates 4
    /// Lycanthropy regular mods and trips the max-3 skill cap.
    #[test]
    fn augmented_legendary_picks_balanced_augment_not_trailing_regular() {
        let data = game_data_with_powers(&[
            ("WerewolfBoost", Some("Werewolf")),
            ("SeeRedCheaper", Some("Werewolf")),
            ("SanguineFangsBoost", Some("Werewolf")),
            ("UnarmedMeleeEvasion", Some("Unarmed")),
            ("PackAttackDmgMod", Some("Werewolf")),
            ("MambaStrikeEvasion", Some("Unarmed")),
        ]);
        let powers = powers_json(&[
            ("WerewolfBoost", 18),
            ("SeeRedCheaper", 18),
            ("SanguineFangsBoost", 18),
            ("UnarmedMeleeEvasion", 18),
            ("PackAttackDmgMod", 18),
            ("MambaStrikeEvasion", 18),
        ]);

        let (mods, uncertain) = classify_equipped_mods_with_catalog(
            "Head",
            true,
            Some(&powers),
            None,
            None,
            "Legendary",
            &data,
        );

        assert!(!uncertain);
        assert_eq!(mods.len(), 6);
        assert_eq!(mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(mods[4].is_augment);
        assert_eq!(mods[4].power_name, "PackAttackDmgMod");
        assert!(!mods[5].is_augment);
        assert_eq!(mods[5].power_name, "MambaStrikeEvasion");
    }

    #[test]
    fn multiple_balanced_augment_choices_are_flagged_ambiguous() {
        let data = game_data_with_powers(&[
            ("WolfA", Some("Werewolf")),
            ("WolfB", Some("Werewolf")),
            ("WolfC", Some("Werewolf")),
            ("WolfD", Some("Werewolf")),
            ("UnarmedA", Some("Unarmed")),
            ("UnarmedB", Some("Unarmed")),
        ]);
        let powers = powers_json(&[
            ("WolfA", 18),
            ("WolfB", 18),
            ("WolfC", 18),
            ("WolfD", 18),
            ("UnarmedA", 18),
            ("UnarmedB", 18),
        ]);

        let (mods, uncertain, ambiguous) =
            classify_mods_for_rarity("Head", "Legendary", true, Some(&powers), None, None, &data);

        assert!(!uncertain);
        assert!(ambiguous, "any werewolf mod can be the augment");
        assert_eq!(mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(mods[3].is_augment, "prefers latest balanced candidate");
    }

    /// Real row: "Tamiq's Automated Puncherfist of Blood Geysers" (report
    /// 2026-12-12). The in-game AUGMENT is GenericBoostTrauma (AnySkill,
    /// index 4); the last report power UnarmedMeleeEvasion is regular.
    #[test]
    fn augmented_mainhand_picks_generic_augment_not_trailing_regular() {
        let data = game_data_with_powers(&[
            ("SeeRedBleed", Some("Werewolf")),
            ("SanguineFangsBoost", Some("Werewolf")),
            ("SlashingStrikeBleed", Some("Unarmed")),
            ("WerewolfTraumaBoost", Some("Werewolf")),
            ("GenericBoostTrauma", Some("AnySkill")),
            ("UnarmedMeleeEvasion", Some("Unarmed")),
        ]);
        let powers = powers_json(&[
            ("SeeRedBleed", 18),
            ("SanguineFangsBoost", 18),
            ("SlashingStrikeBleed", 18),
            ("WerewolfTraumaBoost", 18),
            ("GenericBoostTrauma", 18),
            ("UnarmedMeleeEvasion", 18),
        ]);

        let (mods, uncertain) = classify_equipped_mods_with_catalog(
            "MainHand",
            true,
            Some(&powers),
            None,
            None,
            "Legendary",
            &data,
        );

        assert!(!uncertain);
        assert_eq!(mods.len(), 6);
        assert_eq!(mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(mods[4].is_augment);
        assert_eq!(mods[4].power_name, "GenericBoostTrauma");
        assert!(!mods[5].is_augment);
        assert_eq!(mods[5].power_name, "UnarmedMeleeEvasion");
    }

    /// Real row: "Incredible Werewolf Barding of Sanguine Fangs" (report
    /// 2026-12-12). AUGMENT AccuracyBoost (AnySkill) is also the last report
    /// power; the balanced 3/2 split keeps it as the augment.
    #[test]
    fn augmented_chest_keeps_trailing_generic_augment() {
        let data = game_data_with_powers(&[
            ("SanguineFangsDelayedBoost", Some("Werewolf")),
            ("PackAttackDebuffTrauma", Some("Werewolf")),
            ("SerpentStrikeBoostNiceAndDebuffDmg", Some("Unarmed")),
            ("InfuriatingFistEliteMitigation", Some("Unarmed")),
            ("BiteBoost", Some("Werewolf")),
            ("AccuracyBoost", Some("AnySkill")),
        ]);
        let powers = powers_json(&[
            ("SanguineFangsDelayedBoost", 18),
            ("PackAttackDebuffTrauma", 18),
            ("SerpentStrikeBoostNiceAndDebuffDmg", 18),
            ("InfuriatingFistEliteMitigation", 18),
            ("BiteBoost", 18),
            ("AccuracyBoost", 18),
        ]);

        let (mods, uncertain) = classify_equipped_mods_with_catalog(
            "Chest",
            true,
            Some(&powers),
            None,
            None,
            "Legendary",
            &data,
        );

        assert!(!uncertain);
        assert_eq!(mods.len(), 6);
        assert_eq!(mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(mods[5].is_augment);
        assert_eq!(mods[5].power_name, "AccuracyBoost");
    }
    /// Real row: "Cud-Toughened Fae Soldier Jumpsuit of Elite Fury" from the
    /// same report. Epic has 4 base slots; its 5th power is the augment.
    #[test]
    fn augmented_epic_marks_last_extra_power_as_augment() {
        let powers = powers_json(&[
            ("PunchReflectPhysical", 20),
            ("CowEliteResist", 10),
            ("ChewCudMitigationPhysicalB", 10),
            ("InfuriatingFistEliteMitigation", 14),
            ("ShamanicChestCrushingTraumaMitigation", 4),
        ]);

        let (mods, uncertain) =
            classify_equipped_mods("Head", true, Some(&powers), None, None, "Epic");

        assert!(!uncertain);
        assert_eq!(mods.len(), 5);
        assert_eq!(mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(mods[4].is_augment);
        assert_eq!(mods[4].power_name, "ShamanicChestCrushingTraumaMitigation");
    }

    #[test]
    fn unaugmented_items_keep_every_mod_regular() {
        let powers = powers_json(&[("A", 1), ("B", 2), ("C", 3), ("D", 4), ("E", 5)]);
        let (mods, uncertain) =
            classify_equipped_mods("Head", false, Some(&powers), None, None, "Legendary");
        assert!(!uncertain);
        assert!(mods.iter().all(|m| !m.is_augment));
    }

    #[test]
    fn augment_fallback_with_no_valid_removal_is_flagged_uncertain() {
        let data = game_data_with_powers(&[
            ("PowerA", Some("SkillA")),
            ("PowerB", Some("SkillB")),
            ("PowerC", Some("SkillC")),
            ("PowerD", Some("SkillD")),
            ("PowerE", Some("SkillE")),
        ]);
        let powers = powers_json(&[
            ("PowerA", 1),
            ("PowerB", 1),
            ("PowerC", 1),
            ("PowerD", 1),
            ("PowerE", 1),
        ]);

        let (mods, uncertain, ambiguous) =
            classify_mods_for_rarity("Head", "Epic", true, Some(&powers), None, None, &data);

        assert!(
            uncertain,
            "no valid augment removal must be flagged for manual review"
        );
        assert!(!ambiguous);
        assert_eq!(mods.len(), 5, "powers stay visible");
        assert_eq!(mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(mods[4].is_augment, "fallback candidate is the last power");
    }

    #[test]
    fn augmented_item_with_unexpected_mod_count_is_flagged() {
        let powers = powers_json(&[("A", 1), ("B", 2), ("C", 3), ("D", 4)]);
        let (mods, uncertain) =
            classify_equipped_mods("Head", true, Some(&powers), None, None, "Legendary");
        assert!(uncertain);
        assert!(mods.iter().all(|m| !m.is_augment));
    }

    #[test]
    fn imbue_power_is_the_augment_without_double_counting() {
        let powers = powers_json(&[("A", 1), ("B", 2), ("C", 3)]);
        let (mods, uncertain) = classify_equipped_mods(
            "Head",
            false,
            Some(&powers),
            Some("ShamanicChestCrushingTraumaMitigation"),
            Some(4),
            "Legendary",
        );
        assert!(!uncertain);
        assert_eq!(mods.len(), 4);
        assert_eq!(mods[3].power_name, "ShamanicChestCrushingTraumaMitigation");
        assert_eq!(mods.iter().filter(|m| m.is_augment).count(), 1);
        assert!(mods[..3].iter().all(|m| !m.is_augment));
    }

    #[test]
    fn imbue_plus_extra_power_is_flagged_as_ambiguous() {
        // Epic base = 4; five powers plus an explicit imbue means both signals
        // claim an augment. The imbue wins; the item must still be flagged.
        let powers = powers_json(&[("A", 1), ("B", 2), ("C", 3), ("D", 4), ("E", 5)]);
        let (mods, uncertain) = classify_equipped_mods(
            "Head",
            true,
            Some(&powers),
            Some("ShamanicChestCrushingTraumaMitigation"),
            Some(4),
            "Epic",
        );
        assert!(uncertain);
        assert_eq!(mods.len(), 6);
        assert_eq!(mods.iter().filter(|m| m.is_augment).count(), 1);
        assert_eq!(mods[5].power_name, "ShamanicChestCrushingTraumaMitigation");
        assert!(mods[5].is_augment);
    }

    #[test]
    fn missing_augment_flag_on_over_full_item_is_flagged() {
        let powers = powers_json(&[("A", 1), ("B", 2), ("C", 3), ("D", 4), ("E", 5), ("F", 6)]);
        let (mods, uncertain) =
            classify_equipped_mods("Head", false, Some(&powers), None, None, "Legendary");
        assert!(uncertain);
        assert_eq!(mods.len(), 6);
        assert!(mods.iter().all(|m| !m.is_augment));
    }

    #[test]
    fn imbue_with_over_full_powers_is_flagged_without_augment_flag() {
        // Legacy rows can lack IsAugmented. An explicit imbue plus extra
        // powers is still over-full and must not be imported unflagged.
        let powers = powers_json(&[("A", 1), ("B", 2), ("C", 3), ("D", 4), ("E", 5)]);
        let (mods, uncertain) =
            classify_equipped_mods("Head", false, Some(&powers), Some("Imbue"), Some(4), "Epic");
        assert!(uncertain);
        assert_eq!(mods.len(), 6);
        assert_eq!(mods.iter().filter(|m| m.is_augment).count(), 1);

        let more = powers_json(&[("A", 1), ("B", 2), ("C", 3), ("D", 4), ("E", 5), ("F", 6)]);
        let (_, uncertain) =
            classify_equipped_mods("Head", true, Some(&more), Some("Imbue"), Some(4), "Epic");
        assert!(uncertain);
    }

    #[test]
    fn hidden_slot_mods_are_stripped_and_flagged() {
        let belt = vec![
            EquippedGearMod {
                power_name: "Generic".into(),
                tier: Some(1),
                is_augment: false,
            },
            EquippedGearMod {
                power_name: "BeltAug".into(),
                tier: Some(2),
                is_augment: true,
            },
        ];
        let (mods, uncertain, _) = mods_for_planner_slot("Belt", "Uncommon", belt, false, false);
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].power_name, "Generic");
        assert!(uncertain);

        let plain_belt = vec![EquippedGearMod {
            power_name: "Generic".into(),
            tier: Some(1),
            is_augment: false,
        }];
        let (mods, uncertain, _) =
            mods_for_planner_slot("Belt", "Uncommon", plain_belt, false, false);
        assert_eq!(mods.len(), 1);
        assert!(!uncertain);

        let racial = vec![EquippedGearMod {
            power_name: "RacialPower".into(),
            tier: Some(3),
            is_augment: false,
        }];
        let (mods, uncertain, _) = mods_for_planner_slot("Racial", "Common", racial, false, false);
        assert!(mods.is_empty());
        assert!(uncertain);

        let head = vec![EquippedGearMod {
            power_name: "Kept".into(),
            tier: Some(4),
            is_augment: true,
        }];
        let (mods, uncertain, _) = mods_for_planner_slot("Head", "Epic", head, false, false);
        assert_eq!(mods.len(), 1);
        assert!(!uncertain);

        let common_head = vec![EquippedGearMod {
            power_name: "Unrepresentable".into(),
            tier: Some(1),
            is_augment: false,
        }];
        let (_, uncertain, _) = mods_for_planner_slot("Head", "Common", common_head, false, false);
        assert!(uncertain);
    }

    #[test]
    fn common_with_imbue_is_flagged_like_extra_power_shape() {
        let (mods, uncertain) =
            classify_equipped_mods("Head", false, None, Some("Imbue"), Some(1), "Common");
        assert!(uncertain);
        assert_eq!(mods.len(), 1);
        assert!(mods[0].is_augment);
    }

    #[test]
    fn belt_capacity_flags_over_capacity_equipped_powers() {
        let one = powers_json(&[("WaistA", 1)]);
        let (mods, uncertain) =
            classify_equipped_mods("Belt", false, Some(&one), None, None, "Uncommon");
        assert!(!uncertain);
        assert_eq!(mods.len(), 1);
        assert!(mods.iter().all(|m| !m.is_augment));

        let two = powers_json(&[("WaistA", 1), ("WaistB", 2)]);
        let (mods, uncertain) =
            classify_equipped_mods("Belt", false, Some(&two), None, None, "Uncommon");
        assert!(uncertain, "2 powers exceed a 1-slot Belt");
        assert_eq!(mods.len(), 2);
        assert!(mods.iter().all(|m| !m.is_augment));
        let (kept, flagged, _) = mods_for_planner_slot("Belt", "Uncommon", mods, uncertain, false);
        assert_eq!(kept.len(), 2);
        assert!(flagged);

        let three = powers_json(&[("WaistA", 1), ("WaistB", 2), ("WaistC", 3)]);
        let (mods, uncertain) =
            classify_equipped_mods("Belt", false, Some(&three), None, None, "Uncommon");
        assert!(uncertain, "3 powers exceed a 1-slot Belt");
        assert_eq!(mods.len(), 3);
        assert!(mods.iter().all(|m| !m.is_augment));

        // An augment-flagged Belt row cannot invent an augment: every power
        // stays a regular mod and the row is flagged for review.
        let (mods, uncertain) =
            classify_equipped_mods("Belt", true, Some(&two), None, None, "Uncommon");
        assert!(uncertain);
        assert_eq!(mods.len(), 2);
        assert!(mods.iter().all(|m| !m.is_augment));

        // Common Belt has zero capacity: even one power is over capacity.
        let (mods, uncertain) =
            classify_equipped_mods("Belt", false, Some(&one), None, None, "Common");
        assert!(uncertain);
        assert_eq!(mods.len(), 1);
    }

    #[test]
    fn generic_skill_names_match_frontend_trimmed_case_fold_rules() {
        for generic in [
            None,
            Some(""),
            Some("   "),
            Some("AnySkill"),
            Some(" any skill "),
            Some("ENDURANCE"),
            Some(" unknown "),
        ] {
            assert!(
                is_generic_skill_name(generic),
                "expected generic skill for {generic:?}"
            );
        }
        for concrete in [
            Some("Unarmed"),
            Some("AnySkillish"),
            Some("Endurance Boost"),
            Some("UnknownSkill"),
        ] {
            assert!(
                !is_generic_skill_name(concrete),
                "expected concrete skill for {concrete:?}"
            );
        }
    }

    /// The tsys_powers column is written by the inventory importer via
    /// serde_json::to_string(&Vec<TsysPower>). Guard that the equipped-gear
    /// reader parses that exact PascalCase shape back.
    #[test]
    fn parses_stored_tsys_powers_json() {
        let stored = serde_json::to_string(&vec![
            TsysPower {
                tier: 4,
                power: "AgonizeShortenReset".to_string(),
            },
            TsysPower {
                tier: 9,
                power: "GenericBoostAcid".to_string(),
            },
        ])
        .unwrap();
        assert!(stored.contains("\"Tier\":4"));
        assert!(stored.contains("\"Power\":\"AgonizeShortenReset\""));

        let parsed: Vec<TsysPower> = serde_json::from_str(&stored).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].power, "AgonizeShortenReset");
        assert_eq!(parsed[1].tier, 9);
    }
}

#[cfg(test)]
mod full_preset_tests {
    use super::*;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn
    }

    #[test]
    fn full_read_returns_preset_and_all_children() {
        let conn = setup();
        conn.execute(
            "INSERT INTO build_presets (id, character_id, name, target_level, target_rarity)
             VALUES (1, 'Alice@Dreva', 'Build', 90, 'Epic')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_mods
                (id, preset_id, equip_slot, power_name, tier, is_augment, sort_order)
             VALUES (1, 1, 'Head', 'FirePower', NULL, 0, 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (1, 'Head', 42, 'Hat', 90, 'Epic', 0, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_abilities
                (id, preset_id, bar, slot_position, ability_id, ability_name)
             VALUES (1, 1, 'primary', 0, 7, 'Fireball')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_preset_cp_recipes
                (id, preset_id, equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order)
             VALUES (1, 1, 'Head', 5, 'Recipe', 3, 'shamanic_infusion', 'key', 1)",
            [],
        )
        .unwrap();

        let full = full_from_conn(&conn, 1).unwrap().unwrap();
        assert_eq!(full.preset.name, "Build");
        assert_eq!(full.mods.len(), 1);
        assert_eq!(full.slot_items.len(), 1);
        assert_eq!(full.abilities.len(), 1);
        assert_eq!(full.cp_recipes.len(), 1);
        assert!(full_from_conn(&conn, 999).unwrap().is_none());
    }
}

// ── Specta schema export (TODO.md:113 shared schema contract) ───────────────
// `build_planner` IPC payload shapes derive `specta::Type` so
// `src/types/buildPlanner.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test build_planner_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<CreateBuildPresetInput>()
        .register::<BuildPresetModInput>()
        .register::<BuildPresetAbilityInput>()
        .register::<BuildPresetCpRecipeInput>()
        .register::<SaveSlotItemInput>()
        .register::<SavePresetFullInput>()
        .register::<BuildPresetAbility>()
        .register::<BuildPresetSlotItem>()
        .register::<BuildPreset>()
        .register::<BuildPresetMod>()
        .register::<BuildPresetCpRecipe>()
        .register::<BuildPresetFull>()
        .register::<EquippedGearMod>()
        .register::<EquippedCandidate>()
        .register::<EquippedSlotCandidates>()
        .register::<RememberedGearInput>()
        .register::<RememberedGearSlot>()
        .register::<RememberedGearSkip>()
        .register::<RememberedGearApplyResult>()
        .register::<super::character_identity::CanonicalCharacterIdentity>()
        .register::<super::character_identity::CharacterIdentitySource>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/buildPlanner.specta.ts` must equal
    /// what `export_bindings` derives from the `build_planner` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test build_planner_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_build_planner_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/buildPlanner.specta.ts",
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

#[cfg(test)]
mod read_wrapper_tests {
    use super::*;
    use rusqlite::functions::FunctionFlags;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::Duration;
    use tauri::Manager;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    /// Panic-safe temp-dir guard: `Drop` removes the directory (best-effort) even
    /// when an assertion unwinds. Bind it before the app/pool so it drops last,
    /// after SQLite has closed its file handles.
    struct TempDirGuard {
        path: std::path::PathBuf,
    }

    impl std::ops::Deref for TempDirGuard {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn temp_db_dir(prefix: &str) -> TempDirGuard {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}_{}_{nanos}_{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        TempDirGuard { path: dir }
    }

    /// File-backed WAL pool whose read connections shadow `build_presets` with a
    /// temp view that fires `snapshot_probe()`. The first call commits a newer
    /// revision through a separate writer connection, so a wrapper that reads
    /// the header and children outside one transaction returns mixed state.
    fn wrapper_pool(path: &Path, fired: Arc<AtomicBool>) -> DbPool {
        let writes = r2d2::Pool::builder()
            .max_size(1)
            .connection_timeout(Duration::from_secs(15))
            .build(
                r2d2_sqlite::SqliteConnectionManager::file(path).with_init(|conn| {
                    conn.execute_batch(
                        "PRAGMA journal_mode=WAL;
                         PRAGMA busy_timeout=5000;
                         PRAGMA synchronous=NORMAL;
                         PRAGMA foreign_keys=ON;",
                    )
                }),
            )
            .expect("writes pool");
        {
            let conn = writes.get().expect("write conn");
            crate::db::migrations::run_migrations(&conn, None).expect("migrations");
        }

        let read_path = path.to_path_buf();
        let reads = r2d2::Pool::builder()
            .max_size(2)
            .connection_timeout(Duration::from_secs(15))
            .build(
                r2d2_sqlite::SqliteConnectionManager::file(path).with_init(move |conn| {
                    conn.execute_batch(
                        "PRAGMA journal_mode=WAL;
                         PRAGMA busy_timeout=5000;
                         PRAGMA synchronous=NORMAL;
                         PRAGMA foreign_keys=ON;",
                    )?;
                    let write_path = read_path.clone();
                    let fired = fired.clone();
                    conn.create_scalar_function(
                        "snapshot_probe",
                        0,
                        FunctionFlags::SQLITE_UTF8,
                        move |_ctx| {
                            if !fired.swap(true, Ordering::SeqCst) {
                                let writer = Connection::open(&write_path)?;
                                writer.busy_timeout(Duration::from_secs(5))?;
                                writer.execute_batch(
                                    "BEGIN IMMEDIATE;
                                     UPDATE main.build_presets
                                        SET name = 'After', target_level = 95
                                      WHERE id = 1;
                                     UPDATE main.build_preset_mods
                                        SET power_name = 'AfterMod'
                                      WHERE preset_id = 1;
                                     UPDATE main.build_preset_slot_items
                                        SET item_id = 99, item_name = 'AfterItem'
                                      WHERE preset_id = 1;
                                     UPDATE main.build_preset_abilities
                                        SET ability_name = 'AfterAbility'
                                      WHERE preset_id = 1;
                                     UPDATE main.build_preset_cp_recipes
                                        SET recipe_name = 'AfterRecipe'
                                      WHERE preset_id = 1;
                                     COMMIT;",
                                )?;
                            }
                            Ok(1_i64)
                        },
                    )?;
                    conn.execute_batch(
                        "CREATE TEMP VIEW build_presets AS
                         SELECT id, character_id, name, skill_primary, skill_secondary,
                                target_level, target_rarity, notes, created_at, updated_at
                         FROM main.build_presets
                         WHERE snapshot_probe() = 1;
                         PRAGMA query_only=ON;",
                    )?;
                    Ok(())
                }),
            )
            .expect("reads pool");
        DbPool::from_pools(reads, writes)
    }

    fn seed_preset(pool: &DbPool) {
        let conn = pool.get_write().expect("write conn");
        conn.execute_batch(
            "INSERT INTO build_presets
                (id, character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
             VALUES (1, 'Alice@Dreva', 'Before', 'Fire', NULL, 90, 'Epic', 'before');
             INSERT INTO build_preset_mods
                (preset_id, equip_slot, power_name, tier, is_augment, sort_order)
             VALUES (1, 'Head', 'BeforeMod', 3, 0, 0);
             INSERT INTO build_preset_slot_items
                (preset_id, equip_slot, item_id, item_name, slot_level, slot_rarity, is_crafted, is_masterwork)
             VALUES (1, 'Head', 42, 'BeforeItem', 90, 'Epic', 0, 0);
             INSERT INTO build_preset_abilities
                (preset_id, bar, slot_position, ability_id, ability_name)
             VALUES (1, 'primary', 0, 7, 'BeforeAbility');
             INSERT INTO build_preset_cp_recipes
                (preset_id, equip_slot, recipe_id, recipe_name, cp_cost, effect_type, effect_key, sort_order)
             VALUES (1, 'Head', 5, 'BeforeRecipe', 3, 'shamanic_infusion', 'key', 0);",
        )
        .expect("seed preset");
    }

    fn assert_probe_committed(pool: &DbPool) {
        let conn = pool.get().expect("read conn");
        let (name, power, item_id, ability, recipe): (String, String, i64, String, String) = conn
            .query_row(
                "SELECT (SELECT name FROM main.build_presets WHERE id = 1),
                        (SELECT power_name FROM main.build_preset_mods WHERE preset_id = 1),
                        (SELECT item_id FROM main.build_preset_slot_items
                          WHERE preset_id = 1 AND equip_slot = 'Head'),
                        (SELECT ability_name FROM main.build_preset_abilities WHERE preset_id = 1),
                        (SELECT recipe_name FROM main.build_preset_cp_recipes WHERE preset_id = 1)",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .expect("post-write state");
        assert_eq!(name, "After");
        assert_eq!(power, "AfterMod");
        assert_eq!(item_id, 99);
        assert_eq!(ability, "AfterAbility");
        assert_eq!(recipe, "AfterRecipe");
    }

    #[test]
    fn get_build_preset_full_wrapper_canonicalizes_stored_legacy_owner() {
        let dir = temp_db_dir("glogger-build-planner-full-canonical");
        let path = dir.join("glogger.db");
        let pool = crate::db::init_pool(path, None).expect("pool");
        {
            let conn = pool.get_write().expect("write conn");
            conn.execute_batch(
                "INSERT INTO user_characters (character_name, server_name, source)
                 VALUES ('Alice', 'Dreva', 'manual');
                 INSERT INTO build_presets
                    (id, character_id, name, skill_primary, skill_secondary, target_level, target_rarity, notes)
                 VALUES (1, 'Alice@Unknown', 'Legacy', NULL, NULL, 90, 'Epic', NULL);",
            )
            .expect("seed legacy preset");
        }
        let app = tauri::test::mock_app();
        app.manage(pool);
        let full = get_build_preset_full(app.state::<DbPool>(), 1)
            .expect("full wrapper")
            .expect("preset exists");
        assert_eq!(full.preset.character_id, "Alice@Dreva");
    }

    #[test]
    fn get_build_preset_full_wrapper_reads_from_one_snapshot() {
        let dir = temp_db_dir("glogger-build-planner-full-snapshot");
        let path = dir.join("glogger.db");
        let fired = Arc::new(AtomicBool::new(false));
        let pool = wrapper_pool(&path, fired.clone());
        seed_preset(&pool);

        let app = tauri::test::mock_app();
        app.manage(pool);
        let full = get_build_preset_full(app.state::<DbPool>(), 1)
            .expect("full wrapper")
            .expect("preset exists");

        assert!(
            fired.load(Ordering::SeqCst),
            "probe writer must commit during the header read"
        );
        assert_eq!(full.preset.name, "Before");
        assert_eq!(full.preset.target_level, 90);
        assert_eq!(full.mods.len(), 1);
        assert_eq!(full.mods[0].power_name, "BeforeMod");
        assert_eq!(full.slot_items.len(), 1);
        assert_eq!(full.slot_items[0].item_id, 42);
        assert_eq!(full.abilities.len(), 1);
        assert_eq!(
            full.abilities[0].ability_name.as_deref(),
            Some("BeforeAbility")
        );
        assert_eq!(full.cp_recipes.len(), 1);
        assert_eq!(
            full.cp_recipes[0].recipe_name.as_deref(),
            Some("BeforeRecipe")
        );
        assert_probe_committed(&app.state::<DbPool>());
    }

    #[test]
    fn export_build_preset_wrapper_reads_from_one_snapshot() {
        let dir = temp_db_dir("glogger-build-planner-export-snapshot");
        let path = dir.join("glogger.db");
        let fired = Arc::new(AtomicBool::new(false));
        let pool = wrapper_pool(&path, fired.clone());
        seed_preset(&pool);

        let app = tauri::test::mock_app();
        app.manage(pool);
        let code = export_build_preset(app.state::<DbPool>(), 1).expect("export wrapper");

        assert!(
            fired.load(Ordering::SeqCst),
            "probe writer must commit during the header read"
        );
        let json = BASE64.decode(code.as_bytes()).expect("base64 export");
        let exported: serde_json::Value = serde_json::from_slice(&json).expect("export json");
        assert_eq!(exported["name"], "Before");
        assert_eq!(exported["target_level"], 90);
        assert_eq!(exported["mods"][0]["power_name"], "BeforeMod");
        assert_eq!(exported["slot_items"][0]["item_id"], 42);
        assert_eq!(exported["abilities"][0]["ability_name"], "BeforeAbility");
        assert_eq!(exported["cp_recipes"][0]["recipe_name"], "BeforeRecipe");
        assert_probe_committed(&app.state::<DbPool>());
    }
}
