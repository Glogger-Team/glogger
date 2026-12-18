/// Ephemeral auto-watch set for skillbooks.
///
/// Composes the landed pieces for TODO #17:
/// - [`crate::game_data::GameData::skillbooks_by_skill`] CDN index (read via
///   [`crate::cdn_commands::get_skillbooks_for_skill`]),
/// - [`crate::db::character_commands::get_snapshot_skill_abilities`] for the
///   player's known abilities (migration v74 `snapshot_skill_abilities`),
/// - [`crate::watch_rules::evaluate_rules`] as the single matcher.
///
/// Generated rules live ONLY in [`AutoWatchState`] (in-memory, rebuilt at
/// session load and on character switch, never persisted — manual
/// `watch_rules` in settings are the only persisted rules). The matcher
/// evaluates both slices per message (see `DispatchCtx::auto_watch_rules`).
/// The `source: Some("auto_skillbook")` marker (PR #152) is kept so session
/// rows stay distinguishable from manual rules in transit and in the UI.
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use tauri::State;

use crate::cdn_commands::GameDataState;
use crate::game_data::{GameData, SkillbookInfo, SkillbookRequirement};
use crate::settings::{ConditionMatch, WatchCondition, WatchNotifyConfig, WatchRule};

/// In-memory session set of auto-generated skillbook rules. Managed Tauri
/// state (`Arc` snapshot per read so the per-message matcher never blocks
/// writers). Starts empty; rebuilt by the frontend-driven generation flow.
#[derive(Debug, Default)]
pub struct AutoWatchState(pub RwLock<Arc<Vec<WatchRule>>>);

impl AutoWatchState {
    /// Cheap snapshot for the matcher: clones the `Arc`, not the rules.
    pub fn snapshot(&self) -> Arc<Vec<WatchRule>> {
        self.0.read().map(|g| Arc::clone(&g)).unwrap_or_default()
    }
}

/// Replace the session set (frontend-driven generation; never persisted).
#[tauri::command]
pub fn set_ephemeral_auto_rules(rules: Vec<WatchRule>, state: State<'_, AutoWatchState>) {
    *state.0.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(rules);
}

/// Read the session set (UI mirror; the matcher reads the same state).
#[tauri::command]
pub fn get_ephemeral_auto_rules(state: State<'_, AutoWatchState>) -> Vec<WatchRule> {
    state.snapshot().as_ref().clone()
}

/// `WatchRule.source` marker for auto-generated skillbook rules.
pub const AUTO_SKILLBOOK_SOURCE: &str = "auto_skillbook";

/// One skill feeding generation, with the level needed to gate its books.
///
/// Mode (1) inputs are the player's live trained skills (`level` set,
/// `explicit_future: false`) — a book whose `Level(n)` requirement exceeds that
/// level is skipped. Mode (2) inputs are the user's explicit future-skill
/// picks (`explicit_future: true`); their books bypass the level gate by
/// design ("watch this even though I can't use it yet").
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct SkillWatchInput {
    /// Display name, internal name, or numeric id (resolved by `books_for_skill`).
    pub skill: String,
    /// Current effective level. Only used for non-future inputs.
    pub level: i32,
    /// True for an explicit future-skill pick (bypasses the level gate).
    pub explicit_future: bool,
}

/// Look up all skillbook items for one skill, resolving display names,
/// internal names, and numeric IDs exactly like `get_skillbooks_for_skill`.
pub fn books_for_skill(data: &GameData, skill_name: &str) -> Vec<SkillbookInfo> {
    let key = data
        .resolve_skill(skill_name)
        .map(|s| s.internal_name.clone())
        .unwrap_or_else(|| skill_name.to_string());
    data.skillbooks_by_skill
        .get(&key)
        .cloned()
        .unwrap_or_default()
}

/// Merge per-skill book lists, deduping by `item_id` (one book teaches one
/// ability but may be reachable under two skill keys, e.g. the "Unknown"
/// fallback). Sorted by `item_id` for deterministic rule output.
///
/// Index construction places each item in exactly one skill bucket, so
/// duplicates across lists are identical records. Callers still gate each
/// list before merging (see [`suggest_inner`]) so a hypothetical split-key
/// duplicate is judged by its own skill key, not list order.
pub fn merge_books(lists: Vec<Vec<SkillbookInfo>>) -> Vec<SkillbookInfo> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for list in lists {
        for book in list {
            if seen.insert(book.item_id) {
                out.push(book);
            }
        }
    }
    out.sort_by_key(|b| b.item_id);
    out
}

/// Keep only books the player could still learn: drop books whose bestowed
/// ability is already known and books the player already owns.
///
/// `known_abilities` holds ability keys (`BestowAbility` space, same as
/// `snapshot_skill_abilities.ability_key`); matched exactly plus a lowercase
/// fallback so a case drift between CDN and report import can't re-add a
/// known book. `owned_names` holds item display names in any case.
pub fn filter_learnable_books(
    books: Vec<SkillbookInfo>,
    known_abilities: &[String],
    owned_names: &[String],
) -> Vec<SkillbookInfo> {
    let mut known = HashSet::with_capacity(known_abilities.len() * 2);
    for ability in known_abilities {
        known.insert(ability.clone());
        known.insert(ability.to_lowercase());
    }
    let owned: HashSet<String> = owned_names.iter().map(|n| n.to_lowercase()).collect();
    books
        .into_iter()
        .filter(|book| {
            !known.contains(&book.ability)
                && !known.contains(&book.ability.to_lowercase())
                && !owned.contains(&book.name.to_lowercase())
        })
        .collect()
}

/// All case-insensitive matches for a reference (exact resolve first, as
/// the sole result). Block-list expansion intentionally unions every
/// case-insensitive display-name/internal-name match: skills sharing a
/// display name and fold collisions (one skill's internal name folding to
/// another's display name) block together, deterministically rather than
/// depending on HashMap order.
fn resolve_skills_case_insensitive<'a>(
    data: &'a GameData,
    reference: &str,
) -> Vec<&'a crate::game_data::SkillInfo> {
    if let Some(skill) = data.resolve_skill(reference) {
        return vec![skill];
    }
    data.skills
        .values()
        .filter(|skill| {
            skill.name.eq_ignore_ascii_case(reference)
                || skill.internal_name.eq_ignore_ascii_case(reference)
        })
        .collect()
}

