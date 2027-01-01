use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize};
/// Tauri commands for first-time setup and character management
///
/// Handles game folder validation, character discovery from Reports,
/// and user_characters CRUD for the startup flow.
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

use crate::cdn_commands::GameDataState;
use crate::db::DbPool;
use crate::db::character_identity::{
    CanonicalCharacterIdentity, CharacterIdentitySource, real_server_name,
    reconcile_planner_character,
};
use crate::settings::{AppSettings, SettingsManager};

/// Timestamped log line for startup diagnostics.
macro_rules! startup_log {
    ($($arg:tt)*) => {
        eprintln!("[{}] {}", ZonedDateTime::now().strftime("%H:%M:%S%.3f"), format!($($arg)*));
    };
}

/// Announce that a report import reseeded `game_state_skills`. The auto
/// skillbook watch listener rebuilds its level gate on the `skills` domain;
/// without this emit a poll import leaves the session set stale.
pub(crate) fn emit_skills_updated<R: tauri::Runtime>(app: &AppHandle<R>)
where
    AppHandle<R>: Emitter<R>,
{
    // Best-effort: a dropped emit only delays the rebuild to the next control
    // change — the import itself has already succeeded and is durable.
    app.emit("game-state-updated", vec!["skills"]).ok();
}

/// Runtime-generic body of the poll import path: a duplicate re-import must
/// not emit, a fresh import does. Kept separate from the file-discovery
/// command so both behaviors are executable in tests.
pub(crate) fn import_latest_with_app<R: tauri::Runtime>(
    db: &DbPool,
    cdn: &GameDataState,
    app: &AppHandle<R>,
    file_path: &str,
    character_name: &str,
) -> Result<Option<crate::db::character_commands::ImportResult>, String>
where
    AppHandle<R>: Emitter<R>,
{
    let result =
        crate::db::character_commands::import_character_report_internal(db, file_path, cdn)?;
    if result.was_duplicate {
        return Ok(None);
    }
    startup_log!("Imported character report for {}", character_name);
    emit_skills_updated(app);
    Ok(Some(result))
}

/// Runtime-generic tail of the account-wide import: emit exactly once and
/// only when at least one fresh report landed (duplicates leave imported=0).
pub(crate) fn emit_skills_if_any<R: tauri::Runtime>(app: &AppHandle<R>, imported: u32)
where
    AppHandle<R>: Emitter<R>,
{
    if imported > 0 {
        emit_skills_updated(app);
    }
}

// ── Response Types ──────────────────────────────────────────────────────────

#[derive(Serialize, specta::Type)]
pub struct GameDataPathValidation {
    pub path_exists: bool,
    pub player_log_found: bool,
    pub chat_logs_found: bool,
    pub reports_found: bool,
}

#[derive(Serialize, Clone, specta::Type)]
pub struct DiscoveredCharacter {
    pub character_name: String,
    pub server_name: String,
    #[specta(type = u32)]
    pub report_count: usize,
    pub latest_report_time: Option<String>,
}

#[derive(Serialize, specta::Type)]
pub struct UserCharacter {
    #[specta(type = u32)]
    pub id: i64,
    pub character_name: String,
    pub server_name: String,
    pub source: String,
    pub is_active: bool,
    pub latest_report_time: Option<String>,
    pub last_login_time: Option<String>,
}

// ── Minimal JSON struct for reading report headers ──────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ReportHeader {
    character: String,
    server_name: String,
    timestamp: Option<String>,
    report: Option<String>,
    #[serde(default)]
    race: Option<String>,
}

/// Placeholder reports from the game's extra-report bug: missing character
/// name, "???" name, or race "error". Filtered on the CharacterSheet
/// scan/import paths and the Storage scan/import paths (name + race via
/// `ReportHeader`; inventory DB reject is name-only since `StorageReport`
/// carries no race field).
fn is_placeholder_report(character: &str, race: Option<&str>) -> bool {
    let name = character.trim();
    if name.is_empty() || name == "???" {
        return true;
    }
    if let Some(r) = race
        && r.trim().eq_ignore_ascii_case("error")
    {
        return true;
    }
    false
}

// ── Commands ────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn validate_game_data_path(path: String) -> GameDataPathValidation {
    let base = Path::new(&path);

    // Player.log is only detected next to the chosen game-data folder.
    // (A global/default-path hit is unrelated to THIS folder and must not
    // make a bad path look valid — previously ORed.)
    let player_log_found = base.join("Player.log").exists();

    GameDataPathValidation {
        path_exists: base.exists() && base.is_dir(),
        player_log_found,
        chat_logs_found: base.join("ChatLogs").is_dir(),
        reports_found: base.join("Reports").is_dir(),
    }
}

#[tauri::command]
pub fn scan_reports_for_characters(path: String) -> Result<Vec<DiscoveredCharacter>, String> {
    let reports_dir = Path::new(&path).join("Reports");

    if !reports_dir.is_dir() {
        return Ok(Vec::new());
    }

    let entries = std::fs::read_dir(&reports_dir)
        .map_err(|e| format!("Failed to read Reports directory: {e}"))?;

    // Accumulate by (character_name, server_name)
    let mut char_map: HashMap<(String, String), (usize, Option<String>)> = HashMap::new();

    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();

        // Only process Character_*.json files
        if !file_name.starts_with("Character_") || !file_name.ends_with(".json") {
            continue;
        }

        let file_path = entry.path();
        let contents = match std::fs::read_to_string(&file_path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        let header: ReportHeader = match serde_json::from_str(&contents) {
            Ok(h) => h,
            Err(_) => continue,
        };
        // Only count CharacterSheet reports
        if header.report.as_deref() != Some("CharacterSheet") {
            continue;
        }

        // Skip the game's placeholder extra report (??? name / error race)
        let character = header.character.trim();
        if is_placeholder_report(character, header.race.as_deref()) {
            continue;
        }

        let key = (character.to_string(), header.server_name.trim().to_string());
        let entry = char_map.entry(key).or_insert((0, None));
        entry.0 += 1;

        // Track the latest timestamp
        if let Some(ts) = &header.timestamp
            && entry.1.as_ref().is_none_or(|existing| ts > existing)
        {
            entry.1 = Some(ts.clone());
        }
    }

    let mut result: Vec<DiscoveredCharacter> = char_map
        .into_iter()
        .map(|((name, server), (count, latest))| DiscoveredCharacter {
            character_name: name,
            server_name: server,
            report_count: count,
            latest_report_time: latest,
        })
        .collect();

    // Sort by latest report time descending, then by name
    result.sort_by(|a, b| {
        b.latest_report_time
            .cmp(&a.latest_report_time)
            .then_with(|| a.character_name.cmp(&b.character_name))
    });

    Ok(result)
}

/// Record a character in `user_characters` (startup picker state).
///
/// `source` is sticky toward `'report'`: a row is `'report'` once a VIP
/// report names the character (`SetupCharacterStep.vue` picks `"report"` vs
/// `"manual"`), and neither a later manual pick nor a later report import
/// can move it back (see the `ON CONFLICT` CASE). Consumers treat `'report'`
/// as "a real export exists"; `'manual'` means typed-in by hand.
#[tauri::command]
pub fn save_user_character(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    source: String,
) -> Result<(), String> {
    let character_name = character_name.trim().to_string();
    let server_name = server_name.trim().to_string();
    // The schema only CHECKs `source`, not names — blank names would
    // otherwise insert empty-string rows and pollute identity lookups.
    // Reject them (and off-schema sources) here with the column named.
    if character_name.is_empty() {
        return Err("character_name must not be empty".to_string());
    }
    if server_name.is_empty() {
        return Err("server_name must not be empty".to_string());
    }
    if !["report", "manual", "login"].contains(&source.as_str()) {
        return Err("source must be one of 'report', 'manual', 'login'".to_string());
    }
    let mut conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin save user character transaction: {e}"))?;

    tx.execute(
        "INSERT INTO user_characters (character_name, server_name, source)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(character_name, server_name) DO UPDATE SET
            source = CASE
                WHEN excluded.source = 'report' THEN 'report'
                WHEN user_characters.source = 'report' THEN 'report'
                ELSE excluded.source
            END,
            updated_at = CURRENT_TIMESTAMP",
        rusqlite::params![character_name, server_name, source],
    )
    .map_err(|e| format!("Failed to save user character: {e}"))?;
    reconcile_planner_character(&tx, &character_name, None)
        .map_err(|e| format!("Failed to reconcile character identity: {e}"))?;
    tx.commit()
        .map_err(|e| format!("Failed to commit save user character: {e}"))?;

    Ok(())
}

#[tauri::command]
pub fn get_user_characters(db: State<'_, DbPool>) -> Result<Vec<UserCharacter>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT id, character_name, server_name, source, is_active,
                latest_report_time, last_login_time
         FROM user_characters
         ORDER BY is_active DESC, updated_at DESC",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let rows = stmt
        .query_map([], |row| {
            Ok(UserCharacter {
                id: row.get(0)?,
                character_name: row.get(1)?,
                server_name: row.get(2)?,
                source: row.get(3)?,
                is_active: row.get(4)?,
                latest_report_time: row.get(5)?,
                last_login_time: row.get(6)?,
            })
        })
        .map_err(|e| format!("Query failed: {e}"))?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read results: {e}"))
}

#[tauri::command]
pub fn set_active_character(
    db: State<'_, DbPool>,
    settings_manager: State<'_, Arc<SettingsManager>>,
    character_name: String,
    server_name: String,
) -> Result<AppSettings, String> {
    {
        let mut conn = db
            .get_write()
            .map_err(|e| format!("Database connection error: {e}"))?;

        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| format!("Failed to begin transaction: {e}"))?;

        // Existence gate first: the clear-all below is destructive, so a typo'd
        // name must fail with the flags untouched rather than deactivating
        // every character and committing a no-op SET.
        let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM user_characters WHERE character_name = ?1 AND server_name = ?2)",
            rusqlite::params![character_name, server_name],
            |row| row.get(0),
        )
        .map_err(|e| format!("Failed to look up character: {e}"))?;
        if !exists {
            drop(tx); // rollback: no rows touched yet, but be explicit
            return Err(format!(
                "Unknown character: {character_name} on {server_name}"
            ));
        }

        // Clear all active flags
        tx.execute("UPDATE user_characters SET is_active = 0", [])
            .map_err(|e| format!("Failed to clear active flags: {e}"))?;

        // Set the selected character as active. `exists` was just verified, so
        // rows == 1 is expected; treat anything else as a race and roll back
        // rather than committing a flag-less state or writing settings.
        let rows = tx
            .execute(
                "UPDATE user_characters SET is_active = 1, updated_at = CURRENT_TIMESTAMP
         WHERE character_name = ?1 AND server_name = ?2",
                rusqlite::params![character_name, server_name],
            )
            .map_err(|e| format!("Failed to set active character: {e}"))?;
        if rows != 1 {
            drop(tx); // rollback
            return Err(format!(
                "Failed to set active character: {character_name} on {server_name} (updated {rows} rows)"
            ));
        }

        tx.commit()
            .map_err(|e| format!("Failed to commit transaction: {e}"))?;
    } // release the DB writer before any settings disk write

    // Update settings only after a committed, verified activation, under the
    // same lock as every other settings writer so a stale snapshot cannot
    // revert another writer's committed identity.
    let updated = settings_manager
        .update_with(None, move |settings| {
            if settings.active_character_name.as_deref() == Some(character_name.as_str())
                && settings.active_server_name.as_deref() == Some(server_name.as_str())
            {
                return false;
            }
            settings.active_character_name = Some(character_name);
            settings.active_server_name = Some(server_name);
            true
        })
        .map_err(|e| {
            format!("[settings-follow] DB activation committed but settings update failed: {e}")
        })?;

    Ok(updated)
}

#[tauri::command]
pub fn complete_setup(
    settings_manager: State<'_, Arc<SettingsManager>>,
) -> Result<AppSettings, String> {
    settings_manager.update_with(None, |settings| {
        if settings.setup_completed {
            return false; // nothing changed — don't bump revision or stale-reject peers
        }
        settings.setup_completed = true;
        true
    })
}

