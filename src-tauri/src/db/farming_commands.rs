use super::{DbPool, DbRead};
use serde::{Deserialize, Serialize};
/// Farming session persistence commands
use tauri::State;

// ── Input types ─────────────────────────────────────────────────────────────

#[derive(Deserialize, specta::Type)]
pub struct FarmingSkillInput {
    #[specta(type = u32)]
    pub skill_id: i64,
    pub skill_name: String,
    #[specta(type = u32)]
    pub xp_gained: i64,
    pub levels_gained: i32,
}

#[derive(Deserialize, specta::Type)]
pub struct FarmingItemInput {
    pub item_name: String,
    pub net_quantity: i32,
}

#[derive(Deserialize, specta::Type)]
pub struct FarmingFavorInput {
    pub npc_key: String,
    pub npc_name: String,
    pub delta: f64,
}

#[derive(Deserialize, specta::Type)]
pub struct FarmingKillInput {
    pub enemy_name: String,
    pub kill_count: i32,
}

#[derive(Deserialize, specta::Type)]
pub struct SaveFarmingSessionInput {
    /// When set, update this existing session row (and replace its child rows)
    /// instead of inserting a new one. Used by the periodic auto-save so an
    /// in-progress session keeps a single row that is refreshed in place.
    #[serde(default)]
    #[specta(type = Option<u32>)]
    pub session_id: Option<i64>,
    pub name: String,
    pub notes: String,
    pub start_time: String,
    pub end_time: Option<String>,
    #[specta(type = u32)]
    pub elapsed_seconds: i64,
    /// Attributing character. None = legacy unattributed row, visible under
    /// any character filter (NULL-legacy rule on the read side).
    #[serde(default)]
    pub character_name: Option<String>,
    #[serde(default)]
    pub server_name: Option<String>,
    #[specta(type = u32)]
    pub total_paused_seconds: i64,
    #[specta(type = u32)]
    pub vendor_gold: i64,
    pub skills: Vec<FarmingSkillInput>,
    pub items: Vec<FarmingItemInput>,
    pub favors: Vec<FarmingFavorInput>,
    pub kills: Vec<FarmingKillInput>,
}

// ── Output types ────────────────────────────────────────────────────────────

#[derive(Serialize, specta::Type)]
pub struct FarmingSkillRecord {
    #[specta(type = u32)]
    pub skill_id: i64,
    pub skill_name: String,
    #[specta(type = u32)]
    pub xp_gained: i64,
    pub levels_gained: i32,
}

#[derive(Serialize, specta::Type)]
pub struct FarmingItemRecord {
    pub item_name: String,
    pub net_quantity: i32,
}

#[derive(Serialize, specta::Type)]
pub struct FarmingFavorRecord {
    pub npc_key: String,
    pub npc_name: String,
    pub delta: f64,
}

#[derive(Serialize, specta::Type)]
pub struct FarmingKillRecord {
    pub enemy_name: String,
    pub kill_count: i32,
}

#[derive(Serialize, specta::Type)]
pub struct HistoricalFarmingSession {
    #[specta(type = u32)]
    pub id: i64,
    pub name: String,
    pub notes: String,
    pub start_time: String,
    pub end_time: Option<String>,
    #[specta(type = u32)]
    pub elapsed_seconds: i64,
    #[specta(type = u32)]
    pub total_paused_seconds: i64,
    #[specta(type = u32)]
    pub vendor_gold: i64,
    pub created_at: String,
    pub character_name: Option<String>,
    pub server_name: Option<String>,
    pub skills: Vec<FarmingSkillRecord>,
    pub items: Vec<FarmingItemRecord>,
    pub favors: Vec<FarmingFavorRecord>,
    pub kills: Vec<FarmingKillRecord>,
}

// ── Commands ────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn save_farming_session(
    db: State<'_, DbPool>,
    input: SaveFarmingSessionInput,
) -> Result<i64, String> {
    let mut conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let conn = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;
    let id = save_farming_session_impl(&conn, &input)?;
    conn.commit()
        .map_err(|e| format!("Failed to commit transaction: {e}"))?;
    Ok(id)
}