/// Drop whole skills before lookup (mode-1 per-skill block-list). Block
/// entries expand (case-insensitively) by display name, internal name, and
/// numeric id. The broad contract is intentional: case-insensitive fallback
/// expansion unions every matching skill, so two skills sharing a display
/// name (or a fold collision between one skill's internal name and another's
/// display name) are blocked together. No production CDN collision is known;
/// revisit if one appears. An exact entry resolves first and matches by skill
/// id, so it blocks only the skill that index resolves to — never a
/// fold-colliding sibling that shares a string form. Inputs that resolve
/// match by skill id; unresolvable inputs fall back to lowercased string-form
/// matching.
pub fn apply_skill_block_list(
    skills: &[String],
    blocked_skills: &[String],
    data: &GameData,
) -> Vec<String> {
    if blocked_skills.is_empty() {
        return skills.to_vec();
    }
    // Resolved block targets by skill id (fold-union expansion), plus the
    // lowercased string forms as a fallback for inputs that do not resolve.
    // Matching is by id whenever both sides resolve: string-form matching
    // alone would drop a fold-colliding sibling (one skill's internal name
    // folding to another's display name) that an exact block never meant.
    let mut blocked_ids: HashSet<u32> = HashSet::new();
    let mut blocked_forms: HashSet<String> = HashSet::new();
    for entry in blocked_skills {
        blocked_forms.insert(entry.to_lowercase());
        for skill in resolve_skills_case_insensitive(data, entry) {
            blocked_ids.insert(skill.id);
            blocked_forms.insert(skill.name.to_lowercase());
            blocked_forms.insert(skill.internal_name.to_lowercase());
            blocked_forms.insert(skill.id.to_string());
        }
    }
    skills
        .iter()
        .filter(|skill| {
            let resolved = resolve_skills_case_insensitive(data, skill);
            if !resolved.is_empty() {
                !resolved.iter().any(|s| blocked_ids.contains(&s.id))
            } else {
                !blocked_forms.contains(&skill.to_lowercase())
            }
        })
        .cloned()
        .collect()
}

/// Drop books the player dismissed (persisted dismissal list, display names,
/// case-insensitive — same keying as `owned_names`).
pub fn apply_dismissals(
    books: Vec<SkillbookInfo>,
    dismissed_names: &[String],
) -> Vec<SkillbookInfo> {
    if dismissed_names.is_empty() {
        return books;
    }
    let dismissed: HashSet<String> = dismissed_names.iter().map(|n| n.to_lowercase()).collect();
    books
        .into_iter()
        .filter(|book| !dismissed.contains(&book.name.to_lowercase()))
        .collect()
}

/// Drop books the character cannot use yet from their typed
/// [`SkillbookRequirement`]. `None` is always kept, `Unsatisfiable` is dropped
/// in every mode (including future picks), and `Level(n)` is compared with
/// the current level for the book's skill key. An explicit future pick
/// bypasses only that level comparison.
///
/// A `Level(n)` book with no matching level entry is also dropped and logged
/// defensively; through `suggest_inner` that is unreachable by construction
/// (books come from an index bucket keyed by their canonical `skill`, and
/// levels are keyed by the same resolve-or-raw fallback).
pub fn apply_level_gate(
    books: Vec<SkillbookInfo>,
    levels: &HashMap<String, i32>,
    future_keys: &HashSet<String>,
) -> Vec<SkillbookInfo> {
    books
        .into_iter()
        .filter(|book| match &book.requirement {
            SkillbookRequirement::Unsatisfiable => {
                eprintln!(
                    "[auto-skillbook] book '{}' has an unusable SkillReqs requirement; skipping",
                    book.name
                );
                false
            }
            SkillbookRequirement::None => true,
            SkillbookRequirement::Level(required) => {
                if future_keys.contains(&book.skill) {
                    return true;
                }
                match levels.get(&book.skill) {
                    Some(&level) => *required <= level,
                    None => {
                        eprintln!(
                            "[auto-skillbook] no current level for skill key '{}' (book '{}' requires {}); skipping",
                            book.skill, book.name, required
                        );
                        false
                    }
                }
            }
        })
        .collect()
}

/// Build one auto watch rule per book: `ContainsItemLink` on the exact book
/// name (chat item links render as `[Item: <name>]`), toast + highlight, and
/// sound per `sound_enabled`. Books already covered by the lowercased
/// condition values of current manual rules are skipped, so regeneration
/// never duplicates.
pub fn build_auto_skillbook_rules(
    books: &[SkillbookInfo],
    existing_names: &[String],
    sound_enabled: bool,
    next_id: u64,
) -> Vec<WatchRule> {
    let existing: HashSet<String> = existing_names.iter().map(|n| n.to_lowercase()).collect();
    books
        .iter()
        .filter(|book| !existing.contains(&book.name.to_lowercase()))
        .enumerate()
        .map(|(i, book)| WatchRule {
            id: next_id + i as u64,
            name: format!("Skillbook: {}", book.name),
            enabled: true,
            channels: None,
            match_mode: ConditionMatch::Any,
            conditions: vec![WatchCondition::ContainsItemLink(book.name.clone())],
            notify: WatchNotifyConfig {
                sound: sound_enabled,
                toast: true,
                highlight: true,
            },
            source: Some(AUTO_SKILLBOOK_SOURCE.to_string()),
        })
        .collect()
}

