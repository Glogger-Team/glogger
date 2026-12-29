use serde::Serialize;
use tauri::State;

use crate::cdn_commands::GameDataState;
use crate::db::DbPool;

#[derive(Debug, Serialize, Clone, Default, specta::Type)]
pub struct QuestLastCompletion {
    #[specta(type = u32)]
    pub quest_id: i64,
    pub quest_internal_name: Option<String>,
    pub quest_name: Option<String>,
    pub last_completed_at: String,
}

/// Pure DB read: last completion timestamp per quest for one character/server.
/// Returns one row per `quest_id` (latest `completed_at` wins).
pub fn quest_last_completions_for<C: crate::db::DbRead + ?Sized>(
    conn: &C,
    character_name: &str,
    server_name: &str,
) -> Result<Vec<(i64, Option<String>, String)>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT quest_id, quest_name, MAX(completed_at) as last_completed_at
         FROM quest_completions
         WHERE character_name = ?1 AND server_name = ?2
         GROUP BY quest_id
         ORDER BY last_completed_at DESC",
    )?;
    let rows = stmt.query_map(rusqlite::params![character_name, server_name], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    rows.collect()
}

/// Map DB rows to IPC rows, resolving `quest_<id>` through the CDN quests map.
fn map_last_completions(
    rows: Vec<(i64, Option<String>, String)>,
    game_data: &crate::game_data::GameData,
) -> Vec<QuestLastCompletion> {
    rows.into_iter()
        .map(|(quest_id, quest_name, last_completed_at)| {
            let quest_internal_name = game_data
                .quests
                .get(&format!("quest_{quest_id}"))
                .map(|q| q.internal_name.clone());
            QuestLastCompletion {
                quest_id,
                quest_internal_name,
                quest_name,
                last_completed_at,
            }
        })
        .collect()
}

#[tauri::command]
pub async fn get_quest_last_completions(
    db: State<'_, DbPool>,
    game_data: State<'_, GameDataState>,
    character_name: String,
    server_name: String,
) -> Result<Vec<QuestLastCompletion>, String> {
    let rows = {
        let conn = db
            .get()
            .map_err(|e| format!("Database connection error: {e}"))?;
        quest_last_completions_for(&conn, &character_name, &server_name)
            .map_err(|e| format!("Query failed: {e}"))?
    };

    let gd = game_data.read().await;
    Ok(map_last_completions(rows, &gd))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::run_migrations;
    use rusqlite::Connection;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory db");
        run_migrations(&conn, None).expect("migrations");
        conn
    }

    #[test]
    fn last_completion_groups_by_quest_and_character() {
        let conn = setup();
        conn.execute(
            "INSERT INTO quest_completions (character_name, server_name, completed_at, quest_id, quest_name, source_line_id)
             VALUES ('Hero', 'ServerA', '2026-01-01 10:00:00', 10052, 'A Quest', 'line-1')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO quest_completions (character_name, server_name, completed_at, quest_id, quest_name, source_line_id)
             VALUES ('Hero', 'ServerA', '2026-02-01 10:00:00', 10052, 'A Quest', 'line-2')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO quest_completions (character_name, server_name, completed_at, quest_id, quest_name, source_line_id)
             VALUES ('Hero', 'ServerA', '2026-01-15 10:00:00', 20001, 'Other', 'line-3')",
            [],
        )
        .unwrap();
        // Different character — must not leak.
        conn.execute(
            "INSERT INTO quest_completions (character_name, server_name, completed_at, quest_id, quest_name, source_line_id)
             VALUES ('Alt', 'ServerA', '2026-03-01 10:00:00', 10052, 'A Quest', 'line-4')",
            [],
        )
        .unwrap();

        let rows = quest_last_completions_for(&conn, "Hero", "ServerA").unwrap();
        assert_eq!(rows.len(), 2);
        // Ordered by last_completed_at DESC.
        assert_eq!(rows[0].0, 10052);
        assert_eq!(rows[0].2, "2026-02-01 10:00:00");
        assert_eq!(rows[1].0, 20001);
        assert_eq!(rows[1].2, "2026-01-15 10:00:00");
    }

    #[test]
    fn last_completion_empty_when_none() {
        let conn = setup();
        let rows = quest_last_completions_for(&conn, "Nobody", "ServerA").unwrap();
        assert!(rows.is_empty());
    }

    #[test]
    fn last_completion_scopes_same_character_by_server() {
        let conn = setup();
        for (server, ts) in [
            ("ServerA", "2026-01-01 10:00:00"),
            ("ServerB", "2026-03-01 10:00:00"),
        ] {
            conn.execute(
                "INSERT INTO quest_completions (character_name, server_name, completed_at, quest_id, quest_name, source_line_id)
                 VALUES ('Hero', ?1, ?2, 10052, 'A Quest', ?3)",
                rusqlite::params![server, ts, format!("line-{server}")],
            )
            .unwrap();
        }

        let server_a = quest_last_completions_for(&conn, "Hero", "ServerA").unwrap();
        assert_eq!(
            server_a,
            vec![(
                10052,
                Some("A Quest".to_string()),
                "2026-01-01 10:00:00".to_string()
            )]
        );
        let server_b = quest_last_completions_for(&conn, "Hero", "ServerB").unwrap();
        assert_eq!(
            server_b,
            vec![(
                10052,
                Some("A Quest".to_string()),
                "2026-03-01 10:00:00".to_string()
            )]
        );
    }

    #[test]
    fn last_completion_maps_quest_key_to_cdn_internal_name() {
        let conn = setup();
        conn.execute(
            "INSERT INTO quest_completions (character_name, server_name, completed_at, quest_id, quest_name, source_line_id)
             VALUES ('Hero', 'ServerA', '2026-02-01 10:00:00', 10052, 'A Quest', 'line-1')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO quest_completions (character_name, server_name, completed_at, quest_id, quest_name, source_line_id)
             VALUES ('Hero', 'ServerA', '2026-01-15 10:00:00', 20001, 'Other', 'line-2')",
            [],
        )
        .unwrap();

        let rows = quest_last_completions_for(&conn, "Hero", "ServerA").unwrap();
        let mut game_data = crate::game_data::GameData::empty();
        game_data.quests.insert(
            "quest_10052".to_string(),
            crate::game_data::QuestInfo {
                internal_name: "Quest_CDN_A".to_string(),
                raw: serde_json::json!({"InternalName": "Quest_CDN_A"}),
            },
        );

        let mapped = map_last_completions(rows, &game_data);
        assert_eq!(mapped.len(), 2);
        assert_eq!(mapped[0].quest_id, 10052);
        assert_eq!(
            mapped[0].quest_internal_name.as_deref(),
            Some("Quest_CDN_A")
        );
        assert_eq!(mapped[0].quest_name.as_deref(), Some("A Quest"));
        assert_eq!(mapped[0].last_completed_at, "2026-02-01 10:00:00");
        assert_eq!(mapped[1].quest_id, 20001);
        assert_eq!(mapped[1].quest_internal_name, None);
        assert_eq!(mapped[1].quest_name.as_deref(), Some("Other"));
    }
}

// ── Specta schema export (shared schema contract) ───────────────
// `quest` IPC payload shapes derive `specta::Type` so
// `src/types/quest.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test quest_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default().register::<QuestLastCompletion>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/quest.specta.ts` must equal
    /// what `export_bindings` derives from the `quest` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test quest_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_quest_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/types/quest.specta.ts",);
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