/// Core save/upsert logic, separated from Tauri managed state so it can be
/// unit-tested against an in-memory connection.
fn save_farming_session_impl(
    conn: &rusqlite::Connection,
    input: &SaveFarmingSessionInput,
) -> Result<i64, String> {
    // Upsert the session row. When updating an existing row (periodic auto-save
    // of an active session) we refresh its columns and clear the child rows so
    // they can be rewritten from the current snapshot — no double-counting.
    // The attributing character is fixed at insert: a session's owner never
    // changes mid-session, so the update arm refreshes snapshot columns only.
    let session_id = if let Some(existing_id) = input.session_id {
        let affected = conn
            .execute(
                "UPDATE farming_sessions
                 SET name = ?1, notes = ?2, start_time = ?3, end_time = ?4,
                     elapsed_seconds = ?5, total_paused_seconds = ?6, vendor_gold = ?7
                 WHERE id = ?8",
                rusqlite::params![
                    input.name,
                    input.notes,
                    input.start_time,
                    input.end_time,
                    input.elapsed_seconds,
                    input.total_paused_seconds,
                    input.vendor_gold,
                    existing_id,
                ],
            )
            .map_err(|e| format!("Failed to update farming session: {e}"))?;

        if affected == 0 {
            return Err(format!("Farming session {existing_id} not found"));
        }

        for table in [
            "farming_session_skills",
            "farming_session_items",
            "farming_session_favors",
            "farming_session_kills",
        ] {
            conn.execute(
                &format!("DELETE FROM {table} WHERE session_id = ?1"),
                rusqlite::params![existing_id],
            )
            .map_err(|e| format!("Failed to clear {table}: {e}"))?;
        }

        existing_id
    } else {
        conn.execute(
            "INSERT INTO farming_sessions (name, notes, start_time, end_time, elapsed_seconds, total_paused_seconds, vendor_gold, character_name, server_name)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                input.name,
                input.notes,
                input.start_time,
                input.end_time,
                input.elapsed_seconds,
                input.total_paused_seconds,
                input.vendor_gold,
                input.character_name,
                input.server_name,
            ],
        ).map_err(|e| format!("Failed to save farming session: {e}"))?;

        conn.last_insert_rowid()
    };

    // Insert skill records
    for skill in &input.skills {
        conn.execute(
            "INSERT INTO farming_session_skills (session_id, skill_id, skill_name, xp_gained, levels_gained)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![session_id, skill.skill_id, skill.skill_name, skill.xp_gained, skill.levels_gained],
        ).map_err(|e| format!("Failed to save farming skill: {e}"))?;
    }

    // Insert item records
    for item in &input.items {
        conn.execute(
            "INSERT INTO farming_session_items (session_id, item_name, net_quantity)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![session_id, item.item_name, item.net_quantity],
        )
        .map_err(|e| format!("Failed to save farming item: {e}"))?;
    }

    // Insert favor records
    for favor in &input.favors {
        conn.execute(
            "INSERT INTO farming_session_favors (session_id, npc_key, npc_name, delta)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![session_id, favor.npc_key, favor.npc_name, favor.delta],
        )
        .map_err(|e| format!("Failed to save farming favor: {e}"))?;
    }

    // Insert kill records
    for kill in &input.kills {
        conn.execute(
            "INSERT INTO farming_session_kills (session_id, enemy_name, kill_count)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![session_id, kill.enemy_name, kill.kill_count],
        )
        .map_err(|e| format!("Failed to save farming kill: {e}"))?;
    }

    Ok(session_id)
}

#[tauri::command]
pub fn get_farming_sessions(
    db: State<'_, DbPool>,
    limit: Option<usize>,
    character_name: Option<String>,
    server_name: Option<String>,
) -> Result<Vec<HistoricalFarmingSession>, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    let limit = limit.unwrap_or(50) as i64;
    get_farming_sessions_impl(
        &conn,
        limit,
        character_name.as_deref(),
        server_name.as_deref(),
    )
}