/// Suggest auto-watch rules for `skills`: block-list, CDN lookup per skill,
/// level gate (each skill's bucket before merge so list order cannot drop a
/// shared book), cross-skill dedupe, known/owned/dismissed filtering, then one
/// rule per remaining book.
///
/// Each mode-(1) input carries its current level; books whose `Level(n)` requirement
/// is higher are dropped. Mode-(2) explicit future picks bypass that gate.
///
/// `existing_names` should be the condition values of the caller's persisted
/// (manual) rules so the same book never double-fires; `sound_enabled` sets
/// `notify.sound` on generated rules; `next_id` seeds rule ids (`Date.now()`
/// from the caller, matching the manual editor). Pure over `&GameData` so
/// generation determinism is pinnable without IPC or a DB.
#[allow(clippy::too_many_arguments)]
pub fn suggest_inner(
    skills: &[SkillWatchInput],
    blocked_skills: &[String],
    known_abilities: &[String],
    owned_names: &[String],
    dismissed_names: &[String],
    existing_names: &[String],
    sound_enabled: bool,
    enabled: bool,
    next_id: u64,
    data: &GameData,
) -> Vec<WatchRule> {
    // Master toggle OFF means zero generation; manual rules are unaffected
    // (they never flow through here).
    if !enabled {
        return Vec::new();
    }
    let skill_names: Vec<String> = skills.iter().map(|s| s.skill.clone()).collect();
    let allowed = apply_skill_block_list(&skill_names, blocked_skills, data);
    let allowed: HashSet<&str> = allowed.iter().map(String::as_str).collect();
    let mut allowed = allowed;
    // The control is labelled "Block trained skills": an explicit future pick
    // is a deliberate user choice and must survive the block list.
    for input in skills.iter().filter(|s| s.explicit_future) {
        allowed.insert(input.skill.as_str());
    }

    // Current levels keyed by resolved internal skill name (the same key the
    // skillbook index uses for `SkillbookInfo.skill`). Future picks are kept
    // separately so their books skip the gate below.
    let mut levels: HashMap<String, i32> = HashMap::new();
    let mut future_keys: HashSet<String> = HashSet::new();
    for input in skills.iter().filter(|s| allowed.contains(s.skill.as_str())) {
        let key = data
            .resolve_skill(&input.skill)
            .map(|s| s.internal_name.clone())
            .unwrap_or_else(|| input.skill.clone());
        if input.explicit_future {
            future_keys.insert(key);
        } else {
            // Duplicate inputs for one skill (display + internal + id forms)
            // must not make the result depend on arrival order: the highest
            // current level is the one that decides learnability.
            // Clamp negative/corrupt levels to zero so a bad value cannot
            // suppress a `Level(0)` book; `None` books are kept regardless.
            let level = input.level.max(0);
            levels
                .entry(key)
                .and_modify(|current| *current = (*current).max(level))
                .or_insert(level);
        }
    }

    let lists: Vec<Vec<SkillbookInfo>> = skill_names
        .iter()
        .filter(|s| allowed.contains(s.as_str()))
        .map(|s| books_for_skill(data, s))
        .collect();
    // Gate each bucket before cross-list dedupe so a book judged by two skill
    // keys can never be dropped based on list order.
    let gated_lists: Vec<Vec<SkillbookInfo>> = lists
        .into_iter()
        .map(|list| apply_level_gate(list, &levels, &future_keys))
        .collect();
    let books = merge_books(gated_lists);
    let learnable = filter_learnable_books(books, known_abilities, owned_names);
    let learnable = apply_dismissals(learnable, dismissed_names);
    build_auto_skillbook_rules(&learnable, existing_names, sound_enabled, next_id)
}

/// Book name carried by an auto rule name (`"Skillbook: <book>"` — the
/// invariant `build_auto_skillbook_rules` establishes). `None` for manual
/// (or renamed) rules, which the backstop then keeps unconditionally.
pub fn auto_hit_book_name(rule_name: &str) -> Option<&str> {
    rule_name.strip_prefix("Skillbook: ")
}

