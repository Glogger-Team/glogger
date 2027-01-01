use super::DbPool;
use super::game_state_commands::normalize_contract_ts;
use crate::cdn_commands::GameDataState;
use crate::game_data::GameData;
use serde::{Deserialize, Serialize};
/// Tauri commands for character report import and querying
use std::collections::HashMap;
use tauri::AppHandle;
use tauri::State;

// ── JSON Deserialization Structs (match game's Character export format: Export Character as JSON in Settings → VIP) ───────

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct CharacterReport {
    pub character: String,
    pub server_name: String,
    pub timestamp: String,
    pub report: String,
    #[allow(dead_code)]
    pub report_version: u32,
    pub race: String,
    pub skills: HashMap<String, SkillData>,
    pub recipe_completions: HashMap<String, i64>,
    pub current_stats: HashMap<String, f64>,
    pub currencies: HashMap<String, i64>,
    #[serde(rename = "NPCs")]
    pub npcs: HashMap<String, NpcFavorData>,
    #[serde(default)]
    pub active_quests: Vec<String>,
    #[serde(default)]
    pub active_work_orders: Vec<String>,
    #[serde(default)]
    pub completed_work_orders: Vec<String>,
    /// Completed (non-work-order) quests. Only present in newer VIP exports;
    /// older exports omit the field entirely, hence `default`.
    #[serde(default)]
    pub completed_quests: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SkillData {
    pub level: i32,
    pub bonus_levels: i32,
    pub xp_toward_next_level: i64,
    pub xp_needed_for_next_level: i64,
    pub abilities: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct NpcFavorData {
    #[serde(default)]
    pub favor_level: String,
    /// Raw favor point total. New in VIP exports alongside the 10/21/2026
    /// update; older exports omit it, hence `default`.
    #[serde(default)]
    pub favor: Option<f64>,
    /// Councils spent at this NPC's vendor. Live game key is `CouncilsSpent`
    /// (verified 10/21 export); `CouncilsSpentAtVendor` alias keeps the
    /// pre-release probe shape parsing.
    #[serde(default, alias = "CouncilsSpentAtVendor")]
    pub councils_spent: Option<i64>,
    /// Vendor reset time, if a reset timer is active. New; older omit.
    #[serde(default)]
    pub vendor_reset_time: Option<String>,
    /// Weekly gift counter from VIP report exports (`GiftsThisWeek`).
    /// Observed in VIP exports; older exports omit it, hence `default`.
    #[serde(default)]
    pub gifts_this_week: Option<i64>,
    /// Player notes for this NPC (entered via the game GUI). New; older omit.
    #[serde(default)]
    pub player_notes: Option<String>,
}

// ── Command Response Types ───────────────────────────────────────────────────

#[derive(Serialize, specta::Type)]
pub struct ImportResult {
    pub character_name: String,
    pub server_name: String,
    pub snapshot_timestamp: String,
    #[specta(type = u32)]
    pub skills_imported: usize,
    #[specta(type = u32)]
    pub npcs_imported: usize,
    #[specta(type = u32)]
    pub recipes_imported: usize,
    #[specta(type = u32)]
    pub stats_imported: usize,
    #[specta(type = u32)]
    pub currencies_imported: usize,
    #[specta(type = u32)]
    pub quests_imported: usize,
    pub was_duplicate: bool,
}

#[derive(Serialize, specta::Type)]
pub struct CharacterSnapshotSummary {
    #[specta(type = u32)]
    pub id: i64,
    pub character_name: String,
    pub server_name: String,
    pub snapshot_timestamp: String,
    pub race: String,
    pub import_date: String,
    #[specta(type = u32)]
    pub skill_count: usize,
}

#[derive(Serialize, specta::Type)]
pub struct SnapshotSkillLevel {
    pub skill_name: String,
    pub level: i32,
    pub bonus_levels: i32,
    #[specta(type = u32)]
    pub xp_toward_next: i64,
    #[specta(type = u32)]
    pub xp_needed_for_next: i64,
}

#[derive(Serialize, specta::Type)]
pub struct SnapshotSkillAbility {
    pub skill_name: String,
    pub ability_key: String,
}

#[derive(Serialize, specta::Type)]
pub struct SnapshotNpcFavor {
    pub npc_key: String,
    pub favor_level: String,
    pub favor: Option<f64>,
    #[specta(type = Option<u32>)]
    pub councils_spent_at_vendor: Option<i64>,
    pub vendor_reset_time: Option<String>,
    pub player_notes: Option<String>,
    #[specta(type = Option<u32>)]
    pub gifts_this_week: Option<i64>,
    /// Owning snapshot's game timestamp — lets consumers compare snapshot
    /// freshness against live `last_confirmed_at`.
    pub snapshot_timestamp: Option<String>,
}

#[derive(Serialize, specta::Type)]
pub struct SnapshotRecipeCompletion {
    pub recipe_key: String,
    #[specta(type = u32)]
    pub completions: i64,
}

#[derive(Serialize, specta::Type)]
pub struct SnapshotStat {
    pub stat_key: String,
    pub value: f64,
}

#[derive(Serialize, specta::Type)]
pub struct SnapshotCurrency {
    pub currency_key: String,
    #[specta(type = u32)]
    pub amount: i64,
}

#[derive(Serialize, specta::Type)]
pub struct SnapshotActiveQuest {
    pub quest_key: String,
    pub category: String,
}

#[derive(Serialize, specta::Type)]
pub struct CharacterInfo {
    pub character_name: String,
    pub server_name: String,
    pub latest_snapshot: String,
    #[specta(type = u32)]
    pub snapshot_count: usize,
}

#[derive(Serialize, specta::Type)]
pub struct SkillDiff {
    pub skill_name: String,
    pub old_level: i32,
    pub new_level: i32,
    pub level_change: i32,
    #[specta(type = u32)]
    pub old_xp: i64,
    #[specta(type = u32)]
    pub new_xp: i64,
}

// ── Commands ─────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn import_character_report<R: tauri::Runtime>(
    db: State<'_, DbPool>,
    cdn: State<'_, GameDataState>,
    app: AppHandle<R>,
    file_path: String,
) -> Result<ImportResult, String> {
    import_character_report_with_app(&db, &cdn, &app, &file_path)
}

/// Runtime-generic body of the manual-picker command so a mock app can pin
/// the emit in tests. Three of the four production skill-reseeding paths use
/// this helper or the setup_commands emitters; the coordinator calls its
/// `emit_character_report_domains_if_fresh` helper.
fn import_character_report_with_app<R: tauri::Runtime>(
    db: &DbPool,
    cdn: &GameDataState,
    app: &AppHandle<R>,
    file_path: &str,
) -> Result<ImportResult, String>
where
    AppHandle<R>: tauri::Emitter<R>,
{
    let result = import_character_report_internal(db, file_path, cdn)?;
    if !result.was_duplicate {
        // The manual picker reseeds game_state_skills too; without this the
        // auto-watch level gate stays stale until some other control changes.
        crate::setup_commands::emit_skills_updated(app);
    }
    Ok(result)
}

/// Internal import logic, callable without Tauri State wrapper.
/// Takes the shared [`GameDataState`] handle and only takes a short read
/// lock around the game-state seeding step, so callers never hold the CDN
/// lock across file I/O or the DB transaction.
pub fn import_character_report_internal(
    db: &DbPool,
    file_path: &str,
    game_data: &GameDataState,
) -> Result<ImportResult, String> {
    // 1. Read file
    let raw_json =
        std::fs::read_to_string(file_path).map_err(|e| format!("Failed to read file: {e}"))?;

    // 2. Deserialize
    let mut report: CharacterReport = serde_json::from_str(&raw_json)
        .map_err(|e| format!("Failed to parse character report: {e}"))?;
    report.character = report.character.trim().to_string();
    report.server_name = report.server_name.trim().to_string();

    // 3. Validate report type
    if report.report != "CharacterSheet" {
        return Err(format!(
            "Wrong report type: expected \"CharacterSheet\", got \"{}\"",
            report.report
        ));
    }

    // 3b. Reject placeholder reports from the game's extra-report bug:
    // missing character name in filename, "???" name, race "error".
    if report.character.trim().is_empty()
        || report.character.trim() == "???"
        || report.race.trim().eq_ignore_ascii_case("error")
    {
        return Err(format!(
            "Skipping placeholder character report (character {:?}, race {:?})",
            report.character, report.race
        ));
    }

    let mut conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;

    // 4. Begin transaction
    let conn = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;

    let result = (|| -> Result<ImportResult, String> {
        // 5. Insert snapshot (skip duplicates)
        conn.execute(
            "INSERT INTO character_snapshots (character_name, server_name, snapshot_timestamp, race, raw_json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(character_name, server_name, snapshot_timestamp) DO NOTHING",
            rusqlite::params![
                report.character,
                report.server_name,
                report.timestamp,
                report.race,
                raw_json,
            ],
        ).map_err(|e| format!("Failed to store character report: {e}"))?;

        // 6. Check if insert created a new row
        let changes = conn.changes();
        if changes == 0 {
            return Ok(ImportResult {
                character_name: report.character.clone(),
                server_name: report.server_name.clone(),
                snapshot_timestamp: report.timestamp.clone(),
                skills_imported: 0,
                npcs_imported: 0,
                recipes_imported: 0,
                stats_imported: 0,
                currencies_imported: 0,
                quests_imported: 0,
                was_duplicate: true,
            });
        }

        let snapshot_id = conn.last_insert_rowid();

        // 7. Batch insert skill levels
        let mut skill_stmt = conn.prepare(
            "INSERT INTO character_skill_levels (snapshot_id, skill_name, level, bonus_levels, xp_toward_next, xp_needed_for_next)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)"
        ).map_err(|e| format!("Failed to prepare skill insert: {e}"))?;

        for (skill_name, skill_data) in &report.skills {
            let base_level = skill_data.level - skill_data.bonus_levels;
            skill_stmt
                .execute(rusqlite::params![
                    snapshot_id,
                    skill_name,
                    base_level,
                    skill_data.bonus_levels,
                    skill_data.xp_toward_next_level,
                    skill_data.xp_needed_for_next_level,
                ])
                .map_err(|e| format!("Failed to insert skill {skill_name}: {e}"))?;
        }

        // 7b. Batch insert known abilities (deduped per skill; None/empty skipped)
        {
            use std::collections::HashSet;
            let mut ability_stmt = conn
                .prepare(
                    "INSERT INTO snapshot_skill_abilities (snapshot_id, skill_name, ability_key)
             VALUES (?1, ?2, ?3)",
                )
                .map_err(|e| format!("Failed to prepare ability insert: {e}"))?;

            for (skill_name, skill_data) in &report.skills {
                let Some(abilities) = skill_data.abilities.as_ref() else {
                    continue;
                };
                let mut seen = HashSet::new();
                for ability_key in abilities {
                    if ability_key.is_empty() || !seen.insert(ability_key) {
                        continue;
                    }
                    ability_stmt
                        .execute(rusqlite::params![snapshot_id, skill_name, ability_key,])
                        .map_err(|e| format!("Failed to insert ability {ability_key}: {e}"))?;
                }
            }
        }

        // 8. Batch insert NPC favor
        let mut npc_stmt = conn
            .prepare(
                "INSERT INTO character_npc_favor (snapshot_id, npc_key, favor_level, favor, councils_spent_at_vendor, vendor_reset_time, player_notes, gifts_this_week)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .map_err(|e| format!("Failed to prepare NPC insert: {e}"))?;

        for (npc_key, npc_data) in &report.npcs {
            npc_stmt
                .execute(rusqlite::params![
                    snapshot_id,
                    npc_key,
                    npc_data.favor_level,
                    npc_data.favor,
                    npc_data.councils_spent,
                    npc_data.vendor_reset_time,
                    npc_data.player_notes,
                    npc_data.gifts_this_week,
                ])
                .map_err(|e| format!("Failed to insert NPC {npc_key}: {e}"))?;
        }

        // 9. Batch insert recipe completions
        let mut recipe_stmt = conn
            .prepare(
                "INSERT INTO character_recipe_completions (snapshot_id, recipe_key, completions)
             VALUES (?1, ?2, ?3)",
            )
            .map_err(|e| format!("Failed to prepare recipe insert: {e}"))?;

        for (recipe_key, completions) in &report.recipe_completions {
            recipe_stmt
                .execute(rusqlite::params![snapshot_id, recipe_key, completions,])
                .map_err(|e| format!("Failed to insert recipe {recipe_key}: {e}"))?;
        }

        // 10. Batch insert stats
        let mut stat_stmt = conn
            .prepare(
                "INSERT INTO character_stats (snapshot_id, stat_key, value)
             VALUES (?1, ?2, ?3)",
            )
            .map_err(|e| format!("Failed to prepare stat insert: {e}"))?;

        for (stat_key, value) in &report.current_stats {
            stat_stmt
                .execute(rusqlite::params![snapshot_id, stat_key, value,])
                .map_err(|e| format!("Failed to insert stat {stat_key}: {e}"))?;
        }

        // 11. Batch insert currencies
        let mut currency_stmt = conn
            .prepare(
                "INSERT INTO character_currencies (snapshot_id, currency_key, amount)
             VALUES (?1, ?2, ?3)",
            )
            .map_err(|e| format!("Failed to prepare currency insert: {e}"))?;

        for (currency_key, amount) in &report.currencies {
            currency_stmt
                .execute(rusqlite::params![snapshot_id, currency_key, amount,])
                .map_err(|e| format!("Failed to insert currency {currency_key}: {e}"))?;
        }
        // Absolute currency history: write one snapshot_import point per
        // currency at the export timestamp (delta vs the previous point).
        let mut currency_history_rows: Vec<(String, i64)> = report
            .currencies
            .iter()
            .map(|(key, amount)| (key.clone(), *amount))
            .collect();
        currency_history_rows.sort_by(|a, b| a.0.cmp(&b.0));
        crate::db::currency_history_commands::record_currency_snapshot_slice(
            &conn,
            &report.character,
            &report.server_name,
            &report.timestamp,
            &currency_history_rows,
            crate::db::currency_history_commands::SOURCE_SNAPSHOT_IMPORT,
        )
        .map_err(|e| format!("Failed to record currency quantity history: {e}"))?;

        // 12. Batch insert active quests
        let mut quest_stmt = conn
            .prepare(
                "INSERT INTO character_active_quests (snapshot_id, quest_key, category)
             VALUES (?1, ?2, ?3)",
            )
            .map_err(|e| format!("Failed to prepare quest insert: {e}"))?;

        for quest_key in &report.active_quests {
            quest_stmt
                .execute(rusqlite::params![snapshot_id, quest_key, "active"])
                .map_err(|e| format!("Failed to insert active quest {quest_key}: {e}"))?;
        }
        for quest_key in &report.active_work_orders {
            quest_stmt
                .execute(rusqlite::params![snapshot_id, quest_key, "work_order"])
                .map_err(|e| format!("Failed to insert work order {quest_key}: {e}"))?;
        }
        for quest_key in &report.completed_work_orders {
            quest_stmt
                .execute(rusqlite::params![
                    snapshot_id,
                    quest_key,
                    "completed_work_order"
                ])
                .map_err(|e| format!("Failed to insert completed work order {quest_key}: {e}"))?;
        }
        for quest_key in &report.completed_quests {
            quest_stmt
                .execute(rusqlite::params![snapshot_id, quest_key, "completed"])
                .map_err(|e| format!("Failed to insert completed quest {quest_key}: {e}"))?;
        }
        let quests_imported = report.active_quests.len()
            + report.active_work_orders.len()
            + report.completed_work_orders.len()
            + report.completed_quests.len();

        // 13. Seed game state from snapshot (timestamp deconfliction: only overwrite if newer).
        // Short read: the CDN lock is held only for the seed queries, never
        // across file I/O or the outer transaction setup.
        seed_game_state_from_snapshot(&conn, &report, &game_data.blocking_read())?;

        Ok(ImportResult {
            character_name: report.character.clone(),
            server_name: report.server_name.clone(),
            snapshot_timestamp: report.timestamp.clone(),
            skills_imported: report.skills.len(),
            npcs_imported: report.npcs.len(),
            recipes_imported: report.recipe_completions.len(),
            stats_imported: report.current_stats.len(),
            currencies_imported: report.currencies.len(),
            quests_imported,
            was_duplicate: false,
        })
    })();

    // 12. Commit (a dropped `Transaction` rolls back on any earlier `?`)
    let value = result?;
    conn.commit()
        .map_err(|e| format!("Failed to commit transaction: {e}"))?;

    Ok(value)
}

#[tauri::command]
pub fn get_characters(db: State<'_, DbPool>) -> Result<Vec<CharacterInfo>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT character_name, server_name,
                MAX(snapshot_timestamp) as latest_snapshot,
                COUNT(*) as snapshot_count
         FROM character_snapshots
         GROUP BY character_name, server_name
         ORDER BY latest_snapshot DESC",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([], |row| {
            Ok(CharacterInfo {
                character_name: row.get(0)?,
                server_name: row.get(1)?,
                latest_snapshot: row.get(2)?,
                snapshot_count: row.get::<_, i64>(3)? as usize,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn get_character_snapshots(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: Option<String>,
) -> Result<Vec<CharacterSnapshotSummary>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let (sql, params): (&str, Vec<Box<dyn rusqlite::types::ToSql>>) = if let Some(ref server) =
        server_name
    {
        (
            "SELECT cs.id, cs.character_name, cs.server_name, cs.snapshot_timestamp,
                    cs.race, datetime(cs.import_date) as import_date,
                    (SELECT COUNT(*) FROM character_skill_levels WHERE snapshot_id = cs.id) as skill_count
             FROM character_snapshots cs
             WHERE cs.character_name = ?1 AND cs.server_name = ?2
             ORDER BY cs.snapshot_timestamp DESC",
            vec![
                Box::new(character_name.clone()) as Box<dyn rusqlite::types::ToSql>,
                Box::new(server.clone()),
            ],
        )
    } else {
        (
            "SELECT cs.id, cs.character_name, cs.server_name, cs.snapshot_timestamp,
                    cs.race, datetime(cs.import_date) as import_date,
                    (SELECT COUNT(*) FROM character_skill_levels WHERE snapshot_id = cs.id) as skill_count
             FROM character_snapshots cs
             WHERE cs.character_name = ?1
             ORDER BY cs.snapshot_timestamp DESC",
            vec![Box::new(character_name.clone()) as Box<dyn rusqlite::types::ToSql>],
        )
    };

    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map(rusqlite::params_from_iter(params.iter()), |row| {
            Ok(CharacterSnapshotSummary {
                id: row.get(0)?,
                character_name: row.get(1)?,
                server_name: row.get(2)?,
                snapshot_timestamp: row.get(3)?,
                race: row.get(4)?,
                import_date: row.get(5)?,
                skill_count: row.get::<_, i64>(6)? as usize,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn get_snapshot_skills(
    db: State<'_, DbPool>,
    snapshot_id: i64,
) -> Result<Vec<SnapshotSkillLevel>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT skill_name, level, bonus_levels, xp_toward_next, xp_needed_for_next
         FROM character_skill_levels
         WHERE snapshot_id = ?1
         ORDER BY skill_name",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([snapshot_id], |row| {
            Ok(SnapshotSkillLevel {
                skill_name: row.get(0)?,
                level: row.get(1)?,
                bonus_levels: row.get(2)?,
                xp_toward_next: row.get(3)?,
                xp_needed_for_next: row.get(4)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn get_snapshot_skill_abilities(
    db: State<'_, DbPool>,
    snapshot_id: i64,
) -> Result<Vec<SnapshotSkillAbility>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT skill_name, ability_key
         FROM snapshot_skill_abilities
         WHERE snapshot_id = ?1
         ORDER BY skill_name, ability_key",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([snapshot_id], |row| {
            Ok(SnapshotSkillAbility {
                skill_name: row.get(0)?,
                ability_key: row.get(1)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn get_snapshot_npc_favor(
    db: State<'_, DbPool>,
    snapshot_id: i64,
) -> Result<Vec<SnapshotNpcFavor>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT cnf.npc_key, cnf.favor_level, cnf.favor, cnf.councils_spent_at_vendor,
                    cnf.vendor_reset_time, cnf.player_notes, cnf.gifts_this_week, cs.snapshot_timestamp
             FROM character_npc_favor cnf
             JOIN character_snapshots cs ON cnf.snapshot_id = cs.id
             WHERE cnf.snapshot_id = ?1
             ORDER BY cnf.npc_key",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([snapshot_id], |row| {
            Ok(SnapshotNpcFavor {
                npc_key: row.get(0)?,
                favor_level: row.get(1)?,
                favor: row.get(2)?,
                councils_spent_at_vendor: row.get(3)?,
                vendor_reset_time: row.get(4)?,
                player_notes: row.get(5)?,
                gifts_this_week: row.get(6)?,
                snapshot_timestamp: row.get(7)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn get_snapshot_recipes(
    db: State<'_, DbPool>,
    snapshot_id: i64,
) -> Result<Vec<SnapshotRecipeCompletion>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT recipe_key, completions
         FROM character_recipe_completions
         WHERE snapshot_id = ?1
         ORDER BY recipe_key",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([snapshot_id], |row| {
            Ok(SnapshotRecipeCompletion {
                recipe_key: row.get(0)?,
                completions: row.get(1)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn get_snapshot_stats(
    db: State<'_, DbPool>,
    snapshot_id: i64,
) -> Result<Vec<SnapshotStat>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT stat_key, value
         FROM character_stats
         WHERE snapshot_id = ?1
         ORDER BY stat_key",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([snapshot_id], |row| {
            Ok(SnapshotStat {
                stat_key: row.get(0)?,
                value: row.get(1)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn get_snapshot_currencies(
    db: State<'_, DbPool>,
    snapshot_id: i64,
) -> Result<Vec<SnapshotCurrency>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT currency_key, amount
         FROM character_currencies
         WHERE snapshot_id = ?1
         ORDER BY currency_key",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([snapshot_id], |row| {
            Ok(SnapshotCurrency {
                currency_key: row.get(0)?,
                amount: row.get(1)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn get_snapshot_active_quests(
    db: State<'_, DbPool>,
    snapshot_id: i64,
) -> Result<Vec<SnapshotActiveQuest>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT quest_key, category
         FROM character_active_quests
         WHERE snapshot_id = ?1
         ORDER BY category, quest_key",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([snapshot_id], |row| {
            Ok(SnapshotActiveQuest {
                quest_key: row.get(0)?,
                category: row.get(1)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn compare_snapshots(
    db: State<'_, DbPool>,
    snapshot_id_old: i64,
    snapshot_id_new: i64,
) -> Result<Vec<SkillDiff>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    // Get skills from both snapshots and compute diffs using UNION to emulate FULL OUTER JOIN
    let mut stmt = conn
        .prepare(
            "SELECT
            skill_name,
            MAX(CASE WHEN snapshot_id = ?1 THEN level ELSE 0 END) as old_level,
            MAX(CASE WHEN snapshot_id = ?2 THEN level ELSE 0 END) as new_level,
            MAX(CASE WHEN snapshot_id = ?2 THEN level ELSE 0 END) -
                MAX(CASE WHEN snapshot_id = ?1 THEN level ELSE 0 END) as level_change,
            MAX(CASE WHEN snapshot_id = ?1 THEN xp_toward_next ELSE 0 END) as old_xp,
            MAX(CASE WHEN snapshot_id = ?2 THEN xp_toward_next ELSE 0 END) as new_xp
         FROM character_skill_levels
         WHERE snapshot_id IN (?1, ?2)
         GROUP BY skill_name
         ORDER BY skill_name",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map(rusqlite::params![snapshot_id_old, snapshot_id_new], |row| {
            Ok(SkillDiff {
                skill_name: row.get(0)?,
                old_level: row.get(1)?,
                new_level: row.get(2)?,
                level_change: row.get(3)?,
                old_xp: row.get(4)?,
                new_xp: row.get(5)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

// ── Game State Seeding ──────────────────────────────────────────────────────

/// Seed game state tables from a character snapshot.
/// Uses timestamp deconfliction: only overwrites if snapshot is newer than existing data.
fn seed_game_state_from_snapshot(
    conn: &rusqlite::Connection,
    report: &CharacterReport,
    game_data: &GameData,
) -> Result<(), String> {
    let character = &report.character;
    let server = &report.server_name;
    let ts = &report.timestamp;

    // Auto-create server record if not exists
    conn.execute(
        "INSERT INTO servers (server_name) VALUES (?1) ON CONFLICT DO NOTHING",
        rusqlite::params![server],
    )
    .map_err(|e| format!("Failed to upsert server: {e}"))?;

    // Seed skills — resolve internal names to canonical IDs + display names.
    // The anchor (`xp_snapshot_at`) is the export timestamp space-normalized
    // (same shape as the currency anchor): the chat writer drops same-level
    // awards at or before it as already inside this absolute, while newer
    // awards accumulate on top. `last_confirmed_at` keeps the raw export
    // stamp (cross-format comparator semantics — see the cross-format
    // note on `apply_chat_xp_award`); only the anchor normalizes, so the
    // award-vs-anchor compare stays same-format.
    let anchor_at = normalize_contract_ts(ts);
    let mut skill_stmt = conn.prepare(
        "INSERT INTO game_state_skills (character_name, server_name, skill_id, skill_name, level, base_level, bonus_levels, xp, tnl, max_level, last_confirmed_at, xp_snapshot_at, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?11, 'snapshot')
         ON CONFLICT(character_name, server_name, skill_id) DO UPDATE SET
            skill_name = excluded.skill_name,
            level = excluded.level,
            base_level = excluded.base_level,
            bonus_levels = excluded.bonus_levels,
            xp = excluded.xp,
            tnl = excluded.tnl,
            last_confirmed_at = excluded.last_confirmed_at,
            xp_snapshot_at = excluded.xp_snapshot_at,
            source = excluded.source
         WHERE excluded.last_confirmed_at > game_state_skills.last_confirmed_at"
    ).map_err(|e| format!("Failed to prepare game state skill upsert: {e}"))?;

    for (skill_name, skill_data) in &report.skills {
        let (skill_id, display_name) = match game_data.resolve_skill(skill_name) {
            Some(info) => (info.id as i64, info.name.clone()),
            None => (0i64, skill_name.clone()),
        };
        let base_level = skill_data.level - skill_data.bonus_levels;
        skill_stmt
            .execute(rusqlite::params![
                character,
                server,
                skill_id,
                display_name,
                skill_data.level, // level (total — JSON's "Level" already includes bonuses)
                base_level,       // base_level (total minus bonuses)
                skill_data.bonus_levels,
                skill_data.xp_toward_next_level,
                skill_data.xp_needed_for_next_level,
                ts,
                anchor_at,
            ])
            .map_err(|e| format!("Failed to upsert skill: {e}"))?;
    }

    // Seed recipes — snapshot uses string keys like "Recipe_12345", extract numeric ID
    let mut recipe_stmt = conn.prepare(
        "INSERT INTO game_state_recipes (character_name, server_name, recipe_id, completion_count, last_confirmed_at, source)
         VALUES (?1, ?2, ?3, ?4, ?5, 'snapshot')
         ON CONFLICT(character_name, server_name, recipe_id) DO UPDATE SET
            completion_count = excluded.completion_count,
            last_confirmed_at = excluded.last_confirmed_at,
            source = excluded.source
         WHERE excluded.last_confirmed_at > game_state_recipes.last_confirmed_at"
    ).map_err(|e| format!("Failed to prepare game state recipe upsert: {e}"))?;

    for (recipe_key, completions) in &report.recipe_completions {
        // Snapshot keys are InternalName strings (e.g., "Butter", "OrcishFlour").
        // Look up the numeric recipe ID from the CDN internal name index.
        if let Some(&recipe_id) = game_data.recipe_internal_name_index.get(recipe_key) {
            recipe_stmt
                .execute(rusqlite::params![
                    character,
                    server,
                    recipe_id as i64,
                    completions,
                    ts,
                ])
                .map_err(|e| format!("Failed to upsert recipe: {e}"))?;
        }
    }

    // Seed NPC favor tiers — snapshots provide tier names; per-line deltas live
    // in favor_events (session sums by query) and point totals stay in
    // character_npc_favor.favor. Nothing here touches either.
    let mut favor_stmt = conn.prepare(
        "INSERT INTO game_state_favor (character_name, server_name, npc_key, npc_name, favor_tier, cumulative_delta, last_confirmed_at, source)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, 'snapshot')
         ON CONFLICT(character_name, server_name, npc_key) DO UPDATE SET
            npc_name = excluded.npc_name,
            favor_tier = excluded.favor_tier,
            last_confirmed_at = excluded.last_confirmed_at,
            source = 'snapshot'
         WHERE excluded.last_confirmed_at > game_state_favor.last_confirmed_at"
    ).map_err(|e| format!("Failed to prepare game state favor upsert: {e}"))?;

    for (npc_key, favor_data) in &report.npcs {
        let display_name = game_data
            .npcs
            .get(npc_key)
            .map(|info| info.name.clone())
            .unwrap_or_else(|| npc_key.clone());
        favor_stmt
            .execute(rusqlite::params![
                character,
                server,
                npc_key,
                display_name,
                favor_data.favor_level,
                ts,
            ])
            .map_err(|e| format!("Failed to upsert favor: {e}"))?;
    }

    // Seed NPC vendor spend/reset from the new VIP fields. Councils-spent and
    // reset time live in the vendor table (per-NPC spend tracking); NPCs with
    // neither field (older exports) are skipped, leaving rows untouched.
    {
        let mut vendor_stmt = conn.prepare(
            "INSERT INTO game_state_npc_vendor (character_name, server_name, npc_key, councils_earned_current, vendor_gold_timer_start, last_confirmed_at)
             VALUES (?1, ?2, ?3, COALESCE(?4, 0), ?5, ?6)
             ON CONFLICT(character_name, server_name, npc_key) DO UPDATE SET
                councils_earned_current = COALESCE(?4, game_state_npc_vendor.councils_earned_current),
                vendor_gold_timer_start = COALESCE(?5, game_state_npc_vendor.vendor_gold_timer_start),
                last_confirmed_at = excluded.last_confirmed_at
             WHERE excluded.last_confirmed_at > game_state_npc_vendor.last_confirmed_at"
        ).map_err(|e| format!("Failed to prepare vendor spend upsert: {e}"))?;

        for (npc_key, npc_data) in &report.npcs {
            if npc_data.councils_spent.is_none() && npc_data.vendor_reset_time.is_none() {
                continue;
            }
            vendor_stmt
                .execute(rusqlite::params![
                    character,
                    server,
                    npc_key,
                    npc_data.councils_spent,
                    npc_data.vendor_reset_time,
                    ts,
                ])
                .map_err(|e| format!("Failed to upsert vendor spend for {npc_key}: {e}"))?;
        }
    }

    let mut currency_stmt = conn.prepare(
        "INSERT INTO game_state_currencies (character_name, server_name, currency_name, amount, last_confirmed_at, source)
         VALUES (?1, ?2, ?3, ?4, ?5, 'snapshot')
         ON CONFLICT(character_name, server_name, currency_name) DO UPDATE SET
            amount = excluded.amount,
            last_confirmed_at = excluded.last_confirmed_at,
            source = excluded.source
         WHERE excluded.last_confirmed_at > game_state_currencies.last_confirmed_at"
    ).map_err(|e| format!("Failed to prepare game state currency upsert: {e}"))?;

    for (currency_name, amount) in &report.currencies {
        currency_stmt
            .execute(rusqlite::params![
                character,
                server,
                currency_name,
                *amount as f64,
                ts,
            ])
            .map_err(|e| format!("Failed to upsert currency: {e}"))?;
    }

    // Re-anchor the council-wallet estimate (migration v56) on this export's
    // GOLD balance, resetting the running `delta_since` to 0 — live chat deltas
    // accrue from here (see coordinator::accrue_currency_delta). Only re-anchors
    // when this snapshot post-dates the stored anchor, so importing an older
    // export can't clobber a fresher anchor. Export stamps are ISO
    // (`2026-10-21T12:00:00Z`); normalize to space-format UTC so the accrual
    // guard (`event_ts > anchor_at`) string-compares like with like against
    // the `"%Y-%m-%d %H:%M:%S"` chat stamps — a raw `T` sorts after same-day
    // space stamps and would drop intraday post-export deltas.
    if let Some(gold) = report.currencies.get("GOLD") {
        let anchor_at = normalize_contract_ts(ts);
        conn.execute(
            "INSERT INTO currency_estimate
                (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since, updated_at)
             VALUES (?1, ?2, 'GOLD', ?3, ?4, 0, datetime('now'))
             ON CONFLICT(character_name, server_name, currency_name) DO UPDATE SET
                anchor_amount = excluded.anchor_amount,
                anchor_at = excluded.anchor_at,
                delta_since = 0,
                updated_at = excluded.updated_at
             WHERE currency_estimate.anchor_at IS NULL
                OR excluded.anchor_at > currency_estimate.anchor_at",
            rusqlite::params![character, server, *gold, anchor_at],
        )
        .map_err(|e| format!("Failed to re-anchor currency estimate: {e}"))?;
    }

    // Seed storage vault contents from the latest item snapshot
    // Full replacement — snapshot is authoritative for storage state
    conn.execute(
        "DELETE FROM game_state_storage WHERE character_name = ?1 AND server_name = ?2",
        rusqlite::params![character, server],
    )
    .map_err(|e| format!("Failed to clear storage: {e}"))?;

    // Find the latest item snapshot for this character+server
    let latest_snapshot_id: Option<i64> = conn
        .query_row(
            "SELECT cis.id FROM character_item_snapshots cis
         WHERE cis.character_name = ?1 AND cis.server_name = ?2
         ORDER BY cis.snapshot_timestamp DESC LIMIT 1",
            rusqlite::params![character, server],
            |row| row.get(0),
        )
        .ok();

    if let Some(snapshot_id) = latest_snapshot_id {
        let mut storage_query = conn
            .prepare(
                "SELECT storage_vault, type_id, item_name, stack_size, rarity
             FROM character_snapshot_items
             WHERE item_snapshot_id = ?1 AND storage_vault != '' AND is_in_inventory = 0
             ORDER BY id",
            )
            .map_err(|e| format!("Failed to prepare storage query: {e}"))?;

        let mut storage_insert = conn.prepare(
            "INSERT INTO game_state_storage (character_name, server_name, vault_key, instance_id, item_name, item_type_id, stack_size, rarity, last_confirmed_at, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'snapshot')"
        ).map_err(|e| format!("Failed to prepare storage insert: {e}"))?;

        // Snapshot items don't have real instance IDs, so generate synthetic ones per vault
        let rows: Vec<(String, i64, String, i64, Option<String>)> = storage_query
            .query_map(rusqlite::params![snapshot_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })
            .map_err(|e| format!("Failed to query storage items: {e}"))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| format!("Failed to read storage item rows: {e}"))?;

        for (i, (vault_key, type_id, item_name, stack_size, rarity)) in rows.iter().enumerate() {
            // Use negative synthetic instance IDs to avoid collision with real ones
            let synthetic_id = -(i as i64 + 1);
            storage_insert
                .execute(rusqlite::params![
                    character,
                    server,
                    vault_key,
                    synthetic_id,
                    item_name,
                    type_id,
                    stack_size,
                    rarity.as_deref(),
                    ts,
                ])
                .map_err(|e| format!("Failed to insert storage item: {e}"))?;
        }
    }

    eprintln!("[game_state] Seeded game state from snapshot for {character} on {server} at {ts}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::run_migrations;
    use crate::settings::SettingsManager;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tauri::{Emitter, Listener, Manager};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    /// Panic-safe temp-dir guard: `Drop` removes the directory (best-effort)
    /// even when an assertion unwinds. Bind it before the pool/app/settings so
    /// it drops last.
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

    /// Unique temp dir per call: `SystemTime` nanos repeat when parallel tests
    /// start in the same tick, so a bare-nanos dir let two helpers share one
    /// path — files from one test leaked into another's scan. `create_dir`
    /// refuses stale PID-recycled reuse; nanos keep retries distinct.
    fn unique_temp_dir(prefix: &str) -> TempDirGuard {
        loop {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            // Nanos kept for human-sortable names; pid + counter carry uniqueness.
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let dir =
                std::env::temp_dir().join(format!("{prefix}_{}_{nanos}_{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => break TempDirGuard { path: dir },
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("tmp dir {}: {e}", dir.display()),
            }
        }
    }

    /// Migrated in-memory DB wrapped in the app's pool type. Shared-cache
    /// memory URI so `reads` and `writes` hit the same DB (migrations run
    /// through `writes`; `import_*` writes through `writes`, query commands
    /// read through `reads`). Unique name per call keeps tests isolated.
    fn pool() -> DbPool {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let mk = |query_only: bool| {
            r2d2_sqlite::SqliteConnectionManager::file(format!(
                "file:character_abilities_test_{n}?mode=memory&cache=shared"
            ))
            .with_init(move |conn| {
                if query_only {
                    conn.execute_batch(
                        "PRAGMA journal_mode=WAL;
                         PRAGMA busy_timeout=5000;
                         PRAGMA synchronous=NORMAL;
                         PRAGMA foreign_keys=ON;
                         PRAGMA query_only=ON;",
                    )
                } else {
                    conn.execute_batch(
                        "PRAGMA journal_mode=WAL;
                         PRAGMA busy_timeout=5000;
                         PRAGMA synchronous=NORMAL;
                         PRAGMA foreign_keys=ON;",
                    )
                }
            })
        };
        let writes = r2d2::Pool::builder()
            .max_size(1)
            .build(mk(false))
            .expect("writes pool");
        let reads = r2d2::Pool::builder()
            .max_size(2)
            .build(mk(true))
            .expect("reads pool");
        let conn = writes.get().expect("conn");
        run_migrations(&conn, None).expect("migrations");
        drop(conn);
        DbPool::from_pools(reads, writes)
    }

    fn empty_game_data() -> GameDataState {
        std::sync::Arc::new(tokio::sync::RwLock::new(GameData::empty()))
    }

    const FIXTURE: &str = "../test_data/inventory/completeState/Character_TestPlayer_Dreva.json";

    /// One channel for real emits and a distinct sentinel, so duplicate
    /// suppression is proven by ordering rather than a negative timeout.
    fn listening_events(
        handle: &tauri::AppHandle<tauri::test::MockRuntime>,
    ) -> std::sync::mpsc::Receiver<(String, Vec<String>)> {
        let (tx, rx) = std::sync::mpsc::channel();
        let domain_tx = tx.clone();
        handle.listen("game-state-updated", move |event| {
            let payload: Vec<String> = serde_json::from_str(event.payload()).unwrap();
            domain_tx
                .send(("game-state-updated".to_string(), payload))
                .ok();
        });
        handle.listen("dedupe-sentinel", move |event| {
            tx.send((
                "dedupe-sentinel".to_string(),
                vec![event.payload().to_string()],
            ))
            .ok();
        });
        rx
    }

    fn assert_no_duplicate_emit(
        handle: &tauri::AppHandle<tauri::test::MockRuntime>,
        rx: &std::sync::mpsc::Receiver<(String, Vec<String>)>,
    ) {
        handle
            .emit("dedupe-sentinel", "marker")
            .expect("sentinel emit");
        let (name, _) = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("sentinel delivered");
        assert_eq!(name, "dedupe-sentinel", "duplicate import must not emit");
    }

    /// The manual picker reseeds game_state_skills too. Without the emit its
    /// level gate stays stale until another control changes.
    #[test]
    fn manual_report_import_emits_skills_domain() {
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let (tx, rx) = std::sync::mpsc::channel::<Vec<String>>();
        handle.listen("game-state-updated", move |event| {
            let payload: Vec<String> = serde_json::from_str(event.payload()).unwrap();
            tx.send(payload).ok();
        });
        app.manage(pool());
        app.manage(empty_game_data());
        let result = import_character_report_with_app(
            &app.state::<DbPool>(),
            &app.state::<GameDataState>(),
            handle,
            FIXTURE,
        )
        .expect("manual import");
        assert!(!result.was_duplicate);
        let domains = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("skills domain emitted");
        assert_eq!(domains, vec!["skills"], "manual emit payload");
    }

    /// Exercise the actual Tauri command wrapper, not only its generic body.
    #[test]
    fn manual_command_emits_only_for_fresh_imports() {
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let rx = listening_events(handle);
        app.manage(pool());
        app.manage(empty_game_data());
        let result = import_character_report::<tauri::test::MockRuntime>(
            app.state::<DbPool>(),
            app.state::<GameDataState>(),
            handle.clone(),
            FIXTURE.to_string(),
        )
        .expect("manual command import");
        assert!(!result.was_duplicate);
        let (name, domains) = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("fresh command import emits");
        assert_eq!(name, "game-state-updated");
        assert_eq!(domains, vec!["skills"], "manual command emit payload");
        let duplicate = import_character_report::<tauri::test::MockRuntime>(
            app.state::<DbPool>(),
            app.state::<GameDataState>(),
            handle.clone(),
            FIXTURE.to_string(),
        )
        .expect("duplicate manual command import");
        assert!(duplicate.was_duplicate);
        assert_no_duplicate_emit(handle, &rx);
    }

    #[test]
    fn manual_import_duplicate_suppresses_emit() {
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let rx = listening_events(handle);
        let db = pool();
        let cdn = empty_game_data();
        let first = import_character_report_with_app(&db, &cdn, handle, FIXTURE)
            .expect("first manual import");
        assert!(!first.was_duplicate);
        let (name, domains) = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("fresh manual import emits");
        assert_eq!(name, "game-state-updated");
        assert_eq!(domains, vec!["skills"], "manual emit payload");
        let second = import_character_report_with_app(&db, &cdn, handle, FIXTURE)
            .expect("duplicate manual import");
        assert!(second.was_duplicate);
        assert_no_duplicate_emit(handle, &rx);
    }

    #[test]
    fn poll_import_duplicate_suppresses_emit() {
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let rx = listening_events(handle);
        let db = pool();
        let cdn = empty_game_data();
        let first =
            crate::setup_commands::import_latest_with_app(&db, &cdn, handle, FIXTURE, "TestPlayer")
                .expect("first poll import");
        assert!(first.is_some());
        let (name, domains) = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("fresh poll import emits");
        assert_eq!(name, "game-state-updated");
        assert_eq!(domains, vec!["skills"], "poll emit payload");
        let second =
            crate::setup_commands::import_latest_with_app(&db, &cdn, handle, FIXTURE, "TestPlayer")
                .expect("duplicate poll import");
        assert!(second.is_none());
        assert_no_duplicate_emit(handle, &rx);
    }

    /// Exercise the actual poll command, not only its generic body.
    #[test]
    fn poll_command_emits_only_for_fresh_imports() {
        let dir = account_report_dir();
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let rx = listening_events(handle);
        let settings = Arc::new(SettingsManager::new(dir.join("settings")).expect("settings"));
        let mut current = settings.get();
        current.game_data_path = dir.to_string_lossy().to_string();
        let revision = current.revision;
        settings.update(current, revision).expect("settings update");
        app.manage(pool());
        app.manage(empty_game_data());
        app.manage(settings);
        let first =
            crate::setup_commands::import_latest_report_for_character::<tauri::test::MockRuntime>(
                app.state::<DbPool>(),
                app.state::<GameDataState>(),
                handle.clone(),
                app.state::<Arc<SettingsManager>>(),
                "TestPlayer".to_string(),
                Some("Dreva".to_string()),
            )
            .expect("first poll command import");
        assert!(first.is_some());
        let (name, domains) = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("fresh poll command import emits");
        assert_eq!(name, "game-state-updated");
        assert_eq!(domains, vec!["skills"], "poll command emit payload");
        let second =
            crate::setup_commands::import_latest_report_for_character::<tauri::test::MockRuntime>(
                app.state::<DbPool>(),
                app.state::<GameDataState>(),
                handle.clone(),
                app.state::<Arc<SettingsManager>>(),
                "TestPlayer".to_string(),
                Some("Dreva".to_string()),
            )
            .expect("duplicate poll command import");
        assert!(second.is_none());
        assert_no_duplicate_emit(handle, &rx);
    }

    #[test]
    fn account_import_zero_fresh_reports_suppresses_emit() {
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let rx = listening_events(handle);
        crate::setup_commands::emit_skills_if_any(handle, 0);
        assert_no_duplicate_emit(handle, &rx);
        crate::setup_commands::emit_skills_if_any(handle, 1);
        let (name, domains) = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("fresh account import emits");
        assert_eq!(name, "game-state-updated");
        assert_eq!(domains, vec!["skills"], "account emit payload");
    }

    #[test]
    fn coordinator_character_report_domains_include_skills() {
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let rx = listening_events(handle);
        crate::coordinator::emit_character_report_domains_if_fresh(handle, false);
        let (name, domains) = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("coordinator emitted a domain batch");
        assert_eq!(name, "game-state-updated");
        assert_eq!(
            domains,
            vec![
                "skills",
                "recipes",
                "favor",
                "vendor",
                "currencies",
                "storage",
                "currency_estimate"
            ],
            "coordinator emit payload"
        );
    }

    #[test]
    fn coordinator_duplicate_report_suppresses_emit() {
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let rx = listening_events(handle);
        crate::coordinator::emit_character_report_domains_if_fresh(handle, true);
        assert_no_duplicate_emit(handle, &rx);
    }

    fn account_report_dir() -> TempDirGuard {
        let dir = unique_temp_dir("glogger-account-import");
        std::fs::create_dir_all(dir.join("Reports")).expect("reports dir");
        std::fs::copy(
            Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../test_data/inventory/completeState/Character_TestPlayer_Dreva.json"
            )),
            dir.join("Reports").join("Character_TestPlayer_Dreva.json"),
        )
        .expect("fixture copy");
        dir
    }

    fn padded_report_dir() -> TempDirGuard {
        let dir = account_report_dir();
        let path = dir.join("Reports").join("Character_TestPlayer_Dreva.json");
        let contents = std::fs::read_to_string(&path).expect("fixture read");
        let mut value: serde_json::Value = serde_json::from_str(&contents).expect("fixture json");
        value["Character"] = serde_json::json!("  TestPlayer  ");
        value["ServerName"] = serde_json::json!(" Dreva ");
        std::fs::write(&path, value.to_string()).expect("padded report write");
        dir
    }

    #[test]
    fn poll_command_trims_padded_character_and_server_header_and_args() {
        let dir = padded_report_dir();
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let settings = Arc::new(SettingsManager::new(dir.join("settings")).expect("settings"));
        let mut current = settings.get();
        current.game_data_path = dir.to_string_lossy().to_string();
        let revision = current.revision;
        settings.update(current, revision).expect("settings update");
        app.manage(pool());
        app.manage(empty_game_data());
        app.manage(settings);

        let result =
            crate::setup_commands::import_latest_report_for_character::<tauri::test::MockRuntime>(
                app.state::<DbPool>(),
                app.state::<GameDataState>(),
                handle.clone(),
                app.state::<Arc<SettingsManager>>(),
                " TestPlayer ".to_string(),
                Some(" Dreva ".to_string()),
            )
            .expect("padded poll command import")
            .expect("padded report matched");
        assert_eq!(result.character_name, "TestPlayer");
        assert_eq!(result.server_name, "Dreva");
        let conn = app.state::<DbPool>().get().expect("read conn");
        let trimmed: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM character_snapshots
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'",
                [],
                |row| row.get(0),
            )
            .expect("trimmed snapshot count");
        assert_eq!(trimmed, 1);
        let padded: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM character_snapshots
                 WHERE character_name <> TRIM(character_name)
                    OR server_name <> TRIM(server_name)",
                [],
                |row| row.get(0),
            )
            .expect("padded snapshot count");
        assert_eq!(padded, 0);
    }

    #[test]
    fn account_import_command_trims_padded_header() {
        let dir = padded_report_dir();
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let settings = Arc::new(SettingsManager::new(dir.join("settings")).expect("settings"));
        let mut current = settings.get();
        current.game_data_path = dir.to_string_lossy().to_string();
        let revision = current.revision;
        settings.update(current, revision).expect("settings update");
        app.manage(pool());
        app.manage(empty_game_data());
        app.manage(settings);

        let imported =
            crate::setup_commands::import_reports_for_server::<tauri::test::MockRuntime>(
                app.state::<DbPool>(),
                app.state::<GameDataState>(),
                handle.clone(),
                app.state::<Arc<SettingsManager>>(),
                "Dreva".to_string(),
            )
            .expect("padded account import");
        assert_eq!(imported, 1);
        let conn = app.state::<DbPool>().get().expect("read conn");
        let trimmed: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM character_snapshots
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'",
                [],
                |row| row.get(0),
            )
            .expect("trimmed snapshot count");
        assert_eq!(trimmed, 1);
        let padded: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM character_snapshots
                 WHERE character_name <> TRIM(character_name)
                    OR server_name <> TRIM(server_name)",
                [],
                |row| row.get(0),
            )
            .expect("padded snapshot count");
        assert_eq!(padded, 0);
    }

    #[test]
    fn account_import_command_duplicate_suppresses_emit() {
        let dir = account_report_dir();
        let app = tauri::test::mock_app();
        let settings = Arc::new(SettingsManager::new(dir.join("settings")).expect("settings"));
        let mut current = settings.get();
        current.game_data_path = dir.to_string_lossy().to_string();
        let revision = current.revision;
        settings.update(current, revision).expect("settings update");
        app.manage(pool());
        app.manage(empty_game_data());
        app.manage(settings);

        let handle = app.handle();
        let rx = listening_events(handle);

        let first = crate::setup_commands::import_reports_for_server::<tauri::test::MockRuntime>(
            app.state::<DbPool>(),
            app.state::<GameDataState>(),
            handle.clone(),
            app.state::<Arc<SettingsManager>>(),
            "Dreva".to_string(),
        )
        .expect("first account import");
        assert_eq!(first, 1, "fixture has one fresh character report");
        let (name, domains) = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("fresh account import emits");
        assert_eq!(name, "game-state-updated");
        assert_eq!(domains, vec!["skills"], "account emit payload");

        let second = crate::setup_commands::import_reports_for_server::<tauri::test::MockRuntime>(
            app.state::<DbPool>(),
            app.state::<GameDataState>(),
            handle.clone(),
            app.state::<Arc<SettingsManager>>(),
            "Dreva".to_string(),
        )
        .expect("duplicate account import");
        assert_eq!(second, 0, "re-import is a duplicate");
        assert_no_duplicate_emit(handle, &rx);
    }

    fn multi_report_dir() -> TempDirGuard {
        let dir = account_report_dir();
        let path = dir.join("Reports").join("Character_TestPlayer_Dreva.json");
        let contents = std::fs::read_to_string(&path).expect("fixture read");
        let mut value: serde_json::Value = serde_json::from_str(&contents).expect("fixture json");
        value["Character"] = serde_json::json!("TestPlayer2");
        std::fs::write(
            dir.join("Reports").join("Character_TestPlayer2_Dreva.json"),
            serde_json::to_string_pretty(&value).expect("second report json"),
        )
        .expect("second report write");
        dir
    }

    #[test]
    fn account_multi_report_import_emits_once_after_loop() {
        let dir = multi_report_dir();
        let app = tauri::test::mock_app();
        let settings = Arc::new(SettingsManager::new(dir.join("settings")).expect("settings"));
        let mut current = settings.get();
        current.game_data_path = dir.to_string_lossy().to_string();
        let revision = current.revision;
        settings.update(current, revision).expect("settings update");
        app.manage(pool());
        app.manage(empty_game_data());
        app.manage(settings);

        let handle = app.handle();
        let rx = listening_events(handle);
        let imported = crate::setup_commands::import_reports_for_server_with_app(
            &app.state::<DbPool>(),
            &app.state::<GameDataState>(),
            handle,
            &app.state::<Arc<SettingsManager>>(),
            "Dreva",
        )
        .expect("multi-report import");
        assert_eq!(imported, 2, "both characters are fresh");
        let (name, domains) = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("one emit after the loop");
        assert_eq!(name, "game-state-updated");
        assert_eq!(domains, vec!["skills"], "account emit payload");
        assert_no_duplicate_emit(handle, &rx);
    }

    #[test]
    fn failed_imports_do_not_emit_skills_domain() {
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let rx = listening_events(handle);
        let db = pool();
        let cdn = empty_game_data();
        let missing = "C:\\glogger-no-such-report.json";
        assert!(
            import_character_report_with_app(&db, &cdn, handle, missing).is_err(),
            "manual helper must propagate read errors"
        );
        assert!(
            crate::setup_commands::import_latest_with_app(&db, &cdn, handle, missing, "Nobody")
                .is_err(),
            "poll helper must propagate read errors"
        );
        let no_reports = unique_temp_dir("glogger-no-reports-dir");
        let no_reports_settings =
            Arc::new(SettingsManager::new(no_reports.join("settings")).expect("settings"));
        let mut current = no_reports_settings.get();
        current.game_data_path = no_reports.to_string_lossy().to_string();
        let revision = current.revision;
        no_reports_settings
            .update(current, revision)
            .expect("settings update");
        let count = crate::setup_commands::import_reports_for_server_with_app(
            &db,
            &cdn,
            handle,
            &no_reports_settings,
            "Dreva",
        )
        .expect("account import with no Reports directory");
        assert_eq!(count, 0, "no Reports directory means no clean import");

        // A valid header reaches the per-file Err arm when the full report
        // cannot deserialize (missing Skills).
        let broken = unique_temp_dir("glogger-broken-report");
        std::fs::create_dir_all(broken.join("Reports")).expect("reports dir");
        std::fs::write(
            broken.join("Reports").join("Character_Broken_Dreva.json"),
            r#"{"Character":"Broken","ServerName":"Dreva","Timestamp":"26-12-15 12:00:00","Report":"CharacterSheet","Race":"Human"}"#,
        )
        .expect("broken report write");
        let broken_settings =
            Arc::new(SettingsManager::new(broken.join("settings")).expect("settings"));
        let mut current = broken_settings.get();
        current.game_data_path = broken.to_string_lossy().to_string();
        let revision = current.revision;
        broken_settings
            .update(current, revision)
            .expect("settings update");
        let count = crate::setup_commands::import_reports_for_server_with_app(
            &db,
            &cdn,
            handle,
            &broken_settings,
            "Dreva",
        )
        .expect("account import with a broken report");
        assert_eq!(count, 0, "per-file Err arm must not count a clean import");
        assert_no_duplicate_emit(handle, &rx);
    }

    #[test]
    fn import_character_report_writes_currency_quantity_history_snapshot() {
        let db = pool();
        let game_data = empty_game_data();
        let result =
            import_character_report_internal(&db, FIXTURE, &game_data).expect("import fixture");
        assert!(!result.was_duplicate);
        {
            let conn = db.get().expect("read conn");
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM currency_quantity_history
                     WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'",
                    [],
                    |r| r.get(0),
                )
                .expect("history count");
            assert_eq!(count, 14, "one history row per report currency");
            let (amount, delta, source): (i64, i64, String) = conn
                .query_row(
                    "SELECT amount, delta, source FROM currency_quantity_history
                     WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'
                       AND currency_key = 'GOLD'
                       AND timestamp = (
                           SELECT timestamp FROM currency_quantity_history
                            WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'
                            ORDER BY timestamp LIMIT 1
                       )",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .expect("gold history row");
            assert_eq!(amount, 354771);
            assert_eq!(delta, 0);
            assert_eq!(source, "snapshot_import");
        }
        // Duplicate import is a no-op for history as well.
        let dup =
            import_character_report_internal(&db, FIXTURE, &game_data).expect("duplicate import");
        assert!(dup.was_duplicate);
        let conn = db.get().expect("read conn");
        let after: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM currency_quantity_history
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'",
                [],
                |r| r.get(0),
            )
            .expect("history count after duplicate");
        assert_eq!(after, 14);
    }

    #[test]
    fn import_persists_skill_abilities_from_fixture() {
        let db = pool();
        let game_data = empty_game_data();
        let result =
            import_character_report_internal(&db, FIXTURE, &game_data).expect("import fixture");
        assert!(!result.was_duplicate);

        let conn = db.get_write().expect("write conn");
        let snapshot_id: i64 = conn
            .query_row(
                "SELECT id FROM character_snapshots WHERE character_name = 'TestPlayer'",
                [],
                |row| row.get(0),
            )
            .expect("snapshot row");

        // Sword has 14 abilities in the fixture.
        let sword_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM snapshot_skill_abilities WHERE snapshot_id = ?1 AND skill_name = 'Sword'",
                [snapshot_id],
                |row| row.get(0),
            )
            .expect("sword count");
        assert_eq!(sword_count, 14, "Sword abilities persisted");

        let has_slash: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM snapshot_skill_abilities
                 WHERE snapshot_id = ?1 AND skill_name = 'Sword' AND ability_key = 'SwordSlash'",
                [snapshot_id],
                |row| row.get(0),
            )
            .expect("sword slash");
        assert_eq!(has_slash, 1, "SwordSlash row exists");

        // Unknown skill has ~20 entries in the fixture (observed 96); assert > 0, not exact.
        let unknown_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM snapshot_skill_abilities WHERE snapshot_id = ?1 AND skill_name = 'Unknown'",
                [snapshot_id],
                |row| row.get(0),
            )
            .expect("unknown count");
        assert!(unknown_count > 0, "Unknown abilities persisted");

        // Total matches the fixture's ability strings (432 observed; compute live).
        let raw: String = conn
            .query_row(
                "SELECT raw_json FROM character_snapshots WHERE id = ?1",
                [snapshot_id],
                |row| row.get(0),
            )
            .expect("raw json");
        let v: serde_json::Value = serde_json::from_str(&raw).expect("parse raw");
        let mut expected = 0i64;
        if let Some(skills) = v.get("Skills").and_then(|s| s.as_object()) {
            for skill in skills.values() {
                if let Some(abs) = skill.get("Abilities").and_then(|a| a.as_array()) {
                    expected += abs.len() as i64;
                }
            }
        }
        let stored: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM snapshot_skill_abilities WHERE snapshot_id = ?1",
                [snapshot_id],
                |row| row.get(0),
            )
            .expect("total count");
        assert_eq!(stored, expected, "every fixture ability persisted");
    }

    #[test]
    fn character_report_import_propagates_rarity_into_game_state_storage() {
        let db = pool();

        let game_data = empty_game_data();
        let raw = std::fs::read_to_string(FIXTURE).expect("fixture raw");
        let report: CharacterReport = serde_json::from_str(&raw).expect("parse fixture");
        {
            let conn = db.get_write().expect("write conn");
            conn.execute(
                "INSERT INTO character_item_snapshots
                    (character_name, server_name, snapshot_timestamp, raw_json)
                 VALUES (?1, ?2, ?3, '{}')",
                rusqlite::params![report.character, report.server_name, report.timestamp],
            )
            .expect("seed item snapshot");
            let snapshot_id = conn.last_insert_rowid();
            for (vault, name, type_id, rarity) in [
                ("Vault", "Gift A", 1001, Some("Epic")),
                ("Vault", "Gift B", 1002, Some("Legendary")),
                ("Vault", "Plain", 1003, None),
            ] {
                conn.execute(
                    "INSERT INTO character_snapshot_items
                        (item_snapshot_id, type_id, storage_vault, is_in_inventory,
                         stack_size, item_name, rarity)
                     VALUES (?1, ?2, ?3, 0, 1, ?4, ?5)",
                    rusqlite::params![snapshot_id, type_id, vault, name, rarity],
                )
                .expect("seed snapshot item");
            }
        }

        import_character_report_internal(&db, FIXTURE, &game_data).expect("import fixture");

        let conn = db.get().expect("read conn");
        let snapshot_id: i64 = conn
            .query_row(
                "SELECT id FROM character_item_snapshots
                 WHERE character_name = ?1 AND server_name = ?2",
                rusqlite::params![report.character, report.server_name],
                |row| row.get(0),
            )
            .expect("item snapshot row");
        let (joined, storage_rows, mismatches): (i64, i64, i64) = conn
            .query_row(
                "WITH snap AS (
                    SELECT storage_vault, type_id, item_name, rarity,
                           ROW_NUMBER() OVER (ORDER BY id) AS rn
                    FROM character_snapshot_items
                    WHERE item_snapshot_id = ?1 AND storage_vault != '' AND is_in_inventory = 0
                 ), paired AS (
                    SELECT gss.rarity AS stored, snap.rarity AS snapshotted
                    FROM game_state_storage AS gss
                    JOIN snap ON snap.storage_vault = gss.vault_key
                             AND snap.type_id = gss.item_type_id
                             AND snap.item_name = gss.item_name
                             AND snap.rn = -gss.instance_id
                    WHERE gss.character_name = ?2 AND gss.server_name = ?3
                 )
                 SELECT (SELECT COUNT(*) FROM paired),
                        (SELECT COUNT(*) FROM game_state_storage
                          WHERE character_name = ?2 AND server_name = ?3),
                        (SELECT COUNT(*) FROM paired
                          WHERE COALESCE(stored, '<null>') != COALESCE(snapshotted, '<null>'))",
                rusqlite::params![snapshot_id, report.character, report.server_name],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("rarity comparison");
        assert_eq!(
            joined, storage_rows,
            "every storage row pairs with its snapshot row"
        );
        assert_eq!(
            mismatches, 0,
            "every storage row carries its snapshot rarity"
        );

        let rows: Vec<(String, Option<String>)> = conn
            .prepare(
                "SELECT item_name, rarity FROM game_state_storage
                 WHERE character_name = ?1 AND server_name = ?2 ORDER BY item_name",
            )
            .expect("storage query")
            .query_map(
                rusqlite::params![report.character, report.server_name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("storage rows")
            .collect::<Result<_, _>>()
            .expect("collect storage rows");
        assert_eq!(
            rows,
            vec![
                ("Gift A".to_string(), Some("Epic".to_string())),
                ("Gift B".to_string(), Some("Legendary".to_string())),
                ("Plain".to_string(), None),
            ],
            "character report seed writes snapshot rarity verbatim"
        );
    }

    #[test]
    fn empty_abilities_skill_inserts_zero_rows() {
        let db = pool();
        let game_data = empty_game_data();
        import_character_report_internal(&db, FIXTURE, &game_data).expect("import fixture");

        let conn = db.get_write().expect("write conn");
        let snapshot_id: i64 = conn
            .query_row(
                "SELECT id FROM character_snapshots WHERE character_name = 'TestPlayer'",
                [],
                |row| row.get(0),
            )
            .expect("snapshot row");

        // Mycology has an empty Abilities array in the fixture.
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM snapshot_skill_abilities WHERE snapshot_id = ?1 AND skill_name = 'Mycology'",
                [snapshot_id],
                |row| row.get(0),
            )
            .expect("mycology count");
        assert_eq!(count, 0, "empty-abilities skill inserts zero rows");
    }

    #[test]
    fn old_export_without_npc_details_imports_with_nulls() {
        // The fixture predates the 10/21/2026 VIP fields: every NPC entry is
        // `{"FavorLevel": ...}` with no Favor/CouncilsSpentAtVendor/
        // VendorResetTime/PlayerNotes — the import must succeed with NULLs.
        let db = pool();
        let game_data = empty_game_data();
        import_character_report_internal(&db, FIXTURE, &game_data).expect("import fixture");

        let _snapshot_id: i64 = {
            let conn = db.get_write().expect("write conn");
            let snapshot_id: i64 = conn
                .query_row(
                    "SELECT id FROM character_snapshots WHERE character_name = 'TestPlayer'",
                    [],
                    |row| row.get(0),
                )
                .expect("snapshot row");

            let (favor, councils, reset, notes): (
                Option<f64>,
                Option<i64>,
                Option<String>,
                Option<String>,
            ) = conn
                .query_row(
                    "SELECT favor, councils_spent_at_vendor, vendor_reset_time, player_notes
                     FROM character_npc_favor WHERE snapshot_id = ?1 LIMIT 1",
                    [snapshot_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .expect("npc favor row");
            assert_eq!((favor, councils, reset, notes), (None, None, None, None));
            snapshot_id
        };
        // New keys must parse through serde (not just store): build a minimal
        // post-10/21-style report inline and import it. Key `CouncilsSpent` is
        // the live game spelling (verified 10/21 TwinkleofToes export);
        // `CouncilsSpentAtVendor` survives as a serde alias only.
        let dir = unique_temp_dir("glogger_npc_fields");
        let path = dir.join("Character_VipProbe_Dreva.json");
        std::fs::write(
            &path,
            serde_json::json!({
                "Character": "VipProbe",
                "ServerName": "Dreva",
                "Timestamp": "2026-10-21T12:00:00Z",
                "Report": "CharacterSheet",
                "ReportVersion": 1,
                "Race": "Human",
                "Skills": {},
                "RecipeCompletions": {},
                "CurrentStats": {},
                "Currencies": {},
                "NPCs": {
                    "TestVendor": {
                        "FavorLevel": "Friends",
                        "Favor": 1234.0,
                        "CouncilsSpent": 5000,
                        "VendorResetTime": "2026-10-21 00:00:00Z",
                        "PlayerNotes": "sells cheap cheese",
                        "GiftsThisWeek": 5
                    }
                }
            })
            .to_string(),
        )
        .expect("write probe report");
        import_character_report_internal(&db, path.to_str().expect("path"), &game_data)
            .expect("import probe report");

        {
            let conn = db.get_write().expect("write conn");
            let (favor, councils, reset, notes): (Option<f64>, Option<i64>, Option<String>, Option<String>) = conn
                .query_row(
                    "SELECT favor, councils_spent_at_vendor, vendor_reset_time, player_notes
                     FROM character_npc_favor
                     WHERE snapshot_id = (SELECT id FROM character_snapshots WHERE character_name = 'VipProbe')
                       AND npc_key = 'TestVendor'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .expect("probe npc row");
            let gifts: Option<i64> = conn
                .query_row(
                    "SELECT gifts_this_week FROM character_npc_favor
                     WHERE snapshot_id = (SELECT id FROM character_snapshots WHERE character_name = 'VipProbe')
                       AND npc_key = 'TestVendor'",
                    [],
                    |row| row.get(0),
                )
                .expect("probe gifts row");
            assert_eq!(favor, Some(1234.0));
            assert_eq!(councils, Some(5000));
            assert_eq!(reset.as_deref(), Some("2026-10-21 00:00:00Z"));
            assert_eq!(notes.as_deref(), Some("sells cheap cheese"));
            assert_eq!(gifts, Some(5));
        }
    }

    #[test]
    fn import_character_report_trims_padded_character_and_server_header() {
        let db = pool();
        let game_data = empty_game_data();
        let dir = unique_temp_dir("padded_character_import");
        let contents = std::fs::read_to_string(FIXTURE).expect("fixture read");
        let mut value: serde_json::Value = serde_json::from_str(&contents).expect("fixture json");
        value["Character"] = serde_json::json!("  TestPlayer  ");
        value["ServerName"] = serde_json::json!(" Dreva ");
        let path = dir.join("Character_Padded_Dreva.json");
        std::fs::write(&path, value.to_string()).expect("write padded report");

        let result =
            import_character_report_internal(&db, path.to_str().expect("path"), &game_data)
                .expect("padded import");
        assert!(!result.was_duplicate);
        assert_eq!(result.character_name, "TestPlayer");
        assert_eq!(result.server_name, "Dreva");

        let conn = db.get().expect("read conn");
        let trimmed_snapshot: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM character_snapshots
                 WHERE character_name = 'TestPlayer' AND server_name = 'Dreva'",
                [],
                |row| row.get(0),
            )
            .expect("trimmed snapshot count");
        assert_eq!(trimmed_snapshot, 1);
        let padded_snapshot: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM character_snapshots
                 WHERE character_name <> TRIM(character_name)
                    OR server_name <> TRIM(server_name)",
                [],
                |row| row.get(0),
            )
            .expect("padded snapshot count");
        assert_eq!(padded_snapshot, 0);
    }

    #[test]
    fn placeholder_report_is_rejected() {
        let db = pool();
        let game_data = empty_game_data();
        let dir = unique_temp_dir("glogger_placeholder");
        // The game's extra-report bug: "???" name, race "error".
        for (file, name, race) in [
            ("Character_.json", "???", "error"),
            ("Character_empty.json", "", "Human"),
            ("Character_err.json", "SomeName", "error"),
        ] {
            let path = dir.join(file);
            std::fs::write(
                &path,
                serde_json::json!({
                    "Character": name,
                    "ServerName": "Dreva",
                    "Timestamp": "2026-10-22T12:00:00Z",
                    "Report": "CharacterSheet",
                    "ReportVersion": 1,
                    "Race": race,
                    "Skills": {},
                    "RecipeCompletions": {},
                    "CurrentStats": {},
                    "Currencies": {},
                    "NPCs": {}
                })
                .to_string(),
            )
            .expect("write placeholder report");
            match import_character_report_internal(&db, path.to_str().expect("path"), &game_data) {
                Ok(_) => panic!("placeholder must be rejected: {file}"),
                Err(err) => assert!(err.contains("placeholder"), "unexpected error: {err}"),
            }
        }
        let count: i64 = db
            .get_write()
            .expect("write conn")
            .query_row("SELECT COUNT(*) FROM character_snapshots", [], |row| {
                row.get(0)
            })
            .expect("count");
        assert_eq!(count, 0);
    }

    /// Live-export regression: the real 10/21 TwinkleofToes report parses with
    /// its exact key spellings (`CouncilsSpent`, space-separated timestamps)
    /// and lands VIP rows end to end. Ignored: needs the game export next to
    /// the repo (Reports dir), not checked in.
    #[test]
    #[ignore]
    fn live_export_vip_fields_import_end_to_end() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../Reports/Character_TwinkleofToes_Dreva.json");
        if path.exists() {
            live_export_assert(&path);
            return;
        }
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_default();
        let alt = std::path::Path::new(&home).join(
            "AppData/LocalLow/Elder Game/Project Gorgon/Reports/Character_TwinkleofToes_Dreva.json",
        );
        if !alt.exists() {
            eprintln!(
                "smoke skipped: no live export at {path:?} or {alt:?} (set USERPROFILE to the game profile dir)"
            );
            return;
        }
        live_export_assert(&alt);
    }

    #[cfg(test)]
    fn live_export_assert(path: &std::path::Path) {
        let db = pool();
        let game_data = empty_game_data();
        import_character_report_internal(&db, path.to_str().expect("utf8 path"), &game_data)
            .expect("import live export");
        let conn = db.get_write().expect("write conn");
        let snapshot_id: i64 = conn
            .query_row(
                "SELECT id FROM character_snapshots WHERE character_name = 'TwinkleofToes'",
                [],
                |row| row.get(0),
            )
            .expect("snapshot row");
        // Raina: Friends tier + fractional favor, no councils, empty notes.
        let (favor, councils, notes): (Option<f64>, Option<i64>, Option<String>) = conn
            .query_row(
                "SELECT favor, councils_spent_at_vendor, player_notes
                 FROM character_npc_favor WHERE snapshot_id = ?1 AND npc_key = 'NPC_Raina'",
                [snapshot_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("raina row");
        assert!(
            (favor.unwrap() - 598.4678).abs() < 1e-3,
            "raina favor {favor:?}"
        );
        assert_eq!(councils, Some(0));
        assert_eq!(notes.as_deref(), Some(""));
        // Bendith: councils spent + vendor reset land on the snapshot row…
        let (spent, reset): (Option<i64>, Option<String>) = conn
            .query_row(
                "SELECT councils_spent_at_vendor, vendor_reset_time
                 FROM character_npc_favor WHERE snapshot_id = ?1 AND npc_key = 'NPC_Bendith'",
                [snapshot_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("bendith row");
        assert_eq!(spent, Some(48));
        assert_eq!(reset.as_deref(), Some("2026-10-21 21:36:13Z"));
        // …and seed the live vendor table (spend + timer, not gold columns).
        let (earned, timer): (Option<i64>, Option<String>) = conn
            .query_row(
                "SELECT councils_earned_current, vendor_gold_timer_start
                 FROM game_state_npc_vendor
                 WHERE character_name = 'TwinkleofToes' AND npc_key = 'NPC_Bendith'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("bendith vendor seed");
        assert_eq!(earned, Some(48));
        assert_eq!(timer.as_deref(), Some("2026-10-21 21:36:13Z"));
        // Sword abilities persist as bare InternalName keys.
        let sword_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM snapshot_skill_abilities WHERE snapshot_id = ?1 AND skill_name = 'Sword'",
                [snapshot_id],
                |row| row.get(0),
            )
            .expect("sword count");
        assert_eq!(sword_count, 18, "live Sword ability count");
        let has_slash: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM snapshot_skill_abilities
                 WHERE snapshot_id = ?1 AND skill_name = 'Sword' AND ability_key = 'SwordSlash'",
                [snapshot_id],
                |row| row.get(0),
            )
            .expect("sword slash");
        assert_eq!(has_slash, 1);
    }
}

// ── Specta schema export (shared schema contract) ───────────────
// `character` IPC payload shapes derive `specta::Type` so
// `src/types/character.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test character_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<ImportResult>()
        .register::<CharacterSnapshotSummary>()
        .register::<SnapshotSkillLevel>()
        .register::<SnapshotSkillAbility>()
        .register::<SnapshotNpcFavor>()
        .register::<SnapshotRecipeCompletion>()
        .register::<SnapshotStat>()
        .register::<SnapshotCurrency>()
        .register::<SnapshotActiveQuest>()
        .register::<CharacterInfo>()
        .register::<SkillDiff>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/character.specta.ts` must equal
    /// what `export_bindings` derives from the `character` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test character_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_character_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/character.specta.ts",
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