/// Core read logic, separated from Tauri managed state so it can be unit-tested
/// against an in-memory connection (same shape as `save_farming_session_impl`).
/// A `None` filter disables that predicate (current behavior). A `Some` filter
/// matches the requested value OR NULL, so legacy unattributed rows stay
/// visible to every character; empty result is an empty vec, never an error.
fn get_farming_sessions_impl<C: DbRead + ?Sized>(
    conn: &C,
    limit: i64,
    character_name: Option<&str>,
    server_name: Option<&str>,
) -> Result<Vec<HistoricalFarmingSession>, String> {
    // Fetch session rows
    let mut stmt = conn
        .prepare(
            "SELECT id, name, notes, start_time, end_time, elapsed_seconds,
                total_paused_seconds, vendor_gold, datetime(created_at) as created_at,
                character_name, server_name
         FROM farming_sessions
         WHERE (?1 IS NULL OR character_name IS NULL OR character_name = ?1)
           AND (?2 IS NULL OR server_name IS NULL OR server_name = ?2)
         ORDER BY created_at DESC
         LIMIT ?3",
        )
        .map_err(|e| format!("Failed to prepare query: {e}"))?;

    let session_rows = stmt
        .query_map(
            rusqlite::params![character_name, server_name, limit],
            |row| {
                Ok(HistoricalFarmingSession {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    notes: row.get(2)?,
                    start_time: row.get(3)?,
                    end_time: row.get(4)?,
                    elapsed_seconds: row.get(5)?,
                    total_paused_seconds: row.get(6)?,
                    vendor_gold: row.get(7)?,
                    created_at: row.get(8)?,
                    character_name: row.get(9)?,
                    server_name: row.get(10)?,
                    skills: Vec::new(),
                    items: Vec::new(),
                    favors: Vec::new(),
                    kills: Vec::new(),
                })
            },
        )
        .map_err(|e| format!("Query failed: {e}"))?;

    let mut sessions: Vec<HistoricalFarmingSession> = Vec::new();
    for row in session_rows {
        sessions.push(row.map_err(|e| format!("Row parse error: {e}"))?);
    }

    // Fill in children for each session
    for session in &mut sessions {
        // Skills
        let mut skill_stmt = conn.prepare(
            "SELECT skill_id, skill_name, xp_gained, levels_gained FROM farming_session_skills WHERE session_id = ?1"
        ).map_err(|e| format!("Failed to prepare skill query: {e}"))?;

        let skill_rows = skill_stmt
            .query_map([session.id], |row| {
                Ok(FarmingSkillRecord {
                    skill_id: row.get(0)?,
                    skill_name: row.get(1)?,
                    xp_gained: row.get(2)?,
                    levels_gained: row.get(3)?,
                })
            })
            .map_err(|e| format!("Skill query failed: {e}"))?;

        for row in skill_rows {
            session
                .skills
                .push(row.map_err(|e| format!("Skill row error: {e}"))?);
        }

        // Items
        let mut item_stmt = conn.prepare(
            "SELECT item_name, net_quantity FROM farming_session_items WHERE session_id = ?1 ORDER BY net_quantity DESC"
        ).map_err(|e| format!("Failed to prepare item query: {e}"))?;

        let item_rows = item_stmt
            .query_map([session.id], |row| {
                Ok(FarmingItemRecord {
                    item_name: row.get(0)?,
                    net_quantity: row.get(1)?,
                })
            })
            .map_err(|e| format!("Item query failed: {e}"))?;

        for row in item_rows {
            session
                .items
                .push(row.map_err(|e| format!("Item row error: {e}"))?);
        }

        // Favors
        let mut favor_stmt = conn
            .prepare(
                "SELECT npc_key, npc_name, delta FROM farming_session_favors WHERE session_id = ?1",
            )
            .map_err(|e| format!("Failed to prepare favor query: {e}"))?;

        let favor_rows = favor_stmt
            .query_map([session.id], |row| {
                Ok(FarmingFavorRecord {
                    npc_key: row.get(0)?,
                    npc_name: row.get(1)?,
                    delta: row.get(2)?,
                })
            })
            .map_err(|e| format!("Favor query failed: {e}"))?;

        for row in favor_rows {
            session
                .favors
                .push(row.map_err(|e| format!("Favor row error: {e}"))?);
        }

        // Kills
        let mut kill_stmt = conn
            .prepare(
                "SELECT enemy_name, kill_count FROM farming_session_kills WHERE session_id = ?1 ORDER BY kill_count DESC",
            )
            .map_err(|e| format!("Failed to prepare kill query: {e}"))?;

        let kill_rows = kill_stmt
            .query_map([session.id], |row| {
                Ok(FarmingKillRecord {
                    enemy_name: row.get(0)?,
                    kill_count: row.get(1)?,
                })
            })
            .map_err(|e| format!("Kill query failed: {e}"))?;

        for row in kill_rows {
            session
                .kills
                .push(row.map_err(|e| format!("Kill row error: {e}"))?);
        }
    }

    Ok(sessions)
}