/// True when any persisted (manual) rule already watches `book`: a
/// `ContainsItemLink`/`ContainsText` condition value containing the book name
/// — or contained in it, so a broader manual watch (e.g. `SWORD`) also counts
/// as covering (case-insensitive). Sender-scoped conditions never cover a book.
/// (A one-letter manual rule covers everything; correctly so — it fires on
/// every message and would double-fire with any session twin.)
pub fn manual_covers_book(manual_rules: &[WatchRule], book: &str) -> bool {
    let needle = book.to_lowercase();
    manual_rules
        .iter()
        .filter(|r| r.enabled)
        .flat_map(|r| &r.conditions)
        .any(|c| match c {
            WatchCondition::ContainsItemLink(value) | WatchCondition::ContainsText(value) => {
                let v = value.to_lowercase();
                v.contains(&needle) || needle.contains(&v)
            }
            WatchCondition::FromSender(_) => false,
        })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn suggest_auto_skillbook_rules(
    skills: Vec<SkillWatchInput>,
    blocked_skills: Vec<String>,
    known_abilities: Vec<String>,
    owned_names: Vec<String>,
    dismissed_names: Vec<String>,
    existing_names: Vec<String>,
    sound_enabled: bool,
    enabled: bool,
    next_id: u64,
    state: State<'_, GameDataState>,
) -> Result<Vec<WatchRule>, String> {
    let data = state.read().await;
    Ok(suggest_inner(
        &skills,
        &blocked_skills,
        &known_abilities,
        &owned_names,
        &dismissed_names,
        &existing_names,
        sound_enabled,
        enabled,
        next_id,
        &data,
    ))
}

// Specta pin for the command's argument shape. Regenerate with
// `OVERWRITE_BINDINGS=1 cargo test skillbook_watch_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default().register::<SkillWatchInput>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/skillbookWatch.specta.ts`
    /// must equal what `export_bindings` derives from `SkillWatchInput`.
    /// Specta pins the element shape, not command argument names. This source
    /// pin closes that gap for every argument: a Rust rename or a TS payload
    /// key rename would otherwise pass specta freshness and vue-tsc but break
    /// at runtime.
    #[test]
    fn suggest_command_argument_names_are_pinned() {
        const CFG_TEST: &str = concat!("#[cfg(", "test)]");
        let src = include_str!("skillbook_watch.rs");
        let parts: Vec<&str> = src.split(CFG_TEST).collect();
        assert_eq!(
            parts.len(),
            4,
            "cfg(test) markers must exist exactly thrice"
        );
        let production = parts[0];
        let signature = production
            .split("pub async fn suggest_auto_skillbook_rules(")
            .nth(1)
            .expect("suggest command signature")
            .split('{')
            .next()
            .expect("signature end");
        let rust_params = [
            ("skills", "Vec<SkillWatchInput>"),
            ("blocked_skills", "Vec<String>"),
            ("known_abilities", "Vec<String>"),
            ("owned_names", "Vec<String>"),
            ("dismissed_names", "Vec<String>"),
            ("existing_names", "Vec<String>"),
            ("sound_enabled", "bool"),
            ("enabled", "bool"),
            ("next_id", "u64"),
            ("state", "State<'_, GameDataState>"),
        ];
        let expected: Vec<String> = rust_params
            .iter()
            .map(|(name, ty)| format!("{name}: {ty},"))
            .collect();
        let actual: Vec<String> = signature
            .lines()
            .map(str::trim)
            .filter(|line| line.contains(':') && line.ends_with(','))
            .map(str::to_string)
            .collect();
        assert_eq!(actual, expected, "command parameter set/arity changed");
        let ts = include_str!("../../src/composables/useAutoSkillbookWatch.ts");
        let payload = ts
            .split("\"suggest_auto_skillbook_rules\", {")
            .nth(1)
            .expect("suggest invoke payload")
            .split("});")
            .next()
            .expect("payload end");
        let expected_payload = [
            "skills,",
            "blockedSkills: s.autoSkillbookBlockedSkills,",
            "knownAbilities,",
            "ownedNames,",
            "dismissedNames: s.autoSkillbookDismissals,",
            "existingNames,",
            "soundEnabled: s.autoSkillbookSoundEnabled ?? false,",
            "enabled: s.autoSkillbookWatchEnabled,",
            "nextId: Date.now(),",
        ];
        let actual_payload: Vec<&str> = payload
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        assert_eq!(
            actual_payload, expected_payload,
            "invoke payload keys or values changed"
        );
    }

    #[test]
    fn test_skillbook_watch_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/skillbookWatch.specta.ts"
        );
        if std::env::var("OVERWRITE_BINDINGS").is_ok() {
            std::fs::write(path, &fresh).expect("bindings write failed");
            return;
        }
        let checked_in = std::fs::read_to_string(path).expect("checked-in specta bindings missing");
        assert_eq!(
            checked_in, fresh,
            "specta bindings drift: regenerate with OVERWRITE_BINDINGS=1"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_books() -> Vec<SkillbookInfo> {
        vec![
            SkillbookInfo {
                item_id: 3,
                name: "Unarmed Basics".to_string(),
                skill: "Unarmed".to_string(),
                ability: "ability_300".to_string(),
                requirement: SkillbookRequirement::None,
            },
            SkillbookInfo {
                item_id: 1,
                name: "Sword Basics".to_string(),
                skill: "Sword".to_string(),
                ability: "ability_100".to_string(),
                requirement: SkillbookRequirement::None,
            },
            SkillbookInfo {
                item_id: 2,
                name: "Sword Advanced".to_string(),
                skill: "Sword".to_string(),
                ability: "ability_200".to_string(),
                requirement: SkillbookRequirement::None,
            },
        ]
    }

    fn stub_data() -> GameData {
        use crate::game_data::SkillInfo;
        let mut data = GameData::empty();
        data.skills.insert(
            11,
            SkillInfo {
                id: 11,
                name: "Sword".to_string(),
                internal_name: "SwordInternal".to_string(),
                description: None,
                icon_id: None,
                xp_table: None,
                keywords: Vec::new(),
                combat: None,
                max_bonus_levels: None,
                parents: Vec::new(),
                advancement_table: None,
                guest_level_cap: None,
                hide_when_zero: None,
                advancement_hints: None,
                rewards: None,
                reports: None,
                raw_json: serde_json::Value::Null,
            },
        );
        data.skill_name_index.insert("Sword".to_string(), 11);
        data.skill_internal_name_index
            .insert("SwordInternal".to_string(), 11);
        data.skillbooks_by_skill.insert(
            "SwordInternal".to_string(),
            vec![SkillbookInfo {
                item_id: 1,
                name: "Sword Basics".to_string(),
                skill: "SwordInternal".to_string(),
                ability: "ability_100".to_string(),
                requirement: SkillbookRequirement::None,
            }],
        );
        data
    }

    #[test]
    fn books_for_skill_resolves_display_internal_numeric_and_unknown() {
        let data = stub_data();
        // Display name, internal name, and numeric ID all reach the same index entry.
        for reference in ["Sword", "SwordInternal", "11"] {
            let books = books_for_skill(&data, reference);
            assert_eq!(books.len(), 1, "reference {reference} should resolve");
            assert_eq!(books[0].name, "Sword Basics");
        }
        // Unresolvable input falls back to the raw string, which has no entry.
        assert!(books_for_skill(&data, "NoSuchSkill").is_empty());
    }

    #[test]
    fn merge_dedupes_shared_book_and_sorts_by_item_id() {
        // Same item reachable under two skill keys yields one entry.
        let shared = SkillbookInfo {
            item_id: 7,
            name: "Shared Primer".to_string(),
            skill: "Unknown".to_string(),
            ability: "ability_700".to_string(),
            requirement: SkillbookRequirement::None,
        };
        let merged = merge_books(vec![fixture_books(), vec![shared.clone(), shared]]);
        let ids: Vec<u32> = merged.iter().map(|b| b.item_id).collect();
        assert_eq!(ids, vec![1, 2, 3, 7]);
    }

    #[test]
    fn filter_excludes_known_ability_and_owned_book() {
        // Known skill (Sword Basics' ability learned) + owned book
        // (Unarmed Basics in inventory) excluded; Sword Advanced included.
        let learnable = filter_learnable_books(
            fixture_books(),
            &["ability_100".to_string()],
            &["UNARMED BASICS".to_string()],
        );
        let names: Vec<&str> = learnable.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, vec!["Sword Advanced"]);
    }

    #[test]
    fn filter_known_match_is_case_insensitive() {
        let learnable = filter_learnable_books(fixture_books(), &["ABILITY_200".to_string()], &[]);
        let names: Vec<&str> = learnable.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, vec!["Unarmed Basics", "Sword Basics"]);
    }

    #[test]
    fn build_rules_mark_source_and_skip_existing() {
        let books = filter_learnable_books(fixture_books(), &[], &[]);
        // Pretend "Sword Basics" is already covered by a current auto rule.
        let rules = build_auto_skillbook_rules(&books, &["sword basics".to_string()], false, 9000);
        assert_eq!(rules.len(), 2);
        for (i, rule) in rules.iter().enumerate() {
            assert_eq!(rule.id, 9000 + i as u64);
            assert_eq!(rule.source.as_deref(), Some(AUTO_SKILLBOOK_SOURCE));
            assert!(rule.enabled);
            assert!(rule.channels.is_none());
            assert!(matches!(rule.match_mode, ConditionMatch::Any));
            assert!(!rule.notify.sound && rule.notify.toast && rule.notify.highlight);
            assert_eq!(rule.conditions.len(), 1);
            assert!(matches!(
                &rule.conditions[0],
                WatchCondition::ContainsItemLink(_)
            ));
        }
        let names: Vec<&str> = rules.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["Skillbook: Unarmed Basics", "Skillbook: Sword Advanced"]
        );
    }

    #[test]
    fn sound_flag_controls_auto_rule_notify() {
        let books = filter_learnable_books(fixture_books(), &[], &[]);
        let silent = build_auto_skillbook_rules(&books, &[], false, 9000);
        assert!(silent.iter().all(|r| !r.notify.sound));
        let audible = build_auto_skillbook_rules(&books, &[], true, 9000);
        assert!(
            audible
                .iter()
                .all(|r| r.notify.sound && r.notify.toast && r.notify.highlight)
        );
    }

    #[test]
    fn build_rules_empty_when_everything_filtered() {
        let books = filter_learnable_books(
            fixture_books(),
            &[
                "ability_100".to_string(),
                "ability_200".to_string(),
                "ability_300".to_string(),
            ],
            &[],
        );
        assert!(books.is_empty());
        assert!(build_auto_skillbook_rules(&books, &[], false, 1).is_empty());
    }

    #[test]
    fn suggestion_pipeline_end_to_end_shape() {
        // Maps the brief's fixture proof: known skill book excluded (ability
        // known), owned book excluded (in inventory), unowned unknown book
        // included as exactly one auto rule.
        let books = fixture_books();
        let learnable = filter_learnable_books(
            books,
            &["ability_100".to_string()],
            &["Unarmed Basics".to_string()],
        );
        let rules = build_auto_skillbook_rules(&learnable, &[], false, 42);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].id, 42);
        assert_eq!(rules[0].name, "Skillbook: Sword Advanced");
        assert_eq!(rules[0].source.as_deref(), Some(AUTO_SKILLBOOK_SOURCE));
    }

    #[derive(Default)]
    struct SuggestArgs {
        skills: Vec<SkillWatchInput>,
        blocked: Vec<String>,
        known: Vec<String>,
        owned: Vec<String>,
        dismissed: Vec<String>,
        existing: Vec<String>,
        sound_enabled: bool,
        enabled: bool,
        next_id: u64,
    }

    fn trained(skill: &str, level: i32) -> SkillWatchInput {
        SkillWatchInput {
            skill: skill.to_string(),
            level,
            explicit_future: false,
        }
    }

    fn future(skill: &str) -> SkillWatchInput {
        SkillWatchInput {
            skill: skill.to_string(),
            level: 0,
            explicit_future: true,
        }
    }

    fn suggest_args() -> SuggestArgs {
        SuggestArgs {
            skills: vec![trained("Sword", 0)],
            enabled: true,
            next_id: 7,
            ..Default::default()
        }
    }

    /// Same CDN-shaped stub as `stub_data`, with an explicit typed requirement.
    fn stub_data_with_requirement(requirement: SkillbookRequirement) -> GameData {
        let mut data = stub_data();
        data.skillbooks_by_skill.insert(
            "SwordInternal".to_string(),
            vec![SkillbookInfo {
                item_id: 1,
                name: "Sword Basics".to_string(),
                skill: "SwordInternal".to_string(),
                ability: "ability_100".to_string(),
                requirement,
            }],
        );
        data
    }

    fn suggest_with(data: &GameData, args: &SuggestArgs) -> Vec<WatchRule> {
        suggest_inner(
            &args.skills,
            &args.blocked,
            &args.known,
            &args.owned,
            &args.dismissed,
            &args.existing,
            args.sound_enabled,
            args.enabled,
            args.next_id,
            data,
        )
    }

    #[test]
    fn toggle_off_means_empty() {
        let data = stub_data();
        let mut args = suggest_args();
        assert_eq!(suggest_with(&data, &args).len(), 1);
        args.enabled = false;
        assert!(suggest_with(&data, &args).is_empty());
    }

    #[test]
    fn suggest_preserves_sound_setting() {
        let data = stub_data();
        let mut args = suggest_args();
        args.sound_enabled = true;
        let rules = suggest_with(&data, &args);
        assert_eq!(rules.len(), 1);
        assert!(rules[0].notify.sound);
        args.sound_enabled = false;
        let silent = suggest_with(&data, &args);
        assert_eq!(silent.len(), 1);
        assert!(!silent[0].notify.sound);
    }

    #[test]
    fn block_list_drops_skill_by_display_or_internal_name() {
        let data = stub_data();
        let mut args = suggest_args();
        // Display-name block.
        args.blocked = vec!["sword".to_string()];
        assert!(suggest_with(&data, &args).is_empty());
        // Internal-name block catches the same skill.
        args.blocked = vec!["SWORDINTERNAL".to_string()];
        assert!(suggest_with(&data, &args).is_empty());
        // Unrelated block leaves the skill alone.
        args.blocked = vec!["Unarmed".to_string()];
        assert_eq!(suggest_with(&data, &args).len(), 1);
    }

    #[test]
    fn block_list_is_symmetric_across_display_internal_and_numeric_forms() {
        let data = stub_data();
        let inputs = vec![
            "Sword".to_string(),
            "SwordInternal".to_string(),
            "11".to_string(),
        ];
        // A block on any one form drops every form of the same skill.
        for blocked in ["sword", "SWORDINTERNAL", "11"] {
            let kept = apply_skill_block_list(&inputs, &[blocked.to_string()], &data);
            assert!(kept.is_empty(), "block {blocked} must drop all forms");
        }
        let kept = apply_skill_block_list(&inputs, &["Unarmed".to_string()], &data);
        assert_eq!(kept, inputs);
    }

    #[test]
    fn block_list_expands_case_variant_entries() {
        let data = stub_data();
        // Lowercase display entry expands to the internal form even against
        // an uppercase internal input that resolve_skill cannot resolve.
        let kept = apply_skill_block_list(
            &["SWORDINTERNAL".to_string()],
            &["sword".to_string()],
            &data,
        );
        assert!(
            kept.is_empty(),
            "case-variant block must drop cross-form input: {kept:?}"
        );
        // And the reverse direction.
        let kept = apply_skill_block_list(
            &["Sword".to_string()],
            &["swordinternal".to_string()],
            &data,
        );
        assert!(
            kept.is_empty(),
            "lowercase internal block must drop display input: {kept:?}"
        );
    }

    #[test]
    fn block_list_expands_all_case_fold_matches() {
        use crate::game_data::SkillInfo;
        let mut data = stub_data();
        let fold_skill = |id: u32, name: &str, internal_name: &str| SkillInfo {
            id,
            name: name.to_string(),
            internal_name: internal_name.to_string(),
            description: None,
            icon_id: None,
            xp_table: None,
            keywords: Vec::new(),
            combat: None,
            max_bonus_levels: None,
            parents: Vec::new(),
            advancement_table: None,
            guest_level_cap: None,
            hide_when_zero: None,
            advancement_hints: None,
            rewards: None,
            reports: None,
            raw_json: serde_json::Value::Null,
        };
        // Fold collision: "beta" case-folds to Alpha's internal name and
        // Beta's display name. Both skills' forms must expand.
        data.skills.insert(21, fold_skill(21, "Alpha", "Beta"));
        data.skills.insert(22, fold_skill(22, "Beta", "Gamma"));
        data.skill_name_index.insert("Alpha".to_string(), 21);
        data.skill_name_index.insert("Beta".to_string(), 22);
        data.skill_internal_name_index
            .insert("Beta".to_string(), 21);
        data.skill_internal_name_index
            .insert("Gamma".to_string(), 22);
        // Helper-level pin: the fold lookup itself must return BOTH matches
        // (a single-find implementation returns exactly one, by HashMap order).
        let mut ids: Vec<u32> = resolve_skills_case_insensitive(&data, "beta")
            .iter()
            .map(|s| s.id)
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![21, 22], "fold lookup must return every match");
        let kept = apply_skill_block_list(
            &["Gamma".to_string(), "ALPHA".to_string()],
            &["beta".to_string()],
            &data,
        );
        assert!(
            kept.is_empty(),
            "fold-collision block must drop both skills' forms: {kept:?}"
        );
    }

    #[test]
    fn block_list_exact_entry_does_not_block_fold_sibling() {
        use crate::game_data::SkillInfo;
        let mut data = stub_data();
        let fold_skill = |id: u32, name: &str, internal_name: &str| SkillInfo {
            id,
            name: name.to_string(),
            internal_name: internal_name.to_string(),
            description: None,
            icon_id: None,
            xp_table: None,
            keywords: Vec::new(),
            combat: None,
            max_bonus_levels: None,
            parents: Vec::new(),
            advancement_table: None,
            guest_level_cap: None,
            hide_when_zero: None,
            advancement_hints: None,
            rewards: None,
            reports: None,
            raw_json: serde_json::Value::Null,
        };
        data.skills.insert(21, fold_skill(21, "Alpha", "Beta"));
        data.skills.insert(22, fold_skill(22, "Beta", "Gamma"));
        data.skill_name_index.insert("Alpha".to_string(), 21);
        data.skill_name_index.insert("Beta".to_string(), 22);
        data.skill_internal_name_index
            .insert("Beta".to_string(), 21);
        data.skill_internal_name_index
            .insert("Gamma".to_string(), 22);
        // Exact entry "Beta" sole-resolves to skill 22; Alpha (21) shares the
        // folded string "beta" via its internal name but must survive.
        let kept = apply_skill_block_list(
            &["Alpha".to_string(), "Beta".to_string(), "Gamma".to_string()],
            &["Beta".to_string()],
            &data,
        );
        assert_eq!(kept, vec!["Alpha".to_string()]);
    }

    #[test]
    fn block_list_display_name_match_is_broad_across_shared_display_names() {
        use crate::game_data::SkillInfo;
        let mut data = stub_data();
        let shared_display_skill = |id: u32, internal: &str| SkillInfo {
            id,
            name: "Sword".to_string(),
            internal_name: internal.to_string(),
            description: None,
            icon_id: None,
            xp_table: None,
            keywords: Vec::new(),
            combat: None,
            max_bonus_levels: None,
            parents: Vec::new(),
            advancement_table: None,
            guest_level_cap: None,
            hide_when_zero: None,
            advancement_hints: None,
            rewards: None,
            reports: None,
            raw_json: serde_json::Value::Null,
        };
        // Second skill shares the display name "Sword" but has its own id and
        // internal name.
        data.skills
            .insert(22, shared_display_skill(22, "OtherSword"));
        data.skill_internal_name_index
            .insert("OtherSword".to_string(), 22);
        // Case-insensitive display-name expansion intentionally matches every
        // skill with that display name, so both skills are blocked together.
        let inputs = vec!["Sword".to_string(), "OtherSword".to_string()];
        let kept = apply_skill_block_list(&inputs, &["sword".to_string()], &data);
        assert!(
            kept.is_empty(),
            "broad display-name match must block both shared-name skills: {kept:?}"
        );
        // An internal-name entry resolves to its own skill and leaves the
        // other shared-display-name skill untouched.
        let kept = apply_skill_block_list(&inputs, &["OtherSword".to_string()], &data);
        assert_eq!(kept, vec!["Sword".to_string()]);
    }

    #[test]
    fn dismissals_drop_books_case_insensitively() {
        let data = stub_data();
        let mut args = suggest_args();
        args.dismissed = vec!["SWORD BASICS".to_string()];
        assert!(suggest_with(&data, &args).is_empty());
    }

    // ── Level gate regressions (auto-watch false positives) ──────────────
    // CDN-shaped stub: "Sword Basics" requires Sword level 15. The book is
    // unowned and its ability is unknown, so the level gate is the only thing
    // that can keep it out of the suggestion set.

    #[test]
    fn above_level_book_is_not_suggested() {
        let data = stub_data_with_requirement(SkillbookRequirement::Level(15));
        let mut args = suggest_args();
        args.skills = vec![trained("Sword", 14)];
        assert!(
            suggest_with(&data, &args).is_empty(),
            "Sword 14 cannot use a level-15 book"
        );
    }

    #[test]
    fn at_and_under_level_books_are_suggested() {
        let data = stub_data_with_requirement(SkillbookRequirement::Level(15));
        let mut args = suggest_args();
        // Exactly at the requirement.
        args.skills = vec![trained("Sword", 15)];
        let at = suggest_with(&data, &args);
        assert_eq!(at.len(), 1);
        assert_eq!(at[0].name, "Skillbook: Sword Basics");
        // Well above the requirement.
        args.skills = vec![trained("Sword", 25)];
        assert_eq!(suggest_with(&data, &args).len(), 1);
    }

    #[test]
    fn explicit_future_pick_bypasses_level_gate() {
        let data = stub_data_with_requirement(SkillbookRequirement::Level(15));
        let mut args = suggest_args();
        // Mode (2): user explicitly asked to watch this skill, even though
        // the character is far below the book's required level.
        args.skills = vec![future("Sword")];
        let rules = suggest_with(&data, &args);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].name, "Skillbook: Sword Basics");
        // Display-name and internal-name picks behave identically.
        args.skills = vec![future("SwordInternal")];
        assert_eq!(suggest_with(&data, &args).len(), 1);
    }

    #[test]
    fn future_pick_wins_when_skill_is_also_trained_below_level() {
        let data = stub_data_with_requirement(SkillbookRequirement::Level(15));
        let mut args = suggest_args();
        // Same skill arrives from both modes; the explicit pick must win
        // regardless of the (sorted/insertion) order of the two inputs.
        for skills in [
            vec![trained("Sword", 3), future("Sword")],
            vec![future("Sword"), trained("Sword", 3)],
        ] {
            args.skills = skills;
            assert_eq!(suggest_with(&data, &args).len(), 1);
        }
    }

    /// Behavioral check of the command body: blocked_skills and
    /// known_abilities are both Vec<String> and cannot be told apart by the
    /// declaration/arity pin, so drive the real command with distinct values.
    #[test]
    fn suggest_command_wires_blocked_and_known_arguments() {
        use tauri::Manager;
        let app = tauri::test::mock_app();
        let state: GameDataState = std::sync::Arc::new(tokio::sync::RwLock::new(stub_data()));
        app.manage(state);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        #[derive(Default)]
        struct Args {
            blocked: Vec<String>,
            known: Vec<String>,
            owned: Vec<String>,
            dismissed: Vec<String>,
            existing: Vec<String>,
        }
        let call = |args: Args| {
            rt.block_on(suggest_auto_skillbook_rules(
                vec![trained("Sword", 0)],
                args.blocked,
                args.known,
                args.owned,
                args.dismissed,
                args.existing,
                false,
                true,
                7,
                app.state::<GameDataState>(),
            ))
            .expect("suggest command")
        };
        // Five same-typed Vec<String> arguments: only distinct per-argument
        // values with individual assertions can kill a positional swap in the
        // command body.
        assert!(
            call(Args {
                blocked: vec!["Sword".to_string()],
                ..Default::default()
            })
            .is_empty(),
            "blocked_skills must reach the block list"
        );
        assert!(
            call(Args {
                known: vec!["ability_100".to_string()],
                ..Default::default()
            })
            .is_empty(),
            "known_abilities must reach the known-ability filter"
        );
        assert!(
            call(Args {
                owned: vec!["Sword Basics".to_string()],
                ..Default::default()
            })
            .is_empty(),
            "owned_names must reach the owned-book filter"
        );
        assert!(
            call(Args {
                dismissed: vec!["Sword Basics".to_string()],
                ..Default::default()
            })
            .is_empty(),
            "dismissed_names must reach the dismissal filter"
        );
        assert!(
            call(Args {
                existing: vec!["Sword Basics".to_string()],
                ..Default::default()
            })
            .is_empty(),
            "existing_names must suppress the already-watched book"
        );
        assert_eq!(call(Args::default()).len(), 1, "control case must suggest");
    }

    #[test]
    fn unusable_requirement_fails_closed_in_every_mode() {
        let data = stub_data_with_requirement(SkillbookRequirement::Unsatisfiable);
        let mut args = suggest_args();
        // Trained mode: no honest single skill-level pair exists, so the
        // book is dropped end-to-end (not just by the defensive key branch).
        args.skills = vec![trained("Sword", 100)];
        assert!(
            suggest_with(&data, &args).is_empty(),
            "unusable SkillReqs must never fire in trained mode"
        );
        // Future picks bypass the level comparison only; an unusable
        // requirement has no honest pair to bypass, so it stays dropped.
        args.skills = vec![future("Sword")];
        assert!(
            suggest_with(&data, &args).is_empty(),
            "unusable SkillReqs must never fire in future-pick mode"
        );
    }

    #[test]
    fn negative_trained_level_does_not_suppress_level_zero_book() {
        // Level(0) actually reads the clamped current level (0 <= clamped level),
        // so removing the clamp makes this book disappear.
        let data = stub_data_with_requirement(SkillbookRequirement::Level(0));
        let mut args = suggest_args();
        args.skills = vec![trained("Sword", -5)];
        assert_eq!(suggest_with(&data, &args).len(), 1);
    }

    #[test]
    fn block_list_does_not_eat_explicit_future_picks() {
        let data = stub_data();
        let mut args = suggest_args();
        args.blocked = vec!["Sword".to_string()];
        // Trained input is blocked, but the user's explicit future pick
        // survives (the control only claims to block trained skills).
        args.skills = vec![trained("Sword", 55), future("Sword")];
        assert_eq!(suggest_with(&data, &args).len(), 1);
    }

    #[test]
    fn unresolvable_skill_key_fails_closed_when_a_level_is_required() {
        let drifted = vec![
            SkillbookInfo {
                item_id: 1,
                name: "Needs level".to_string(),
                skill: "DriftedKey".to_string(),
                ability: "ability_1".to_string(),
                requirement: SkillbookRequirement::Level(15),
            },
            SkillbookInfo {
                item_id: 2,
                name: "No requirement".to_string(),
                skill: "DriftedKey".to_string(),
                ability: "ability_2".to_string(),
                requirement: SkillbookRequirement::None,
            },
        ];
        let levels = HashMap::from([("SwordInternal".to_string(), 50)]);
        let kept = apply_level_gate(drifted.clone(), &levels, &HashSet::new());
        let names: Vec<&str> = kept.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, vec!["No requirement"]);
        // An explicit future pick still bypasses, even for a drifted key.
        let future_keys = HashSet::from(["DriftedKey".to_string()]);
        let kept = apply_level_gate(drifted, &levels, &future_keys);
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn duplicate_trained_inputs_are_order_independent() {
        let data = stub_data_with_requirement(SkillbookRequirement::Level(15));
        let mut args = suggest_args();
        // Display + internal forms of one skill: max level wins either way.
        for skills in [
            vec![trained("Sword", 3), trained("SwordInternal", 15)],
            vec![trained("SwordInternal", 15), trained("Sword", 3)],
        ] {
            args.skills = skills;
            assert_eq!(suggest_with(&data, &args).len(), 1);
        }
    }

    #[test]
    fn level_gate_runs_before_cross_list_dedupe() {
        use crate::game_data::SkillInfo;
        let mut data = stub_data();
        data.skills.insert(
            12,
            SkillInfo {
                id: 12,
                name: "Unarmed".to_string(),
                internal_name: "UnarmedInternal".to_string(),
                description: None,
                icon_id: None,
                xp_table: None,
                keywords: Vec::new(),
                combat: None,
                max_bonus_levels: None,
                parents: Vec::new(),
                advancement_table: None,
                guest_level_cap: None,
                hide_when_zero: None,
                advancement_hints: None,
                rewards: None,
                reports: None,
                raw_json: serde_json::Value::Null,
            },
        );
        data.skill_name_index.insert("Unarmed".to_string(), 12);
        data.skill_internal_name_index
            .insert("UnarmedInternal".to_string(), 12);
        let split_book = |skill: &str, requirement: SkillbookRequirement| SkillbookInfo {
            item_id: 99,
            name: "Split Primer".to_string(),
            skill: skill.to_string(),
            ability: "ability_99".to_string(),
            requirement,
        };
        // Synthetic split-bucket index (build_all_indices places each item in
        // one bucket today): the same item is judged under two skill keys.
        // Gate-first must keep the surviving occurrence regardless of order.
        data.skillbooks_by_skill.insert(
            "SwordInternal".to_string(),
            vec![split_book("SwordInternal", SkillbookRequirement::Level(15))],
        );
        data.skillbooks_by_skill.insert(
            "UnarmedInternal".to_string(),
            vec![split_book(
                "UnarmedInternal",
                SkillbookRequirement::Level(1),
            )],
        );
        let mut args = suggest_args();
        for skills in [
            vec![trained("Sword", 10), trained("Unarmed", 10)],
            vec![trained("Unarmed", 10), trained("Sword", 10)],
        ] {
            args.skills = skills;
            let rules = suggest_with(&data, &args);
            assert_eq!(rules.len(), 1, "level gate must run before dedupe");
            assert_eq!(rules[0].name, "Skillbook: Split Primer");
        }
    }

    #[test]
    fn generation_is_deterministic_and_manual_independent() {
        let data = stub_data();
        let args = suggest_args();
        let first = suggest_with(&data, &args);
        let second = suggest_with(&data, &args);
        assert_eq!(format!("{first:?}"), format!("{second:?}"));
        // A persisted manual rule covering the book suppresses its session
        // twin; the manual list itself is only read, never mutated.
        let mut args = suggest_args();
        let manual_condition = "Sword Basics".to_string();
        args.existing = vec![manual_condition.clone()];
        assert!(suggest_with(&data, &args).is_empty());
        assert_eq!(args.existing, vec![manual_condition]);
        // Every generated rule carries the session marker, never a manual shape.
        assert!(
            first
                .iter()
                .all(|r| r.source.as_deref() == Some(AUTO_SKILLBOOK_SOURCE))
        );
    }

    #[test]
    fn backstop_parses_prefix_and_covers_item_conditions() {
        assert_eq!(
            auto_hit_book_name("Skillbook: Sword Basics"),
            Some("Sword Basics")
        );
        assert_eq!(auto_hit_book_name("Manual"), None);
        let item_rule = WatchRule {
            id: 1,
            name: "Manual".to_string(),
            enabled: true,
            channels: None,
            match_mode: ConditionMatch::Any,
            conditions: vec![WatchCondition::ContainsItemLink("sword basics".to_string())],
            notify: WatchNotifyConfig {
                sound: false,
                toast: true,
                highlight: true,
            },
            source: None,
        };
        let text_rule = WatchRule {
            id: 2,
            name: "Manual text".to_string(),
            enabled: true,
            channels: None,
            match_mode: ConditionMatch::Any,
            conditions: vec![WatchCondition::ContainsText("SWORD".to_string())],
            notify: WatchNotifyConfig {
                sound: false,
                toast: true,
                highlight: true,
            },
            source: None,
        };
        let sender_rule = WatchRule {
            id: 3,
            name: "From someone".to_string(),
            enabled: true,
            channels: None,
            match_mode: ConditionMatch::Any,
            conditions: vec![WatchCondition::FromSender("TraderJoe".to_string())],
            notify: WatchNotifyConfig {
                sound: false,
                toast: true,
                highlight: true,
            },
            source: None,
        };
        // Item/text coverage suppresses; sender scope never covers a book.
        assert!(manual_covers_book(
            std::slice::from_ref(&item_rule),
            "Sword Basics"
        ));
        assert!(manual_covers_book(
            std::slice::from_ref(&text_rule),
            "Sword Basics"
        ));
        assert!(!manual_covers_book(
            std::slice::from_ref(&sender_rule),
            "Sword Basics"
        ));
        assert!(!manual_covers_book(
            &[item_rule, text_rule, sender_rule],
            "Unarmed Basics"
        ));
    }

    #[test]
    fn disabled_manual_rule_does_not_cover_book() {
        let mk = |enabled: bool| WatchRule {
            id: 9,
            name: "Manual".to_string(),
            enabled,
            channels: None,
            match_mode: ConditionMatch::Any,
            conditions: vec![WatchCondition::ContainsItemLink("Sword Basics".to_string())],
            notify: WatchNotifyConfig {
                sound: false,
                toast: true,
                highlight: true,
            },
            source: None,
        };
        // Enabled manual twin suppresses the auto rule (no double-fire).
        assert!(manual_covers_book(&[mk(true)], "Sword Basics"));
        // Disabled manual rule fires nothing (evaluate_rules skips it), so it
        // must not suppress the auto twin either — else the book goes silent.
        assert!(!manual_covers_book(&[mk(false)], "Sword Basics"));
    }
}