/// Character-scoped tables for the delete/rename lifecycle ops. Every
/// (character_name, server_name) table: delete enumerates these with DELETE,
/// rename with UPDATE to the new identity. Keep both lists in sync with
/// `db/migrations.rs` (`game_state_weather`/`moon` are world singletons and
/// intentionally absent).
const GAME_STATE_TABLES: &[&str] = &[
    "game_state_active_skills",
    "game_state_area",
    "game_state_attributes",
    "game_state_books",
    "game_state_combat",
    "game_state_currencies",
    "game_state_directed_goals",
    "game_state_effects",
    "game_state_equipment",
    "game_state_favor",
    "game_state_gift_log",
    "game_state_guild",
    "game_state_inventory",
    "game_state_mount",
    "game_state_npc_vendor",
    "game_state_recipes",
    "game_state_session",
    "game_state_skills",
    "game_state_storage",
    "game_state_strings",
    "game_state_teleportation",
];

const SCOPED_TABLES: &[&str] = &[
    "open_multihit_nodes",
    "character_deaths",
    "character_item_snapshots",
    "character_report_stats",
    "character_resuscitations",
    "corpse_extracts",
    "council_events",
    "currency_estimate",
    "currency_quantity_history",
    "enemy_kills",
    "favor_events",
    "garden_almanac",
    "harvest_almanac",
    "hoplology_studies",
    "item_transactions",
    "item_quantity_history",
    "item_quantity_history_snapshots",
    "milking_timers",
    "player_messages",
    "player_milking_log",
    "player_pooping_log",
    "recipe_items_hidden",
    "quest_accepts",
    "quest_completions",
    "survey_uses",
    "survey_sessions",
    "tracked_skills",
    "user_timers",
    "words_of_power",
    "chat_xp_awards",
];

/// Snapshot parent tables moved by rename after the scoped loops (children
/// keyed by snapshot id follow their parents). `character_item_snapshots`
/// also appears in `SCOPED_TABLES` above; both sites share this const so
/// the retained-rows guard and the UPDATE loop can never drift apart.
const SNAPSHOT_PARENT_TABLES: &[&str] = &["character_snapshots", "character_item_snapshots"];

/// Delete a character and all their character-scoped data.
///
/// Deletes every row keyed by `(character_name, server_name)` — all
/// `game_state_*` tables, every log/almanac/tracker table scoped to a
/// character, the snapshot families (via their parent rows), and the
/// `user_characters` record itself. See the inline table lists for the exact
/// coverage, verified against `db/migrations.rs`.
///
/// Deliberately NOT deleted (not character-scoped):
/// - `game_state_weather`, `game_state_moon` — world-state singletons.
/// - `arena_bets`, `arena_matches` — no character columns.
/// - `stall_events` — keyed by `owner` (a stall label, not a character).
/// - `sales_history`, `event_log`, `chat_messages`, `hoplology_studies_new`
///   (legacy duplicate), `milking_timers_new`/`player_milking_log_new`
///   (migration temporaries), snapshot-child tables (deleted via parents).
/// - `character` (not `character_name`) in `brewing_discoveries` — that
///   column's shape is unverified, so it is left alone rather than guessed.
#[tauri::command]
pub fn delete_character(
    db: State<'_, DbPool>,
    settings_manager: State<'_, Arc<SettingsManager>>,
    character_name: String,
    server_name: String,
) -> Result<AppSettings, String> {
    {
        let mut conn = db
            .get_write()
            .map_err(|e| format!("Database connection error: {e}"))?;
        delete_character_on_write_conn(&mut conn, &character_name, &server_name)?;
    } // release the DB writer before the settings disk write

    // If the deleted character was the active one, clear it from settings.
    // update_with takes a fresh snapshot under the write lock; a stale get()
    // here could resurrect an identity installed by a concurrent writer.
    let deleted_character = character_name.clone();
    let deleted_server = server_name.clone();
    let updated = settings_manager
        .update_with(None, move |settings| {
            if settings.active_character_name.as_deref() == Some(&deleted_character)
                && settings.active_server_name.as_deref() == Some(&deleted_server)
            {
                settings.active_character_name = None;
                settings.active_server_name = None;
                true
            } else {
                false
            }
        })
        .map_err(|e| {
            format!("[settings-follow] DB delete committed but settings cleanup failed: {e}")
        })?;

    eprintln!("[setup] Deleted character {character_name} on {server_name}");
    Ok(updated)
}