#[tauri::command]
pub fn update_farming_session(
    db: State<'_, DbPool>,
    session_id: i64,
    name: String,
    notes: String,
) -> Result<(), String> {
    let conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;

    conn.execute(
        "UPDATE farming_sessions SET name = ?1, notes = ?2 WHERE id = ?3",
        rusqlite::params![name, notes, session_id],
    )
    .map_err(|e| format!("Failed to update farming session: {e}"))?;

    Ok(())
}

#[tauri::command]
pub fn delete_farming_session(db: State<'_, DbPool>, session_id: i64) -> Result<(), String> {
    let conn = db
        .get_write()
        .map_err(|e| format!("Database connection error: {e}"))?;

    conn.execute("DELETE FROM farming_sessions WHERE id = ?1", [session_id])
        .map_err(|e| format!("Failed to delete farming session: {e}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::run_migrations;
    use rusqlite::Connection;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        run_migrations(&conn, None).unwrap();
        conn
    }

    fn input_with(
        session_id: Option<i64>,
        kills: Vec<(&str, i32)>,
        items: Vec<(&str, i32)>,
    ) -> SaveFarmingSessionInput {
        SaveFarmingSessionInput {
            session_id,
            name: "Test Session".into(),
            notes: String::new(),
            start_time: "12:00:00".into(),
            end_time: None,
            elapsed_seconds: 600,
            character_name: None,
            server_name: None,
            total_paused_seconds: 0,
            vendor_gold: 0,
            skills: Vec::new(),
            items: items
                .into_iter()
                .map(|(item_name, net_quantity)| FarmingItemInput {
                    item_name: item_name.into(),
                    net_quantity,
                })
                .collect(),
            favors: Vec::new(),
            kills: kills
                .into_iter()
                .map(|(enemy_name, kill_count)| FarmingKillInput {
                    enemy_name: enemy_name.into(),
                    kill_count,
                })
                .collect(),
        }
    }

    fn session_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM farming_sessions", [], |r| r.get(0))
            .unwrap()
    }

    fn kill_count(conn: &Connection, id: i64, enemy: &str) -> i64 {
        conn.query_row(
            "SELECT COALESCE(SUM(kill_count), 0) FROM farming_session_kills WHERE session_id = ?1 AND enemy_name = ?2",
            rusqlite::params![id, enemy],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn item_row_count(conn: &Connection, id: i64) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM farming_session_items WHERE session_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// The periodic auto-save must update the same row in place and *replace*
    /// child rows from the fresh snapshot — never insert a duplicate session and
    /// never double-count progressively growing tallies.
    #[test]
    fn upsert_updates_in_place_and_replaces_children() {
        let conn = setup();

        // First auto-save (no id) inserts a new row.
        let id = save_farming_session_impl(
            &conn,
            &input_with(None, vec![("Goblin", 5)], vec![("Gold Coin", 10)]),
        )
        .unwrap();
        assert_eq!(session_count(&conn), 1);
        assert_eq!(kill_count(&conn, id, "Goblin"), 5);
        assert_eq!(item_row_count(&conn, id), 1);

        // Second auto-save (same id) with grown tallies updates the SAME row.
        let id2 = save_farming_session_impl(
            &conn,
            &input_with(
                Some(id),
                vec![("Goblin", 8)],
                vec![("Gold Coin", 10), ("Bone", 3)],
            ),
        )
        .unwrap();

        assert_eq!(id2, id, "upsert must return the same row id");
        assert_eq!(session_count(&conn), 1, "no duplicate session row created");
        assert_eq!(
            kill_count(&conn, id, "Goblin"),
            8,
            "kills replaced with the fresh snapshot, not summed (no double-count)"
        );
        assert_eq!(
            item_row_count(&conn, id),
            2,
            "items replaced with the fresh snapshot"
        );
    }

    /// Auto-saving against an id that no longer exists (e.g. the row was deleted)
    /// must error rather than silently create a mismatched row.
    #[test]
    fn upsert_with_unknown_id_errors() {
        let conn = setup();
        let result =
            save_farming_session_impl(&conn, &input_with(Some(99999), vec![("Goblin", 1)], vec![]));
        assert!(
            result.is_err(),
            "updating a non-existent session should error"
        );
    }

    fn input_for_character(character: &str, server: &str) -> SaveFarmingSessionInput {
        let mut input = input_with(None, vec![], vec![]);
        input.character_name = Some(character.into());
        input.server_name = Some(server.into());
        input
    }

    /// A save carrying a character must persist the attribution on the row.
    #[test]
    fn save_with_character_is_attributed() {
        let conn = setup();
        let id =
            save_farming_session_impl(&conn, &input_for_character("Alice", "TestServer")).unwrap();
        let sessions = get_farming_sessions_impl(&conn, 50, None, None).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, id);
        assert_eq!(sessions[0].character_name.as_deref(), Some("Alice"));
        assert_eq!(sessions[0].server_name.as_deref(), Some("TestServer"));
    }

    /// NULL-legacy rule: rows saved without a character stay visible under any
    /// filter, while another character's attributed rows stay excluded.
    #[test]
    fn legacy_null_row_visible_under_any_character_filter() {
        let conn = setup();
        save_farming_session_impl(&conn, &input_with(None, vec![], vec![])).unwrap();
        save_farming_session_impl(&conn, &input_for_character("Bob", "TestServer")).unwrap();

        let unfiltered = get_farming_sessions_impl(&conn, 50, None, None).unwrap();
        assert_eq!(unfiltered.len(), 2, "no filter returns every row");

        let alice =
            get_farming_sessions_impl(&conn, 50, Some("Alice"), Some("TestServer")).unwrap();
        assert_eq!(
            alice.len(),
            1,
            "legacy NULL row visible under any character"
        );
        assert_eq!(alice[0].character_name, None);

        let bob = get_farming_sessions_impl(&conn, 50, Some("Bob"), Some("TestServer")).unwrap();
        assert_eq!(bob.len(), 2, "own rows plus legacy NULL rows");
    }
}

// ── Specta schema export (TODO.md:113 shared schema contract) ───────────────
// `farming` IPC payload shapes derive `specta::Type` so
// `src/types/farming.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test farming_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<FarmingSkillInput>()
        .register::<FarmingItemInput>()
        .register::<FarmingFavorInput>()
        .register::<FarmingKillInput>()
        .register::<SaveFarmingSessionInput>()
        .register::<FarmingSkillRecord>()
        .register::<FarmingItemRecord>()
        .register::<FarmingFavorRecord>()
        .register::<FarmingKillRecord>()
        .register::<HistoricalFarmingSession>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/farming.specta.ts` must equal
    /// what `export_bindings` derives from the `farming` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test farming_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_farming_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/farming.specta.ts",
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