/// Transaction body of [`delete_character`], split out so tests can run it
/// against a plain `rusqlite::Connection` without a Tauri `State` wrapper.
fn delete_character_on_write_conn(
    conn: &mut rusqlite::Connection,
    character_name: &str,
    server_name: &str,
) -> Result<(), String> {
    let conn = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;

    // Group 1: game_state_* tables with a (character_name, server_name) scope.
    // Shared const above; verified against db/migrations.rs.
    for table in GAME_STATE_TABLES {
        conn.execute(
            &format!("DELETE FROM {table} WHERE character_name = ?1 AND server_name = ?2"),
            rusqlite::params![character_name, server_name],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
    }

    // Group 2: other (character_name, server_name)-scoped tables. Shared
    // const above; enemy_kills/corpse_extracts use nullable character
    // columns but still carry the character scope, so the same predicate
    // applies.
    //
    // FK-safe order: open_multihit_nodes references survey_uses (CASCADE),
    // so it goes first; survey_uses (SET NULL to survey_sessions) goes
    // before survey_sessions. The const keeps that order; do not sort it.
    for table in SCOPED_TABLES {
        conn.execute(
            &format!("DELETE FROM {table} WHERE character_name = ?1 AND server_name = ?2"),
            rusqlite::params![character_name, server_name],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
    }
    // Remembered gear is keyed by canonical identity. A real server row clears
    // its requested-server canonical key. The literal `Unknown` fallback row
    // never owns a sibling's real-server canonical key; clear both the
    // resolved canonical key and the deterministic fallback key only when this
    // delete removes the name's last identity source across BOTH
    // user_characters and snapshot rows. Snapshot-only servers are live
    // identities too: counting only user_characters would resolve canonical to
    // a remaining snapshot server and wipe its remembered gear.
    let other_identity_sources: i64 = conn
        .query_row(
            "SELECT
                (SELECT COUNT(*) FROM user_characters
                 WHERE character_name = ?1
                   AND TRIM(COALESCE(server_name, ''), ' ' || char(9) || char(10) || char(13) || char(11) || char(12)) <> TRIM(?2, ' ' || char(9) || char(10) || char(13) || char(11) || char(12)))
              + (SELECT COUNT(*) FROM character_item_snapshots
                 WHERE character_name = ?1
                   AND TRIM(COALESCE(server_name, ''), ' ' || char(9) || char(10) || char(13) || char(11) || char(12)) <> TRIM(?2, ' ' || char(9) || char(10) || char(13) || char(11) || char(12)))",
            rusqlite::params![character_name, server_name],
            |row| row.get(0),
        )
        .map_err(|e| format!("Query error: {e}"))?;
    if let Some(real_server) = real_server_name(server_name) {
        let identity =
            CanonicalCharacterIdentity::resolve(&*conn, character_name, Some(real_server))
                .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
        conn.execute(
            "DELETE FROM build_remembered_gear WHERE character_id = ?1",
            rusqlite::params![identity.character_id],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
    }
    if other_identity_sources == 0 {
        let canonical = CanonicalCharacterIdentity::resolve(&*conn, character_name, None)
            .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
        let fallback = CanonicalCharacterIdentity::fallback(character_name);
        for character_id in [canonical.character_id, fallback.character_id] {
            conn.execute(
                "DELETE FROM build_remembered_gear WHERE character_id = ?1",
                rusqlite::params![character_id],
            )
            .map_err(|e| format!("Delete failed: {e}"))?;
        }
    }

    // Group 3: child rows deleted via their parent ids (FK order: children
    // before parents). character_snapshots children all CASCADE, but explicit
    // deletes keep the cascade working even where FKs are off, matching the
    // previous behavior. survey_uses → survey_sessions is SET NULL, and
    // open_multihit_nodes was already cleared by scope above, so deleting
    // survey_sessions after survey_uses is safe either way.
    // Delete character snapshots and their child data
    let snapshot_ids: Vec<i64> =
        {
            let mut stmt = conn.prepare(
            "SELECT id FROM character_snapshots WHERE character_name = ?1 AND server_name = ?2"
        ).map_err(|e| format!("Query error: {e}"))?;
            let ids: Vec<i64> = stmt
                .query_map(rusqlite::params![character_name, server_name], |row| {
                    row.get(0)
                })
                .map_err(|e| format!("Query error: {e}"))?
                .flatten()
                .collect();
            ids
        };

    for sid in &snapshot_ids {
        conn.execute(
            "DELETE FROM character_skill_levels WHERE snapshot_id = ?1",
            rusqlite::params![sid],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
        conn.execute(
            "DELETE FROM character_npc_favor WHERE snapshot_id = ?1",
            rusqlite::params![sid],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
        conn.execute(
            "DELETE FROM character_recipe_completions WHERE snapshot_id = ?1",
            rusqlite::params![sid],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
        conn.execute(
            "DELETE FROM character_stats WHERE snapshot_id = ?1",
            rusqlite::params![sid],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
        conn.execute(
            "DELETE FROM character_currencies WHERE snapshot_id = ?1",
            rusqlite::params![sid],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
        conn.execute(
            "DELETE FROM character_active_quests WHERE snapshot_id = ?1",
            rusqlite::params![sid],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
        conn.execute(
            "DELETE FROM snapshot_skill_abilities WHERE snapshot_id = ?1",
            rusqlite::params![sid],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
    }
    conn.execute(
        "DELETE FROM character_snapshots WHERE character_name = ?1 AND server_name = ?2",
        rusqlite::params![character_name, server_name],
    )
    .map_err(|e| format!("Delete failed: {e}"))?;

    // character_item_snapshots children (character_snapshot_items).
    let item_snapshot_ids: Vec<i64> = {
        let mut stmt = conn
            .prepare(
                "SELECT id FROM character_item_snapshots WHERE character_name = ?1 AND server_name = ?2",
            )
            .map_err(|e| format!("Query error: {e}"))?;
        let rows = stmt
            .query_map(rusqlite::params![character_name, server_name], |row| {
                row.get(0)
            })
            .map_err(|e| format!("Query error: {e}"))?;
        rows.flatten().collect()
    };
    for sid in &item_snapshot_ids {
        conn.execute(
            "DELETE FROM character_snapshot_items WHERE item_snapshot_id = ?1",
            rusqlite::params![sid],
        )
        .map_err(|e| format!("Delete failed: {e}"))?;
    }
    // Already deleted by scope in Group 2; kept as a no-op-safe second pass
    // so the parent rows are gone even if the scoped delete above is edited.
    conn.execute(
        "DELETE FROM character_item_snapshots WHERE character_name = ?1 AND server_name = ?2",
        rusqlite::params![character_name, server_name],
    )
    .map_err(|e| format!("Delete failed: {e}"))?;

    // character_deaths children (death_damage_sources): deleted by parent id
    // before the parents were removed in Group 2... except Group 2 already
    // removed the parents. Re-resolve: the child table CASCADES on FK, and
    // FKs are enforced on the pool, so orphans cannot survive.
    // Belt-and-braces: delete any child rows whose parent id no longer
    // exists. (The enemy_kill_loot arm died with the table in v99 — join
    // keys (character, server) move with item_transactions in SCOPED_TABLES.)
    conn.execute(
        "DELETE FROM death_damage_sources WHERE death_id NOT IN (SELECT id FROM character_deaths)",
        [],
    )
    .map_err(|e| format!("Delete failed: {e}"))?;

    // Delete the user_characters record
    conn.execute(
        "DELETE FROM user_characters WHERE character_name = ?1 AND server_name = ?2",
        rusqlite::params![character_name, server_name],
    )
    .map_err(|e| format!("Delete failed: {e}"))?;

    conn.commit()
        .map_err(|e| format!("Failed to commit transaction: {e}"))?;
    Ok(())
}

/// Rename (or server-move) a character, carrying all character-scoped history
/// with it.
///
/// UPDATEs the same table lists delete enumerates (`GAME_STATE_TABLES` +
/// `SCOPED_TABLES`) plus the parent rows whose children CASCADE or are
/// re-resolved by id (`character_snapshots`, `character_item_snapshots` —
/// the surviving survey/death/kill children follow their parents, which are
/// renamed in place). Name-only owner rows (`stall_events.owner`,
/// `stall_inventory_baseline.owner`, `brewing_discoveries.character`) move on
/// a name change (a server-only move leaves them — owner has no server
/// column). Build-planner presets follow via their `Name@Server`
/// `character_id` key. Not covered, same as delete: unscoped singletons
/// and tables (`game_state_weather`/`moon`, `arena_*`).
///
/// Fails when the source identity has no `user_characters` row or the target
/// identity already exists (UNIQUE guard against merging two histories).
/// When the renamed character is active, settings follow the new identity.
#[tauri::command]
pub fn rename_character(
    db: State<'_, DbPool>,
    settings_manager: State<'_, Arc<SettingsManager>>,
    character_name: String,
    server_name: String,
    new_character_name: String,
    new_server_name: String,
) -> Result<AppSettings, String> {
    let new_character_name = new_character_name.trim().to_string();
    let new_server_name = new_server_name.trim().to_string();
    if new_character_name.is_empty() || new_server_name.is_empty() {
        return Err("new character and server names must be non-empty".to_string());
    }
    if new_character_name == character_name && new_server_name == server_name {
        return Ok(settings_manager.get());
    }

    {
        let mut conn = db
            .get_write()
            .map_err(|e| format!("Database connection error: {e}"))?;
        rename_character_on_write_conn(
            &mut conn,
            &character_name,
            &server_name,
            &new_character_name,
            &new_server_name,
        )?;
    } // release the DB writer before the settings disk write

    // Active identity follows the rename. The DB tx already committed, so a
    // settings-write failure can't roll anything back — return a marked error
    // instead of Ok into a stale persisted identity. update_with reads a fresh
    // snapshot under the lock instead of reverting a concurrent writer.
    let old_character_for_settings = character_name.clone();
    let old_server_for_settings = server_name.clone();
    let new_character_for_settings = new_character_name.clone();
    let new_server_for_settings = new_server_name.clone();
    let updated = settings_manager
        .update_with(None, move |settings| {
            if settings.active_character_name.as_deref() == Some(&old_character_for_settings)
                && settings.active_server_name.as_deref() == Some(&old_server_for_settings)
            {
                settings.active_character_name = Some(new_character_for_settings);
                settings.active_server_name = Some(new_server_for_settings);
                true
            } else {
                false
            }
        })
        .map_err(|e| {
            format!("[settings-follow] DB rename committed but settings follow failed: {e}")
        })?;

    eprintln!(
        "[setup] Renamed character {character_name} on {server_name} to {new_character_name} on {new_server_name}"
    );
    Ok(updated)
}

/// Transaction body of [`rename_character`], split out so tests can run it
/// against a plain `rusqlite::Connection` without a Tauri `State` wrapper.
fn rename_character_on_write_conn(
    conn: &mut rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    new_character_name: &str,
    new_server_name: &str,
) -> Result<(), String> {
    // Target must be free (UNIQUE guard against merging two histories) and
    // the source must exist — both read before the write tx opens.
    let source_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM user_characters WHERE character_name = ?1 AND server_name = ?2",
            rusqlite::params![character_name, server_name],
            |row| row.get(0),
        )
        .map_err(|e| format!("Query failed: {e}"))?;
    if source_rows == 0 {
        return Err(format!(
            "no character {character_name} on {server_name} to rename"
        ));
    }
    let target_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM user_characters WHERE character_name = ?1 AND server_name = ?2",
            rusqlite::params![new_character_name, new_server_name],
            |row| row.get(0),
        )
        .map_err(|e| format!("Query failed: {e}"))?;
    if target_rows > 0 {
        return Err(format!(
            "{new_character_name} on {new_server_name} already exists — delete it first or pick a different name"
        ));
    }

    let conn = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;

    // Resolve the source identity before any UPDATE moves user_characters or
    // snapshots: a sole literal-Unknown row resolves to the fallback before
    // the rename and would otherwise resolve to its new destination after.
    let name_changed = new_character_name != character_name;
    let old_real = real_server_name(server_name);
    let new_real = real_server_name(new_server_name);
    let old_fallback = CanonicalCharacterIdentity::fallback(character_name);
    let new_fallback = CanonicalCharacterIdentity::fallback(new_character_name);
    let old_identity = CanonicalCharacterIdentity::resolve(&*conn, character_name, old_real)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;

    // Retained-rows guard: the pre-tx probe above only sees user_characters,
    // but an adopted identity (game_state/snapshot rows without a
    // user_characters row — the hidden-id setter legitimizes those) must
    // also refuse: moving source rows onto it would merge two histories.
    // Covers every table the UPDATE loops below move; this tx rolls back on
    // any Err. Check BEFORE the loops move anything.
    for table in GAME_STATE_TABLES
        .iter()
        .chain(SCOPED_TABLES.iter())
        .chain(SNAPSHOT_PARENT_TABLES.iter())
    {
        let retained: i64 = conn
            .query_row(
                &format!(
                    "SELECT COUNT(*) FROM {table} WHERE character_name = ?1 AND server_name = ?2"
                ),
                rusqlite::params![new_character_name, new_server_name],
                |row| row.get(0),
            )
            .map_err(|e| format!("Query failed: {e}"))?;
        if retained > 0 {
            return Err(format!(
                "cannot rename: {table} still holds rows under {new_character_name}@{new_server_name}"
            ));
        }
    }

    for table in GAME_STATE_TABLES {
        conn.execute(
            &format!(
                "UPDATE {table} SET character_name = ?1, server_name = ?2 WHERE character_name = ?3 AND server_name = ?4"
            ),
            rusqlite::params![
                new_character_name,
                new_server_name,
                character_name,
                server_name
            ],
        )
        .map_err(|e| format!("Rename failed: {e}"))?;
    }
    for table in SCOPED_TABLES {
        conn.execute(
            &format!(
                "UPDATE {table} SET character_name = ?1, server_name = ?2 WHERE character_name = ?3 AND server_name = ?4"
            ),
            rusqlite::params![
                new_character_name,
                new_server_name,
                character_name,
                server_name
            ],
        )
        .map_err(|e| format!("Rename failed: {e}"))?;
    }
    // Parent rows: children keyed by snapshot/item-snapshot id follow
    // automatically; survey/death/kill children follow their renamed parents.
    for table in SNAPSHOT_PARENT_TABLES {
        conn.execute(
            &format!(
                "UPDATE {table} SET character_name = ?1, server_name = ?2 WHERE character_name = ?3 AND server_name = ?4"
            ),
            rusqlite::params![
                new_character_name,
                new_server_name,
                character_name,
                server_name
            ],
        )
        .map_err(|e| format!("Rename failed: {e}"))?;
    }
    conn.execute(
        "UPDATE user_characters SET character_name = ?1, server_name = ?2 WHERE character_name = ?3 AND server_name = ?4",
        rusqlite::params![
            new_character_name,
            new_server_name,
            character_name,
            server_name
        ],
    )
    .map_err(|e| format!("Rename failed: {e}"))?;
    // Owner/name-scoped rows (no server column): the stall owner label and
    // the brewing `character` column are character-name-only, so only a
    // name change moves them — a server-only move leaves them in place.
    // Covered so the Stall Tracker (owner = active character) and brewing
    // discoveries follow the rename instead of orphaning under the old name.
    // Ambiguity guard: `user_characters` is (name, server)-keyed, so the
    // same name can exist on another server. The UPDATEs below match on the
    // bare name — refuse loudly when another row uses the old name or
    // already uses the new name on another server (moving would merge two
    // characters' owner rows into one label, un-undoable inside the tx; a
    // different destination cannot fix a shared old name, so a silent
    // partial move is worse than an error). The Err returns through the
    // open tx, which drops without committing — nothing moves.
    let name_shared: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM user_characters WHERE character_name = ?1 OR (character_name = ?2 AND server_name <> ?3)",
            rusqlite::params![character_name, new_character_name, new_server_name],
            |row| row.get(0),
        )
        .map_err(|e| format!("Query failed: {e}"))?;
    if new_character_name != character_name && name_shared > 0 {
        return Err(
            "cannot rename: stall and brewing history is ambiguous across servers under this name"
                .to_string(),
        );
    }
    // Retained-history guard: delete deliberately leaves name-only owner
    // rows behind (owner is a stall label, not a character), so a deleted
    // character's stall/brewing rows can outlive its `user_characters` row.
    // Renaming into such a name would merge two characters' histories under
    // one label. Refuse while the tx is open — nothing commits.
    if new_character_name != character_name {
        for (table, column) in [
            ("stall_events", "owner"),
            ("stall_inventory_baseline", "owner"),
            ("brewing_discoveries", "character"),
        ] {
            let retained: i64 = conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1"),
                    rusqlite::params![new_character_name],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Query failed: {e}"))?;
            if retained > 0 {
                return Err(format!(
                    "cannot rename: {table} still holds history under {new_character_name} (delete leaves owner rows behind)"
                ));
            }
        }
    }
    if new_character_name != character_name {
        for (table, column) in [
            ("stall_events", "owner"),
            ("stall_inventory_baseline", "owner"),
            ("brewing_discoveries", "character"),
        ] {
            conn.execute(
                &format!("UPDATE {table} SET {column} = ?1 WHERE {column} = ?2"),
                rusqlite::params![new_character_name, character_name],
            )
            .map_err(|e| format!("Rename failed: {e}"))?;
        }
    }
    // Retained-preset guard: delete leaves `build_presets` behind (it only
    // clears (character_name, server_name)-scoped rows, and presets are
    // keyed by the opaque `Name@Server` string), so a deleted character's
    // presets can outlive its `user_characters` row. Merging the renamed
    // presets into a destination key that already holds presets would mix
    // two characters' builds under one label. Refuse while the tx is open —
    // nothing commits. Unchanged-key early-returns never reach here.
    let new_identity = CanonicalCharacterIdentity::resolve(&*conn, new_character_name, new_real)
        .map_err(|e| format!("Failed to resolve character identity: {e}"))?;
    let old_canonical = old_identity.character_id;
    let new_canonical = new_identity.character_id;
    if new_real.is_none() && new_canonical != new_fallback.character_id {
        return Err(format!(
            "cannot rename: destination {new_character_name} resolves to {new_canonical}, not the literal Unknown fallback"
        ));
    }
    let mut guard_keys: Vec<&str> = vec![new_canonical.as_str()];
    if name_changed && !guard_keys.contains(&new_fallback.character_id.as_str()) {
        guard_keys.push(new_fallback.character_id.as_str());
    }
    for key in &guard_keys {
        let retained_presets: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![key],
                |row| row.get(0),
            )
            .map_err(|e| format!("Query failed: {e}"))?;
        if retained_presets > 0 {
            return Err(format!(
                "cannot rename: build_presets still holds history under {key} (delete leaves presets behind)"
            ));
        }
    }
    for key in &guard_keys {
        let retained_gear: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM build_remembered_gear WHERE character_id = ?1",
                rusqlite::params![key],
                |row| row.get(0),
            )
            .map_err(|e| format!("Query failed: {e}"))?;
        if retained_gear > 0 {
            return Err(format!(
                "cannot rename: build_remembered_gear still holds history under {key}"
            ));
        }
    }

    // Build-planner presets/remembered gear: keyed by the canonical resolved
    // identity, stored opaquely backend-side. A real-server source moves its
    // canonical exact key. A literal Unknown source only owns the shared
    // Name@Unknown fallback when resolution actually selects it; if a sibling
    // or snapshot resolves a real server, the literal Unknown row does not
    // move that server's planner data. Server-only moves leave the shared
    // alias in place. Destination guards above cover requested, canonical and
    // (on name changes) fallback keys, so a single explicit source move cannot
    // collide with retained destination remembered rows; plain UPDATE keeps
    // any unexpected conflict visible instead of silently replacing a row.
    let source_key = if old_real.is_some() {
        Some(old_canonical.as_str())
    } else if old_identity.source == CharacterIdentitySource::UnknownFallback
        && old_canonical == old_fallback.character_id
    {
        Some(old_fallback.character_id.as_str())
    } else {
        None
    };
    if let Some(from) = source_key {
        let to = new_canonical.as_str();
        if from != to {
            conn.execute(
                "UPDATE build_presets SET character_id = ?1 WHERE character_id = ?2",
                rusqlite::params![to, from],
            )
            .map_err(|e| format!("Rename failed: {e}"))?;
            conn.execute(
                "UPDATE build_remembered_gear SET character_id = ?1 WHERE character_id = ?2",
                rusqlite::params![to, from],
            )
            .map_err(|e| format!("Rename failed: {e}"))?;
        }
    }

    conn.commit()
        .map_err(|e| format!("Failed to commit transaction: {e}"))?;
    Ok(())
}

/// Find the latest Character_*.json report file for a given character in the Reports folder
/// and import it if not already in the database.
/// When `server_name` is provided, only reports for that server are considered.
#[tauri::command]
pub fn import_latest_report_for_character<R: tauri::Runtime>(
    db: State<'_, DbPool>,
    cdn: State<'_, GameDataState>,
    app: AppHandle<R>,
    settings_manager: State<'_, Arc<SettingsManager>>,
    character_name: String,
    server_name: Option<String>,
) -> Result<Option<crate::db::character_commands::ImportResult>, String> {
    let character_name = character_name.trim().to_string();
    let server_name = server_name.map(|s| s.trim().to_string());
    let settings = settings_manager.get();
    let game_data_path = &settings.game_data_path;
    if game_data_path.is_empty() {
        return Err("Game data path not configured".into());
    }

    let reports_dir = Path::new(game_data_path).join("Reports");
    if !reports_dir.is_dir() {
        return Ok(None);
    }

    let entries = std::fs::read_dir(&reports_dir)
        .map_err(|e| format!("Failed to read Reports directory: {e}"))?;

    // Find all Character_*.json files for this character, pick the one with latest timestamp
    let mut best_file: Option<(String, std::path::PathBuf)> = None; // (timestamp, path)

    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !file_name.starts_with("Character_") || !file_name.ends_with(".json") {
            continue;
        }

        let file_path = entry.path();
        let contents = match std::fs::read_to_string(&file_path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        let header: ReportHeader = match serde_json::from_str(&contents) {
            Ok(h) => h,
            Err(_) => continue,
        };

        if header.report.as_deref() != Some("CharacterSheet") {
            continue;
        }

        let header_character = header.character.trim();
        let header_server = header.server_name.trim();
        if is_placeholder_report(header_character, header.race.as_deref()) {
            continue;
        }

        if header_character != character_name {
            continue;
        }

        // Filter by server when specified
        if let Some(ref wanted_server) = server_name
            && header_server != wanted_server
        {
            continue;
        }

        if let Some(ts) = &header.timestamp
            && best_file
                .as_ref()
                .is_none_or(|(existing_ts, _)| ts > existing_ts)
        {
            best_file = Some((ts.clone(), file_path));
        }
    }

    let Some((_, file_path)) = best_file else {
        return Ok(None);
    };

    let file_path_str = file_path.to_string_lossy().to_string();
    import_latest_with_app(&db, &cdn, &app, &file_path_str, &character_name)
}

/// Import the latest Character_*.json report for every character on a given server.
/// Scans the Reports directory once, groups by character, and imports each.
/// Skips duplicates (already-imported snapshots). Returns the count of new imports.
#[tauri::command]
pub fn import_reports_for_server<R: tauri::Runtime>(
    db: State<'_, DbPool>,
    cdn: State<'_, GameDataState>,
    app: AppHandle<R>,
    settings_manager: State<'_, Arc<SettingsManager>>,
    server_name: String,
) -> Result<u32, String> {
    import_reports_for_server_with_app(&db, &cdn, &app, &settings_manager, &server_name)
}

/// Runtime-generic body of the account-wide command so a mock app can drive
/// the real import loop and its duplicate suppression in tests.
pub(crate) fn import_reports_for_server_with_app<R: tauri::Runtime>(
    db: &DbPool,
    cdn: &GameDataState,
    app: &AppHandle<R>,
    settings_manager: &Arc<SettingsManager>,
    server_name: &str,
) -> Result<u32, String>
where
    AppHandle<R>: Emitter<R>,
{
    let server_name = server_name.trim();
    let settings = settings_manager.get();
    let game_data_path = &settings.game_data_path;
    if game_data_path.is_empty() {
        return Err("Game data path not configured".into());
    }

    let reports_dir = Path::new(game_data_path).join("Reports");
    if !reports_dir.is_dir() {
        return Ok(0);
    }

    let entries = std::fs::read_dir(&reports_dir)
        .map_err(|e| format!("Failed to read Reports directory: {e}"))?;

    // Scan all Character_*.json files for this server, keep the latest per character
    let mut best_per_character: std::collections::HashMap<String, (String, std::path::PathBuf)> =
        std::collections::HashMap::new();

    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !file_name.starts_with("Character_") || !file_name.ends_with(".json") {
            continue;
        }

        let file_path = entry.path();
        let contents = match std::fs::read_to_string(&file_path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        let header: ReportHeader = match serde_json::from_str(&contents) {
            Ok(h) => h,
            Err(_) => continue,
        };
        if header.report.as_deref() != Some("CharacterSheet") {
            continue;
        }

        let header_character = header.character.trim();
        if is_placeholder_report(header_character, header.race.as_deref()) {
            continue;
        }

        if header.server_name.trim() != server_name {
            continue;
        }

        if let Some(ts) = &header.timestamp {
            let is_newer = best_per_character
                .get(header_character)
                .is_none_or(|(existing_ts, _)| ts > existing_ts);
            if is_newer {
                best_per_character.insert(header_character.to_string(), (ts.clone(), file_path));
            }
        }
    }

    // Import each character's latest report
    let mut imported = 0u32;
    for (character, (_, file_path)) in &best_per_character {
        let file_path_str = file_path.to_string_lossy().to_string();
        match crate::db::character_commands::import_character_report_internal(
            db,
            &file_path_str,
            cdn,
        ) {
            Ok(result) if !result.was_duplicate => {
                startup_log!(
                    "Imported account character report: {} on {}",
                    character,
                    server_name
                );
                imported += 1;
            }
            Ok(_) => {} // duplicate, skip
            Err(e) => {
                startup_log!(
                    "Failed to import report for {} on {}: {e}",
                    character,
                    server_name
                );
            }
        }
    }

    if imported > 0 {
        startup_log!(
            "Account-wide import: {} new report(s) for {}",
            imported,
            server_name
        );
    }
    emit_skills_if_any(app, imported);

    Ok(imported)
}

/// Find the latest *_items_*.json inventory report file for a given character
/// in the Reports folder and import it if not already in the database.
/// When `server_name` is provided, only reports for that server are considered.
#[tauri::command]
pub fn import_latest_inventory_for_character<R: tauri::Runtime>(
    db: State<'_, DbPool>,
    settings_manager: State<'_, Arc<SettingsManager>>,
    app: AppHandle<R>,
    character_name: String,
    server_name: Option<String>,
) -> Result<Option<crate::db::inventory_commands::InventoryImportResult>, String>
where
    AppHandle<R>: Emitter<R>,
{
    let character_name = character_name.trim().to_string();
    let server_name = server_name.map(|s| s.trim().to_string());
    let settings = settings_manager.get();
    let game_data_path = &settings.game_data_path;
    if game_data_path.is_empty() {
        return Err("Game data path not configured".into());
    }

    let reports_dir = Path::new(game_data_path).join("Reports");
    if !reports_dir.is_dir() {
        return Ok(None);
    }

    let entries = std::fs::read_dir(&reports_dir)
        .map_err(|e| format!("Failed to read Reports directory: {e}"))?;

    // Find all *_items_*.json files for this character, pick latest timestamp
    let mut best_file: Option<(String, std::path::PathBuf)> = None;

    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !file_name.ends_with(".json") || !file_name.contains("_items_") {
            continue;
        }

        let file_path = entry.path();
        let contents = match std::fs::read_to_string(&file_path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        let header: ReportHeader = match serde_json::from_str(&contents) {
            Ok(h) => h,
            Err(_) => continue,
        };

        if header.report.as_deref() != Some("Storage") {
            continue;
        }

        // The game's extra-report bug: "???" name, empty name, or race
        // "error" — never a legitimate character, skip unconditionally.
        let header_character = header.character.trim();
        let header_server = header.server_name.trim();
        if is_placeholder_report(header_character, header.race.as_deref()) {
            continue;
        }

        if header_character != character_name {
            continue;
        }

        // Filter by server when specified
        if let Some(ref wanted_server) = server_name
            && header_server != wanted_server
        {
            continue;
        }

        if let Some(ts) = &header.timestamp
            && best_file
                .as_ref()
                .is_none_or(|(existing_ts, _)| ts > existing_ts)
        {
            best_file = Some((ts.clone(), file_path));
        }
    }

    let Some((_, file_path)) = best_file else {
        return Ok(None);
    };

    let file_path_str = file_path.to_string_lossy().to_string();
    let (result, history_written) =
        crate::db::inventory_commands::import_inventory_report_internal_with_history(
            &db,
            &file_path_str,
        )?;
    if history_written {
        app.emit("game-state-updated", vec!["item_quantity_history"])
            .ok();
    }

    if result.was_duplicate {
        return Ok(None);
    }

    startup_log!(
        "Imported inventory report for {} ({} items)",
        character_name,
        result.items_imported
    );
    Ok(Some(result))
}

/// Import the latest *_items_*.json (Storage) inventory report for every
/// character on a given server. Companion to `import_reports_for_server`, this
/// backfills inventory snapshots for characters the user hasn't recently loaded
/// so the cross-character storage search has data for all of them. Skips
/// duplicates. Returns the count of new imports.
#[tauri::command]
pub fn import_all_inventory_for_server<R: tauri::Runtime>(
    db: State<'_, DbPool>,
    settings_manager: State<'_, Arc<SettingsManager>>,
    app: AppHandle<R>,
    server_name: String,
) -> Result<u32, String>
where
    AppHandle<R>: Emitter<R>,
{
    let server_name = server_name.trim();
    let settings = settings_manager.get();
    let game_data_path = &settings.game_data_path;
    if game_data_path.is_empty() {
        return Err("Game data path not configured".into());
    }

    let reports_dir = Path::new(game_data_path).join("Reports");
    if !reports_dir.is_dir() {
        return Ok(0);
    }

    let entries = std::fs::read_dir(&reports_dir)
        .map_err(|e| format!("Failed to read Reports directory: {e}"))?;

    // Scan all *_items_*.json Storage reports for this server, keep the latest
    // per character.
    let mut best_per_character: std::collections::HashMap<String, (String, std::path::PathBuf)> =
        std::collections::HashMap::new();

    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !file_name.ends_with(".json") || !file_name.contains("_items_") {
            continue;
        }

        let file_path = entry.path();
        let contents = match std::fs::read_to_string(&file_path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        let header: ReportHeader = match serde_json::from_str(&contents) {
            Ok(h) => h,
            Err(_) => continue,
        };

        if header.report.as_deref() != Some("Storage") {
            continue;
        }

        let header_character = header.character.trim();
        if header.server_name.trim() != server_name {
            continue;
        }

        // The game's extra-report bug: keep "???"/empty/error-race rows out
        // of the per-character bucket map (avoids per-file failure log noise).
        if is_placeholder_report(header_character, header.race.as_deref()) {
            continue;
        }

        if let Some(ts) = &header.timestamp {
            let is_newer = best_per_character
                .get(header_character)
                .is_none_or(|(existing_ts, _)| ts > existing_ts);
            if is_newer {
                best_per_character.insert(header_character.to_string(), (ts.clone(), file_path));
            }
        }
    }

    let mut imported = 0u32;
    let mut history_touched = false;
    for (character, (_, file_path)) in &best_per_character {
        let file_path_str = file_path.to_string_lossy().to_string();
        match crate::db::inventory_commands::import_inventory_report_internal_with_history(
            &db,
            &file_path_str,
        ) {
            Ok((result, history_written)) => {
                history_touched |= history_written;
                if !result.was_duplicate {
                    startup_log!(
                        "Imported account inventory report: {} on {}",
                        character,
                        server_name
                    );
                    imported += 1;
                }
            }
            Err(e) => {
                startup_log!(
                    "Failed to import inventory for {} on {}: {e}",
                    character,
                    server_name
                );
            }
        }
    }

    if imported > 0 {
        startup_log!(
            "Account-wide inventory import: {} new report(s) for {}",
            imported,
            server_name
        );
    }
    if history_touched {
        app.emit("game-state-updated", vec!["item_quantity_history"])
            .ok();
    }

    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::run_migrations;
    use tauri::{Listener, Manager};

    const CHAR: &str = "DeleteMe";
    const SERVER: &str = "TestServer";
    const OTHER: &str = "KeepMe";

    /// Report import reseeds `game_state_skills`; the auto-watch listener
    /// needs the `skills` domain or its level gate stays stale after a poll.
    #[test]
    fn scan_reports_for_characters_trims_character_and_server_names() {
        let dir = std::env::temp_dir().join(format!(
            "glogger-scan-trim-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let reports = dir.join("Reports");
        std::fs::create_dir_all(&reports).unwrap();
        std::fs::write(
            reports.join("Character_Trim.json"),
            r#"{"Character":"  Alice  ","ServerName":" Dreva ","Timestamp":"2026-01-01T00:00:00Z","Report":"CharacterSheet","Race":"Human"}"#,
        )
        .unwrap();
        let found = scan_reports_for_characters(dir.to_string_lossy().to_string()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].character_name, "Alice");
        assert_eq!(found[0].server_name, "Dreva");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inventory_import_commands_trim_padded_headers_and_arguments() {
        let dir = std::env::temp_dir().join(format!(
            "glogger-inv-import-trim-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let reports = dir.join("Reports");
        std::fs::create_dir_all(&reports).unwrap();
        for (name, character, server, ts) in [
            (
                "TrimChar_Dreva_items_2026-01-01.json",
                "  TrimChar  ",
                " Dreva ",
                "2026-01-01T00:00:00Z",
            ),
            (
                "BulkChar_Dreva_items_2026-01-01.json",
                "  BulkChar  ",
                " Dreva ",
                "2026-01-01T00:00:00Z",
            ),
        ] {
            std::fs::write(
                reports.join(name),
                serde_json::json!({
                    "Character": character,
                    "ServerName": server,
                    "Timestamp": ts,
                    "Report": "Storage",
                    "ReportVersion": 1,
                    "Items": []
                })
                .to_string(),
            )
            .unwrap();
        }
        let db = crate::db::init_pool(dir.join("test.db"), None).expect("pool");
        let settings = Arc::new(SettingsManager::new(dir.join("settings")).expect("settings"));
        let mut current = settings.get();
        current.game_data_path = dir.to_string_lossy().to_string();
        let revision = current.revision;
        settings.update(current, revision).expect("settings update");
        let app = tauri::test::mock_app();
        app.manage(db);
        app.manage(settings);

        let latest = import_latest_inventory_for_character(
            app.state::<DbPool>(),
            app.state::<Arc<SettingsManager>>(),
            app.handle().clone(),
            " TrimChar ".to_string(),
            Some("Dreva".to_string()),
        )
        .expect("latest inventory import")
        .expect("padded latest report matched");
        assert_eq!(latest.character_name, "TrimChar");
        assert_eq!(latest.server_name, "Dreva");

        let imported = import_all_inventory_for_server(
            app.state::<DbPool>(),
            app.state::<Arc<SettingsManager>>(),
            app.handle().clone(),
            "Dreva".to_string(),
        )
        .expect("bulk inventory import");
        assert_eq!(imported, 1, "BulkChar fresh, TrimChar duplicate");
        let conn = app.state::<DbPool>().get().expect("read conn");
        for character in ["TrimChar", "BulkChar"] {
            let trimmed: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM character_item_snapshots
                     WHERE character_name = ?1 AND server_name = 'Dreva'",
                    rusqlite::params![character],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(trimmed, 1, "trimmed snapshot for {character}");
        }
        let padded: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM character_item_snapshots
                 WHERE character_name <> TRIM(character_name)
                    OR server_name <> TRIM(server_name)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(padded, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn report_import_emits_skills_domain() {
        let app = tauri::test::mock_app();
        let handle = app.handle();
        let (tx, rx) = std::sync::mpsc::channel::<Vec<String>>();
        handle.listen("game-state-updated", move |event| {
            let payload: Vec<String> = serde_json::from_str(event.payload()).unwrap();
            tx.send(payload).ok();
        });
        emit_skills_updated(handle);
        let domains = rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("skills domain emitted");
        assert_eq!(domains, vec!["skills"]);
    }

    fn fresh_db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        run_migrations(&conn, None).unwrap();
        conn
    }

    fn count(conn: &rusqlite::Connection, table: &str, who: &str) -> i64 {
        conn.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE character_name = ?1 AND server_name = ?2"),
            rusqlite::params![who, SERVER],
            |row| row.get(0),
        )
        .unwrap()
    }

    fn remembered_count(conn: &rusqlite::Connection, character_id: &str) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM build_remembered_gear WHERE character_id = ?1",
            rusqlite::params![character_id],
            |row| row.get(0),
        )
        .unwrap()
    }

    /// Seed one row per character-scoped table for `who` (plus a snapshot
    /// family, a death/kill family, and a survey session/use/node chain).
    /// Mirrors the NOT NULL shapes in `db/migrations.rs`.
    fn seed_character(conn: &rusqlite::Connection, who: &str) {
        let ts = "2026-01-01 00:00:00";
        // user_characters parent row.
        conn.execute(
            "INSERT INTO user_characters (character_name, server_name, source) VALUES (?1, ?2, 'manual')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        // Group 1: game_state_*.
        let gs: &[&str] = &[
            "INSERT INTO game_state_skills (character_name,server_name,skill_id,skill_name,level,last_confirmed_at) VALUES (?1,?2,1,'Sword',1,'2026-01-01')",
            "INSERT INTO game_state_active_skills (character_name,server_name,skill1_id,skill1_name,skill2_id,skill2_name,last_confirmed_at) VALUES (?1,?2,1,'A',2,'B','2026-01-01')",
            "INSERT INTO game_state_attributes (character_name,server_name,attribute_name,value,last_confirmed_at,min_value,max_value) VALUES (?1,?2,'Health',100,'2026-01-01',100,100)",
            "INSERT INTO game_state_combat (character_name,server_name,in_combat,last_confirmed_at) VALUES (?1,?2,0,'2026-01-01')",
            "INSERT INTO game_state_mount (character_name,server_name,is_mounted,last_confirmed_at) VALUES (?1,?2,0,'2026-01-01')",
            "INSERT INTO game_state_inventory (character_name,server_name,instance_id,item_name,item_type_id,stack_size,slot_index,last_confirmed_at,source) VALUES (?1,?2,7,'Sword',1,1,0,'2026-01-01','log')",
            "INSERT INTO game_state_recipes (character_name,server_name,recipe_id,completion_count,last_confirmed_at,source) VALUES (?1,?2,9,1,'2026-01-01','log')",
            "INSERT INTO game_state_equipment (character_name,server_name,slot,appearance_key,last_confirmed_at) VALUES (?1,?2,'MainHand','sword_key','2026-01-01')",
            "INSERT INTO game_state_favor (character_name,server_name,npc_key,npc_name,cumulative_delta,favor_tier,last_confirmed_at,source) VALUES (?1,?2,'npc','Npc',1.0,NULL,'2026-01-01','log')",
            "INSERT INTO game_state_currencies (character_name,server_name,currency_name,amount,last_confirmed_at,source) VALUES (?1,?2,'Councils',5,'2026-01-01','snapshot')",
            "INSERT INTO game_state_effects (character_name,server_name,effect_instance_id,effect_name,source_entity_id,last_confirmed_at) VALUES (?1,?2,3,'Buff',0,'2026-01-01')",
            "INSERT INTO game_state_storage (character_name,server_name,vault_key,instance_id,item_name,item_type_id,stack_size,slot_index,last_confirmed_at,source) VALUES (?1,?2,'vault',7,'Sword',1,1,0,'2026-01-01','log')",
            "INSERT INTO game_state_gift_log (character_name,server_name,npc_key,npc_name,gifted_at,favor_delta) VALUES (?1,?2,'npc','Npc','2026-01-01',1.0)",
            "INSERT INTO game_state_npc_vendor VALUES (?1,?2,'npc',NULL,NULL,NULL,NULL,NULL,'2026-01-01',0,0)",
            "INSERT INTO game_state_area (character_name,server_name,area_name,last_confirmed_at) VALUES (?1,?2,'Serbule','2026-01-01')",
            "INSERT INTO game_state_guild VALUES (?1,?2,1,'Guild','', '2026-01-01')",
            "INSERT INTO game_state_directed_goals VALUES (?1,?2,1,'2026-01-01')",
            "INSERT INTO game_state_strings VALUES (?1,?2,'k','v','2026-01-01')",
            "INSERT INTO game_state_books (character_name,server_name,book_type,title,content,captured_at) VALUES (?1,?2,'SkillReport','T','c','2026-01-01')",
            "INSERT INTO game_state_teleportation VALUES (?1,?2,NULL,NULL,NULL,NULL,'2026-01-01')",
        ];
        // game_state_session singleton row (id = 1, so only the first seed
        // can insert; the second seed updates it — then the delete test only
        // asserts the deleted character's scope, not the singleton).
        for stmt in gs {
            conn.execute(stmt, rusqlite::params![who, SERVER]).unwrap();
        }
        // Group 2: other scoped tables.
        conn.execute(
            "INSERT INTO character_deaths (character_name,server_name,died_at,killer_name,killing_ability,health_damage) VALUES (?1,?2,'2026-01-01','Rat','Bite',5)",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        let death_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO death_damage_sources (death_id,event_order,timestamp,attacker_name,ability_name) VALUES (?1,0,'2026-01-01','Rat','Bite')",
            rusqlite::params![death_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO character_item_snapshots (character_name,server_name,snapshot_timestamp,raw_json) VALUES (?1,?2,'2026-01-01','{}')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        let item_snap = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO character_snapshot_items (item_snapshot_id,type_id,stack_size,item_name) VALUES (?1,1,1,'Sword')",
            rusqlite::params![item_snap],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO character_report_stats VALUES (?1,?2,'cat','stat','1','2026-01-01')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO character_resuscitations (character_name,server_name,occurred_at,caster_name,target_name) VALUES (?1,?2,'2026-01-01','A','B')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO corpse_extracts (character_name,server_name,item_name,skill) VALUES (?1,?2,'Bone','Anatomy')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO council_events (character_name,server_name,event_ts,delta,kind) VALUES (?1,?2,'2026-01-01',10,'councils_changed')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO currency_estimate (character_name,server_name) VALUES (?1,?2)",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO currency_quantity_history (timestamp,character_name,server_name,currency_key,amount,delta,source) VALUES ('2026-01-01 00:00:00',?1,?2,'GOLD',100,10,'snapshot_import')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO recipe_items_hidden (character_name,server_name,item_id) VALUES (?1,?2,42)",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO item_quantity_history (timestamp,character_name,server_name,item_name,item_type_id,inventory_count,storage_count,total_count,snapshot_type) VALUES ('2026-01-01',?1,?2,'Sword',1,1,0,1,'import')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO item_quantity_history_snapshots (timestamp,character_name,server_name,snapshot_type) VALUES ('2026-01-01',?1,?2,'import')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO enemy_kills (enemy_name,enemy_entity_id,killing_ability,killed_at,character_name,server_name) VALUES ('Rat','e1','Sword','2026-01-01',?1,?2)",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        // No loot seed: the kill row above exercises the read-time join with
        // zero receipts (post-v99 there is no link table to seed).
        conn.execute(
            "INSERT INTO favor_events (character_name,server_name,npc_key,timestamp,delta) VALUES (?1,?2,'npc','2026-01-01',1.0)",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO chat_xp_awards (character_name,server_name,skill_id,awarded_at,xp,level) VALUES (?1,?2,7,'2026-01-01',50,5)",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO garden_almanac VALUES (?1,?2,'Wheat','Serbule',NULL,NULL,0,'2026-01-01')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO harvest_almanac (character_name,server_name,monster_name,captured_at) VALUES (?1,?2,'Rat','2026-01-01')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO hoplology_studies (character_name,server_name,item_name,studied_at) VALUES (?1,?2,'Bottle','2026-01-01')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO item_transactions (timestamp,character_name,server_name,item_name,quantity,context,source) VALUES ('2026-01-01',?1,?2,'Sword',1,'loot','log')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO milking_timers (character_name,server_name,cow_name,zone,last_milked_at) VALUES (?1,?2,'Bessy','Serbule','2026-01-01')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO player_messages (character_name,server_name,timestamp,message_type,direction,other_player) VALUES (?1,?2,'2026-01-01','tell','in','Bob')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO player_milking_log (character_name,server_name,other_player,direction,milked_at) VALUES (?1,?2,'Bob','milked','2026-01-01')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO player_pooping_log (character_name,server_name,target_name,pooped_at) VALUES (?1,?2,'Bob','2026-01-01')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO quest_accepts (character_name,server_name,accepted_at,quest_id,quest_name) VALUES (?1,?2,'2026-01-01',25542,'Mope Test')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO quest_completions (character_name,server_name,completed_at,quest_id,quest_name) VALUES (?1,?2,'2026-01-01',25542,'Mope Test')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO survey_sessions (character_name,server_name,started_at,start_trigger) VALUES (?1,?2,'2026-01-01','manual')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        let session_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO survey_uses (session_id,character_name,server_name,used_at,map_internal_name,map_display_name,kind) VALUES (?1,?2,?3,'2026-01-01','Map','Map','multihit')",
            rusqlite::params![session_id, who, SERVER],
        )
        .unwrap();
        let use_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO open_multihit_nodes (node_entity_id,character_name,server_name,survey_use_id,opened_at,last_hit_at) VALUES (99,?1,?2,?3,'2026-01-01','2026-01-01')",
            rusqlite::params![who, SERVER, use_id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracked_skills (character_name,server_name,skill_name,sort_order) VALUES (?1,?2,'Sword',0)",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO user_timers (character_name,server_name,label,duration_seconds,started_at) VALUES (?1,?2,'T',60,'2026-01-01')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO words_of_power (character_name,server_name,word,power_name,discovered_at) VALUES (?1,?2,'W','P','2026-01-01')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        // Owner/name-scoped rows: stall owner label + brewing character.
        // UNIQUE(event_timestamp, raw_message, entry_index) forces a
        // per-character raw_message.
        let stall_msg = format!("{who} bought Sword");
        conn.execute(
            "INSERT INTO stall_events (event_timestamp,log_timestamp,log_title,action,player,owner,raw_message) VALUES ('2026-01-01','t','T','bought',?1,?1,?2)",
            rusqlite::params![who, stall_msg],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO stall_inventory_baseline (owner,item,quantity,recorded_at) VALUES (?1,'Sword',1,'2026-01-01')",
            rusqlite::params![who],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO brewing_discoveries (character,recipe_id,ingredient_ids,power,power_tier,first_seen_at,last_seen_at) VALUES (?1,1,'[]','P',1,'2026-01-01','2026-01-01')",
            rusqlite::params![who],
        )
        .unwrap();
        // Build-planner preset keyed by the frontend's `Name@Server` identity.
        conn.execute(
            "INSERT INTO build_presets (character_id,name) VALUES (?1,'Preset')",
            rusqlite::params![format!("{who}@{SERVER}")],
        )
        .unwrap();
        // Snapshot family + children.
        conn.execute(
            "INSERT INTO character_snapshots (character_name,server_name,snapshot_timestamp,raw_json) VALUES (?1,?2,'2026-01-01','{}')",
            rusqlite::params![who, SERVER],
        )
        .unwrap();
        let snap = conn.last_insert_rowid();
        for stmt in [
            "INSERT INTO character_skill_levels (snapshot_id,skill_name,level) VALUES (?1,'Sword',1)",
            "INSERT INTO character_npc_favor (snapshot_id,npc_key,favor_level) VALUES (?1,'npc','Friends')",
            "INSERT INTO character_recipe_completions (snapshot_id,recipe_key,completions) VALUES (?1,'r',1)",
            "INSERT INTO character_stats (snapshot_id,stat_key,value) VALUES (?1,'s',1.0)",
            "INSERT INTO character_currencies (snapshot_id,currency_key,amount) VALUES (?1,'c',1)",
            "INSERT INTO character_active_quests (snapshot_id,quest_key) VALUES (?1,'q')",
            "INSERT INTO snapshot_skill_abilities (snapshot_id,skill_name,ability_key) VALUES (?1,'Sword','a')",
        ] {
            conn.execute(stmt, rusqlite::params![snap]).unwrap();
        }
        let _ = ts;
    }

    const SCOPED_TABLES: &[&str] = &[
        "game_state_skills",
        "game_state_active_skills",
        "game_state_attributes",
        "game_state_combat",
        "game_state_mount",
        "game_state_inventory",
        "game_state_recipes",
        "game_state_equipment",
        "game_state_favor",
        "game_state_currencies",
        "game_state_effects",
        "game_state_storage",
        "game_state_gift_log",
        "game_state_npc_vendor",
        "game_state_area",
        "game_state_guild",
        "game_state_directed_goals",
        "game_state_strings",
        "game_state_books",
        "game_state_teleportation",
        "character_deaths",
        "character_item_snapshots",
        "character_report_stats",
        "character_resuscitations",
        "corpse_extracts",
        "council_events",
        "currency_estimate",
        "currency_quantity_history",
        "enemy_kills",
        "favor_events",
        "garden_almanac",
        "harvest_almanac",
        "hoplology_studies",
        "item_transactions",
        "item_quantity_history",
        "item_quantity_history_snapshots",
        "milking_timers",
        "open_multihit_nodes",
        "player_messages",
        "player_milking_log",
        "player_pooping_log",
        "quest_accepts",
        "quest_completions",
        "recipe_items_hidden",
        "survey_sessions",
        "survey_uses",
        "tracked_skills",
        "user_timers",
        "words_of_power",
        "chat_xp_awards",
        "character_snapshots",
        "user_characters",
    ];

    #[test]
    fn delete_character_removes_every_scoped_row_but_keeps_other_character() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        seed_character(&conn, OTHER);
        // game_state_session is a singleton (id = 1): point it at CHAR so the
        // delete visibly clears it, then re-point at OTHER afterwards.
        conn.execute(
            "INSERT OR REPLACE INTO game_state_session (id,character_name,server_name) VALUES (1,?1,?2)",
            rusqlite::params![CHAR, SERVER],
        )
        .unwrap();
        // Remembered gear is deleted with its identity; OTHER stays.
        for (id, item_id) in [
            (format!("{CHAR}@{SERVER}"), 1),
            (format!("{OTHER}@{SERVER}"), 2),
        ] {
            conn.execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES (?1, 'Head', ?2, ?3)",
                rusqlite::params![id, item_id, format!("{item_id}|Item|Epic|")],
            )
            .unwrap();
        }

        delete_character_on_write_conn(&mut conn, CHAR, SERVER).unwrap();

        for table in SCOPED_TABLES {
            assert_eq!(
                count(&conn, table, CHAR),
                0,
                "table {table} still has {CHAR} rows"
            );
            assert_eq!(
                count(&conn, table, OTHER),
                1,
                "table {table} lost {OTHER} rows"
            );
        }
        for (id, want) in [
            (format!("{CHAR}@{SERVER}"), 0),
            (format!("{OTHER}@{SERVER}"), 1),
        ] {
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM build_remembered_gear WHERE character_id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(n, want, "build_remembered_gear {id} count wrong");
        }
        // Singleton cleared with the deleted character.
        let session_left: i64 = conn
            .query_row("SELECT COUNT(*) FROM game_state_session", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(session_left, 0);
        // Child tables cascade / are explicitly cleared: only OTHER's single
        // row per table survives.
        for table in [
            "character_skill_levels",
            "character_npc_favor",
            "character_recipe_completions",
            "character_stats",
            "character_currencies",
            "character_active_quests",
            "snapshot_skill_abilities",
            "character_snapshot_items",
            "death_damage_sources",
        ] {
            let total: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(
                total, 1,
                "child table {table} should keep only {OTHER}'s row"
            );
        }
    }

    #[test]
    fn delete_character_clears_unknown_server_remembered_gear_for_last_server_identity() {
        const ALT_SERVER: &str = "OtherServer";
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,?2,'manual')",
            rusqlite::params![CHAR, ALT_SERVER],
        )
        .unwrap();
        for (id, item_id) in [
            (format!("{CHAR}@{SERVER}"), 1),
            (format!("{CHAR}@Unknown"), 9),
            (format!("{OTHER}@Unknown"), 3),
        ] {
            conn.execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES (?1, 'Head', ?2, ?3)",
                rusqlite::params![id, item_id, format!("{item_id}|Item|Epic|")],
            )
            .unwrap();
        }

        delete_character_on_write_conn(&mut conn, CHAR, SERVER).unwrap();
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{SERVER}")), 0);
        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            1,
            "alias survives while another server identity with the name remains"
        );
        assert_eq!(remembered_count(&conn, &format!("{OTHER}@Unknown")), 1);

        delete_character_on_write_conn(&mut conn, CHAR, ALT_SERVER).unwrap();
        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            0,
            "last server identity delete clears the Name@Unknown alias"
        );
        assert_eq!(remembered_count(&conn, &format!("{OTHER}@Unknown")), 1);
    }

    #[test]
    fn delete_literal_unknown_server_keeps_remembered_alias_with_sibling() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,'Unknown','manual')",
            rusqlite::params![CHAR],
        )
        .unwrap();
        for (id, item_id) in [
            (format!("{CHAR}@Unknown"), 9),
            (format!("{CHAR}@{SERVER}"), 1),
        ] {
            conn.execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES (?1, 'Head', ?2, ?3)",
                rusqlite::params![id, item_id, format!("{item_id}|Item|Epic|")],
            )
            .unwrap();
        }

        delete_character_on_write_conn(&mut conn, CHAR, "Unknown").unwrap();
        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            1,
            "deleting literal Unknown row must keep shared alias while sibling remains"
        );
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{SERVER}")), 1);

        delete_character_on_write_conn(&mut conn, CHAR, SERVER).unwrap();
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@Unknown")), 0);
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{SERVER}")), 0);
    }

    #[test]
    fn rename_character_moves_every_scoped_row_but_keeps_other_character() {
        const NEW: &str = "RenamedMe";
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        seed_character(&conn, OTHER);
        conn.execute(
            "INSERT OR REPLACE INTO game_state_session (id,character_name,server_name) VALUES (1,?1,?2)",
            rusqlite::params![CHAR, SERVER],
        )
        .unwrap();
        // Remembered gear follows the same Name@Server key as presets.
        for (id, item_id) in [
            (format!("{CHAR}@{SERVER}"), 1),
            (format!("{OTHER}@{SERVER}"), 2),
        ] {
            conn.execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES (?1, 'Head', ?2, ?3)",
                rusqlite::params![id, item_id, format!("{item_id}|Item|Epic|")],
            )
            .unwrap();
        }

        rename_character_on_write_conn(&mut conn, CHAR, SERVER, NEW, SERVER).unwrap();

        // Old identity gone everywhere, new identity holds CHAR's rows,
        // OTHER untouched.
        for table in SCOPED_TABLES {
            assert_eq!(
                count(&conn, table, CHAR),
                0,
                "table {table} still has {CHAR} rows"
            );
            assert_eq!(
                count(&conn, table, NEW),
                1,
                "table {table} lost renamed rows"
            );
            assert_eq!(
                count(&conn, table, OTHER),
                1,
                "table {table} lost {OTHER} rows"
            );
        }
        let session_who: String = conn
            .query_row("SELECT character_name FROM game_state_session", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(session_who, NEW);
        // Children follow their renamed parents (same row counts as delete
        // keeps for OTHER, plus one renamed row each).
        for table in [
            "character_skill_levels",
            "character_npc_favor",
            "character_recipe_completions",
            "character_stats",
            "character_currencies",
            "character_active_quests",
            "snapshot_skill_abilities",
            "character_snapshot_items",
            "death_damage_sources",
        ] {
            let total: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(
                total, 2,
                "child table {table} should keep renamed + {OTHER} rows"
            );
        }
        // Owner/name-scoped rows follow the name change.
        for (table, column, old, new) in [
            ("stall_events", "owner", CHAR, NEW),
            ("stall_inventory_baseline", "owner", CHAR, NEW),
            ("brewing_discoveries", "character", CHAR, NEW),
        ] {
            let old_n: i64 = conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1"),
                    rusqlite::params![old],
                    |row| row.get(0),
                )
                .unwrap();
            let new_n: i64 = conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1"),
                    rusqlite::params![new],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(old_n, 0, "{table} still has {old} rows");
            assert_eq!(new_n, 1, "{table} lost renamed rows");
        }
        // Build-planner presets follow via their `Name@Server` key —
        // including OTHER's preset staying put.
        let old_id = format!("{CHAR}@{SERVER}");
        let new_id = format!("{NEW}@{SERVER}");
        let other_id = format!("{OTHER}@{SERVER}");
        for (id, want) in [(&old_id, 0), (&new_id, 1), (&other_id, 1)] {
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(n, want, "build_presets {id} count wrong");
        }
        for (id, want) in [(&old_id, 0), (&new_id, 1), (&other_id, 1)] {
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM build_remembered_gear WHERE character_id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(n, want, "build_remembered_gear {id} count wrong");
        }
    }

    #[test]
    fn rename_character_moves_canonical_key_and_leaves_noncanonical_alias() {
        const NEW: &str = "RenamedMe";
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        for (id, item_id) in [
            (format!("{CHAR}@{SERVER}"), 1),
            (format!("{CHAR}@Unknown"), 9),
        ] {
            conn.execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES (?1, 'Head', ?2, ?3)",
                rusqlite::params![id, item_id, format!("{item_id}|Item|Epic|")],
            )
            .unwrap();
        }
        for (id, name) in [
            (format!("{CHAR}@{SERVER}"), "RealBuild"),
            (format!("{CHAR}@Unknown"), "UnknownServerBuild"),
        ] {
            conn.execute(
                "INSERT INTO build_presets (character_id,name) VALUES (?1,?2)",
                rusqlite::params![id, name],
            )
            .unwrap();
        }

        rename_character_on_write_conn(&mut conn, CHAR, SERVER, NEW, SERVER).unwrap();

        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            1,
            "alias is not the resolved identity of a real-server row"
        );
        assert_eq!(remembered_count(&conn, &format!("{NEW}@Unknown")), 0);
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{SERVER}")), 0);
        assert_eq!(remembered_count(&conn, &format!("{NEW}@{SERVER}")), 1);
        let preset_count = |id: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(preset_count(&format!("{CHAR}@Unknown")), 1);
        assert_eq!(preset_count(&format!("{NEW}@Unknown")), 0);
        assert_eq!(preset_count(&format!("{CHAR}@{SERVER}")), 0);
        assert_eq!(
            preset_count(&format!("{NEW}@{SERVER}")),
            2,
            "seeded Preset + RealBuild both follow the canonical key"
        );
    }

    #[test]
    fn rename_character_refuses_unknown_server_remembered_gear_at_target() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        for (id, item_id) in [
            (format!("{CHAR}@Unknown"), 9),
            ("NewName@Unknown".to_string(), 8),
        ] {
            conn.execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES (?1, 'Head', ?2, ?3)",
                rusqlite::params![id, item_id, format!("{item_id}|Item|Epic|")],
            )
            .unwrap();
        }

        let err =
            rename_character_on_write_conn(&mut conn, CHAR, SERVER, "NewName", SERVER).unwrap_err();
        assert!(
            err.contains("build_remembered_gear"),
            "unexpected error: {err}"
        );
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@Unknown")), 1);
        assert_eq!(remembered_count(&conn, "NewName@Unknown"), 1);
        assert_eq!(count(&conn, "user_characters", CHAR), 1);
    }

    #[test]
    fn rename_character_refuses_unknown_server_presets_at_target() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        conn.execute(
            "INSERT INTO build_presets (character_id,name) VALUES ('NewName@Unknown','Stale')",
            [],
        )
        .unwrap();

        let err =
            rename_character_on_write_conn(&mut conn, CHAR, SERVER, "NewName", SERVER).unwrap_err();
        assert!(err.contains("build_presets"), "unexpected error: {err}");
        assert_eq!(count(&conn, "user_characters", CHAR), 1);
    }

    #[test]
    fn rename_character_server_move_keeps_unknown_server_remembered_gear() {
        const NEW_SERVER: &str = "OtherServer";
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        conn.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES (?1, 'Head', 9, '9|Item|Epic|')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();

        rename_character_on_write_conn(&mut conn, CHAR, SERVER, CHAR, NEW_SERVER).unwrap();

        assert_eq!(remembered_count(&conn, &format!("{CHAR}@Unknown")), 1);
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{SERVER}")), 0);
    }

    #[test]
    fn rename_literal_unknown_server_only_move_preserves_alias_with_sibling() {
        const NEW_SERVER: &str = "OtherServer";
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,'Unknown','manual')",
            rusqlite::params![CHAR],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES (?1, 'Head', 9, '9|Item|Epic|')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_presets (character_id,name) VALUES (?1,'UnknownServerBuild')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();

        rename_character_on_write_conn(&mut conn, CHAR, "Unknown", CHAR, NEW_SERVER).unwrap();

        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            1,
            "server-only move from literal Unknown must preserve shared alias"
        );
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{NEW_SERVER}")), 0);
        let preset_count = |id: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(preset_count(&format!("{CHAR}@Unknown")), 1);
        assert_eq!(preset_count(&format!("{CHAR}@{NEW_SERVER}")), 0);
    }

    #[test]
    fn rename_literal_unknown_server_only_move_preserves_alias_with_sibling_no_snapshot() {
        const NEW_SERVER: &str = "OtherServer";
        let mut conn = fresh_db();
        for server in [SERVER, "Unknown"] {
            conn.execute(
                "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,?2,'manual')",
                rusqlite::params![CHAR, server],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES (?1, 'Head', 9, '9|Item|Epic|')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_presets (character_id,name) VALUES (?1,'UnknownServerBuild')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();

        rename_character_on_write_conn(&mut conn, CHAR, "Unknown", CHAR, NEW_SERVER).unwrap();

        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            1,
            "ambiguous same-name real sibling must preserve shared fallback"
        );
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{NEW_SERVER}")), 0);
        let preset_count = |id: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(preset_count(&format!("{CHAR}@Unknown")), 1);
        assert_eq!(preset_count(&format!("{CHAR}@{NEW_SERVER}")), 0);
    }

    #[test]
    fn rename_literal_unknown_with_ambiguous_siblings_preserves_shared_alias() {
        const NEW_SERVER: &str = "Eltibule";
        let mut conn = fresh_db();
        for server in [SERVER, "Zoltan", "Unknown"] {
            conn.execute(
                "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,?2,'manual')",
                rusqlite::params![CHAR, server],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES (?1, 'Head', 9, '9|Item|Epic|')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_presets (character_id,name) VALUES (?1,'SharedUnknownBuild')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();

        rename_character_on_write_conn(&mut conn, CHAR, "Unknown", CHAR, NEW_SERVER).unwrap();

        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            1,
            "ambiguous multi-server siblings own the shared fallback, not the literal Unknown row"
        );
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{NEW_SERVER}")), 0);
        let preset_count = |id: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(preset_count(&format!("{CHAR}@Unknown")), 1);
        assert_eq!(preset_count(&format!("{CHAR}@{NEW_SERVER}")), 0);
    }

    #[test]
    fn rename_sole_literal_unknown_server_only_move_moves_fallback_to_new_server() {
        const NEW_SERVER: &str = "OtherServer";
        let mut conn = fresh_db();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,'Unknown','manual')",
            rusqlite::params![CHAR],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES (?1, 'Head', 9, '9|Item|Epic|')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_presets (character_id,name) VALUES (?1,'UnknownServerBuild')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();

        rename_character_on_write_conn(&mut conn, CHAR, "Unknown", CHAR, NEW_SERVER).unwrap();

        assert_eq!(remembered_count(&conn, &format!("{CHAR}@Unknown")), 0);
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{NEW_SERVER}")), 1);
        let preset_count = |id: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(preset_count(&format!("{CHAR}@Unknown")), 0);
        assert_eq!(preset_count(&format!("{CHAR}@{NEW_SERVER}")), 1);
    }

    #[test]
    fn rename_sole_literal_unknown_with_unknown_snapshot_moves_fallback() {
        const NEW_SERVER: &str = "OtherServer";
        let mut conn = fresh_db();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,'Unknown','manual')",
            rusqlite::params![CHAR],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES (?1,'Unknown',1,'{}')",
            rusqlite::params![CHAR],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_presets (character_id,name) VALUES (?1,'UnknownServerBuild')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();

        rename_character_on_write_conn(&mut conn, CHAR, "Unknown", CHAR, NEW_SERVER).unwrap();

        let preset_count = |id: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(preset_count(&format!("{CHAR}@Unknown")), 0);
        assert_eq!(preset_count(&format!("{CHAR}@{NEW_SERVER}")), 1);
    }

    #[test]
    fn rename_fallback_alias_moves_to_resolved_real_destination() {
        let mut conn = fresh_db();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,'Unknown','manual')",
            rusqlite::params![CHAR],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES (?1, 'Head', 9, '9|Item|Epic|')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_presets (character_id,name) VALUES (?1,'AliasBuild')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();

        rename_character_on_write_conn(&mut conn, CHAR, "Unknown", "RenamedMe", SERVER).unwrap();

        assert_eq!(remembered_count(&conn, &format!("{CHAR}@Unknown")), 0);
        assert_eq!(remembered_count(&conn, "RenamedMe@Unknown"), 0);
        assert_eq!(remembered_count(&conn, &format!("RenamedMe@{SERVER}")), 1);
        let preset_count = |id: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(preset_count(&format!("{CHAR}@Unknown")), 0);
        assert_eq!(preset_count("RenamedMe@Unknown"), 0);
        assert_eq!(preset_count(&format!("RenamedMe@{SERVER}")), 1);
    }

    #[test]
    fn rename_fallback_alias_name_change_moves_to_new_alias() {
        let mut conn = fresh_db();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,'Unknown','manual')",
            rusqlite::params![CHAR],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES (?1, 'Head', 9, '9|Item|Epic|')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO build_presets (character_id,name) VALUES (?1,'AliasBuild')",
            rusqlite::params![format!("{CHAR}@Unknown")],
        )
        .unwrap();

        rename_character_on_write_conn(&mut conn, CHAR, "Unknown", "RenamedMe", "Unknown").unwrap();

        assert_eq!(remembered_count(&conn, &format!("{CHAR}@Unknown")), 0);
        assert_eq!(remembered_count(&conn, "RenamedMe@Unknown"), 1);
        let preset_count = |id: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(preset_count(&format!("{CHAR}@Unknown")), 0);
        assert_eq!(preset_count("RenamedMe@Unknown"), 1);
    }

    #[test]
    fn rename_real_key_into_literal_unknown_destination_leaves_noncanonical_alias() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        for (id, item_id) in [
            (format!("{CHAR}@{SERVER}"), 1),
            (format!("{CHAR}@Unknown"), 2),
        ] {
            conn.execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES (?1, 'Head', ?2, ?3)",
                rusqlite::params![id, item_id, format!("{item_id}|Item|Epic|")],
            )
            .unwrap();
        }
        for (id, name) in [
            (format!("{CHAR}@{SERVER}"), "RealBuild"),
            (format!("{CHAR}@Unknown"), "AliasBuild"),
        ] {
            conn.execute(
                "INSERT INTO build_presets (character_id,name) VALUES (?1,?2)",
                rusqlite::params![id, name],
            )
            .unwrap();
        }

        rename_character_on_write_conn(&mut conn, CHAR, SERVER, "RenamedMe", "Unknown").unwrap();

        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{SERVER}")), 0);
        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            1,
            "noncanonical alias is not the resolved identity of a real-server row"
        );
        assert_eq!(remembered_count(&conn, "RenamedMe@Unknown"), 1);
        let item_id: i64 = conn
            .query_row(
                "SELECT item_id FROM build_remembered_gear
                 WHERE character_id = 'RenamedMe@Unknown' AND equip_slot = 'Head'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(item_id, 1, "canonical source row moves without alias merge");
        let preset_count = |id: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(preset_count(&format!("{CHAR}@{SERVER}")), 0);
        assert_eq!(preset_count(&format!("{CHAR}@Unknown")), 1);
        assert_eq!(
            preset_count("RenamedMe@Unknown"),
            2,
            "seeded Preset + RealBuild follow the canonical source key"
        );
    }

    #[test]
    fn rename_refuses_unknown_destination_resolving_to_real_server() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        conn.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES (?1, 'Head', 1, '1|Item|Epic|')",
            rusqlite::params![format!("{CHAR}@{SERVER}")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES ('RenamedMe','Dreva',1,'{}')",
            [],
        )
        .unwrap();

        let err = rename_character_on_write_conn(&mut conn, CHAR, SERVER, "RenamedMe", "Unknown")
            .unwrap_err();
        assert!(err.contains("resolves to"), "unexpected error: {err}");
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{SERVER}")), 1);
        assert_eq!(count(&conn, "user_characters", CHAR), 1);
    }

    #[test]
    fn delete_literal_unknown_row_keeps_snapshot_only_server_remembered_gear() {
        let mut conn = fresh_db();
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,'Unknown','manual')",
            rusqlite::params![CHAR],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES (?1,'Dreva',1,'{}')",
            rusqlite::params![CHAR],
        )
        .unwrap();
        for id in [format!("{CHAR}@Dreva"), format!("{CHAR}@Unknown")] {
            conn.execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES (?1, 'Head', 1, '1|Item|Epic|')",
                rusqlite::params![id],
            )
            .unwrap();
        }

        delete_character_on_write_conn(&mut conn, CHAR, "Unknown").unwrap();
        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Dreva")),
            1,
            "deleting Unknown must not wipe a live snapshot-only server identity"
        );
        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            1,
            "shared fallback survives while another identity source remains"
        );
    }

    #[test]
    fn delete_character_keeps_snapshot_only_other_server_remembered_gear() {
        const ALT_SERVER: &str = "OtherServer";
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        conn.execute(
            "INSERT INTO character_item_snapshots
                (character_name, server_name, snapshot_timestamp, raw_json)
             VALUES (?1, ?2, 1, '{}')",
            rusqlite::params![CHAR, ALT_SERVER],
        )
        .unwrap();
        for (id, item_id) in [
            (format!("{CHAR}@{SERVER}"), 1),
            (format!("{CHAR}@{ALT_SERVER}"), 2),
            (format!("{CHAR}@Unknown"), 9),
        ] {
            conn.execute(
                "INSERT INTO build_remembered_gear
                    (character_id, equip_slot, item_id, fingerprint)
                 VALUES (?1, 'Head', ?2, ?3)",
                rusqlite::params![id, item_id, format!("{item_id}|Item|Epic|")],
            )
            .unwrap();
        }

        delete_character_on_write_conn(&mut conn, CHAR, SERVER).unwrap();
        assert_eq!(remembered_count(&conn, &format!("{CHAR}@{SERVER}")), 0);
        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@{ALT_SERVER}")),
            1,
            "live snapshot-only other server keeps its remembered gear"
        );
        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            1,
            "shared fallback survives while another source remains"
        );

        delete_character_on_write_conn(&mut conn, CHAR, ALT_SERVER).unwrap();
        assert_eq!(
            remembered_count(&conn, &format!("{CHAR}@Unknown")),
            0,
            "deleting the last identity source clears the fallback alias"
        );
    }

    #[test]
    fn rename_character_refuses_missing_source_and_occupied_target() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        seed_character(&conn, OTHER);
        // Missing source.
        let err = rename_character_on_write_conn(&mut conn, "Ghost", SERVER, "NewName", SERVER)
            .unwrap_err();
        assert!(err.contains("no character"), "unexpected error: {err}");
        // Occupied target — no merge.
        let err =
            rename_character_on_write_conn(&mut conn, CHAR, SERVER, OTHER, SERVER).unwrap_err();
        assert!(err.contains("already exists"), "unexpected error: {err}");
        // Both identities intact after the refused renames.
        assert_eq!(count(&conn, "user_characters", CHAR), 1);
        assert_eq!(count(&conn, "user_characters", OTHER), 1);
    }

    #[test]
    fn rename_character_refuses_stale_remembered_gear_at_target() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        conn.execute(
            "INSERT INTO build_remembered_gear
                (character_id, equip_slot, item_id, fingerprint)
             VALUES (?1, 'Head', 9, '9|Item|Epic|')",
            rusqlite::params![format!("NewName@{SERVER}")],
        )
        .unwrap();
        let err =
            rename_character_on_write_conn(&mut conn, CHAR, SERVER, "NewName", SERVER).unwrap_err();
        assert!(
            err.contains("build_remembered_gear"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn rename_character_refuses_when_name_shared_across_servers() {
        const ALT_SERVER: &str = "OtherServer";
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        // Same name on a second server: the (name, server) identity is
        // distinct, but the owner labels are name-only — moving them would
        // steal the other server's stall/brewing rows into the new label.
        conn.execute(
            "INSERT INTO user_characters (character_name,server_name,source) VALUES (?1,?2,'manual')",
            rusqlite::params![CHAR, ALT_SERVER],
        )
        .unwrap();
        let err = rename_character_on_write_conn(&mut conn, CHAR, SERVER, "RenamedMe", SERVER)
            .unwrap_err();
        assert!(err.contains("ambiguous"), "unexpected error: {err}");
        // Nothing moved: the open tx dropped without committing — scoped
        // rows and owner rows all stay under the old name (both servers).
        let kept_identities: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM user_characters WHERE character_name = ?1",
                rusqlite::params![CHAR],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kept_identities, 2);
        for (table, column) in [
            ("stall_events", "owner"),
            ("stall_inventory_baseline", "owner"),
            ("brewing_discoveries", "character"),
        ] {
            let kept: i64 = conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1"),
                    rusqlite::params![CHAR],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                kept, 1,
                "{table} owner rows must stay under the shared name"
            );
        }
    }

    #[test]
    fn rename_character_refuses_target_with_retained_owner_history() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        seed_character(&conn, OTHER);
        // Delete OTHER: scoped rows go, but the owner-label rows stay behind.
        delete_character_on_write_conn(&mut conn, OTHER, SERVER).unwrap();
        // Renaming CHAR into OTHER's freed name would merge CHAR's owner
        // rows with OTHER's retained stall/brewing rows. Refuse instead.
        let err =
            rename_character_on_write_conn(&mut conn, CHAR, SERVER, OTHER, SERVER).unwrap_err();
        assert!(
            err.contains("still holds history"),
            "unexpected error: {err}"
        );
        // Nothing moved: scoped rows and owner rows all stay under CHAR.
        assert_eq!(count(&conn, "user_characters", CHAR), 1);
        for (table, column) in [
            ("stall_events", "owner"),
            ("stall_inventory_baseline", "owner"),
            ("brewing_discoveries", "character"),
        ] {
            let kept: i64 = conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1"),
                    rusqlite::params![CHAR],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(kept, 1, "{table} owner rows must stay under {CHAR}");
        }
    }

    #[test]
    fn rename_refuses_retained_hidden_rows_at_destination() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        // No user_characters row for OTHER, but a leftover hidden row.
        conn.execute(
            "INSERT INTO recipe_items_hidden (character_name,server_name,item_id) VALUES (?1,?2,42)",
            rusqlite::params![OTHER, SERVER],
        )
        .unwrap();
        let err =
            rename_character_on_write_conn(&mut conn, CHAR, SERVER, OTHER, SERVER).unwrap_err();
        assert!(
            err.contains("recipe_items_hidden still holds rows"),
            "unexpected error: {err}"
        );
        // Nothing moved.
        assert_eq!(count(&conn, "user_characters", CHAR), 1);
        assert_eq!(count(&conn, "recipe_items_hidden", CHAR), 1);
    }

    #[test]
    fn rename_refuses_retained_inventory_rows_at_destination() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        // No user_characters row for OTHER, but a leftover adopted
        // inventory row — the GAME_STATE_TABLES segment of the blanket
        // guard is the one that must refuse.
        conn.execute(
            "INSERT INTO game_state_inventory (character_name,server_name,instance_id,item_name,item_type_id,stack_size,slot_index,last_confirmed_at,source) VALUES (?1,?2,7,'Sword',1,1,0,'2026-01-01','log')",
            rusqlite::params![OTHER, SERVER],
        )
        .unwrap();
        let err =
            rename_character_on_write_conn(&mut conn, CHAR, SERVER, OTHER, SERVER).unwrap_err();
        assert!(
            err.contains("game_state_inventory still holds rows"),
            "unexpected error: {err}"
        );
        // Nothing moved.
        assert_eq!(count(&conn, "user_characters", CHAR), 1);
        assert_eq!(count(&conn, "game_state_inventory", OTHER), 1);
    }

    #[test]
    fn rename_refuses_retained_snapshot_rows_at_destination() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        // No user_characters row for OTHER, but a leftover character
        // snapshot — the SNAPSHOT_PARENT_TABLES segment of the blanket
        // guard is the one that must refuse.
        conn.execute(
            "INSERT INTO character_snapshots (character_name,server_name,snapshot_timestamp,raw_json) VALUES (?1,?2,'2026-01-01','{}')",
            rusqlite::params![OTHER, SERVER],
        )
        .unwrap();
        let err =
            rename_character_on_write_conn(&mut conn, CHAR, SERVER, OTHER, SERVER).unwrap_err();
        assert!(
            err.contains("character_snapshots still holds rows"),
            "unexpected error: {err}"
        );
        // Nothing moved.
        assert_eq!(count(&conn, "user_characters", CHAR), 1);
        assert_eq!(count(&conn, "character_snapshots", OTHER), 1);
    }

    #[test]
    fn rename_character_refuses_target_with_retained_presets() {
        let mut conn = fresh_db();
        seed_character(&conn, CHAR);
        // Destination holds ONLY a retained preset — no owner rows, no
        // user_characters row (pure delete-leftover shape for the preset
        // key, so the preset guard is the one that fires).
        conn.execute(
            "INSERT INTO build_presets (character_id,name) VALUES (?1,'Preset')",
            rusqlite::params![format!("{OTHER}@{SERVER}")],
        )
        .unwrap();
        // Renaming CHAR into OTHER would merge CHAR's preset with OTHER's
        // retained preset under one key. Refuse instead.
        let err =
            rename_character_on_write_conn(&mut conn, CHAR, SERVER, OTHER, SERVER).unwrap_err();
        assert!(err.contains("build_presets"), "unexpected error: {err}");
        // Nothing moved: scoped rows, owner rows, and presets stay under CHAR.
        assert_eq!(count(&conn, "user_characters", CHAR), 1);
        assert_eq!(
            count(&conn, "game_state_skills", CHAR),
            1,
            "scoped rows must roll back"
        );
        let kept: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM build_presets WHERE character_id = ?1",
                rusqlite::params![format!("{CHAR}@{SERVER}")],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1, "preset must stay under {CHAR}");
        let kept_owner: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM stall_events WHERE owner = ?1",
                rusqlite::params![CHAR],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kept_owner, 1, "owner rows must roll back");
    }
}

// ── Specta schema export (shared schema contract) ───────────────
// `setup` IPC payload shapes derive `specta::Type` so
// `src/types/setup.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test setup_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<GameDataPathValidation>()
        .register::<DiscoveredCharacter>()
        .register::<UserCharacter>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/setup.specta.ts` must equal
    /// what `export_bindings` derives from the `setup` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test setup_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_setup_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/types/setup.specta.ts",);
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
