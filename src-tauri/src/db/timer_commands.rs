use super::{DbPool, DbRead};
use serde::{Deserialize, Serialize};
use tauri::State;

// ── Output types ────────────────────────────────────────────────────────────

#[derive(Serialize, Clone, Debug, specta::Type)]
pub struct UserTimer {
    #[specta(type = u32)]
    pub id: i64,
    pub character_name: String,
    pub server_name: String,
    pub label: String,
    #[specta(type = u32)]
    pub duration_seconds: i64,
    pub started_at: String,
    pub paused_at: Option<String>,
    pub area_key: Option<String>,
    pub source: String,
    pub client_id: Option<String>,
}

// ── Input types ─────────────────────────────────────────────────────────────

#[derive(Deserialize, specta::Type)]
pub struct SaveTimerInput {
    #[specta(type = Option<u32>)]
    pub id: Option<i64>,
    pub label: String,
    #[specta(type = u32)]
    pub duration_seconds: i64,
    pub started_at: String,
    pub paused_at: Option<String>,
    pub area_key: Option<String>,
    pub source: Option<String>,
    /// Stable frontend-generated idempotency key for inserts. When present,
    /// a lost-IPC retry upserts by (character, server, client_id) instead of
    /// inserting a duplicate row.
    pub client_id: Option<String>,
}

// ── DB helpers ──────────────────────────────────────────────────────────────

fn list_user_timers(
    conn: &impl DbRead,
    character_name: &str,
    server_name: &str,
) -> Result<Vec<UserTimer>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, character_name, server_name, label, duration_seconds, started_at, paused_at, area_key, source, client_id
             FROM user_timers
             WHERE character_name = ?1 AND server_name = ?2
             ORDER BY started_at DESC",
        )
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map([character_name, server_name], |row| {
            Ok(UserTimer {
                id: row.get(0)?,
                character_name: row.get(1)?,
                server_name: row.get(2)?,
                label: row.get(3)?,
                duration_seconds: row.get(4)?,
                started_at: row.get(5)?,
                paused_at: row.get(6)?,
                area_key: row.get(7)?,
                source: row.get(8)?,
                client_id: row.get(9)?,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut timers = Vec::new();
    for row in rows {
        timers.push(row.map_err(|e| e.to_string())?);
    }
    Ok(timers)
}

fn save_user_timer_db(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timer: &SaveTimerInput,
) -> Result<UserTimer, String> {
    let source = timer.source.as_deref().unwrap_or("manual");

    if let Some(id) = timer.id {
        let changed = conn
            .execute(
                "UPDATE user_timers SET label = ?1, duration_seconds = ?2, started_at = ?3, paused_at = ?4, area_key = ?5, source = ?6, client_id = COALESCE(client_id, ?10)
                 WHERE id = ?7 AND character_name = ?8 AND server_name = ?9",
                rusqlite::params![
                    &timer.label,
                    timer.duration_seconds,
                    &timer.started_at,
                    &timer.paused_at,
                    &timer.area_key,
                    source,
                    id,
                    character_name,
                    server_name,
                    &timer.client_id,
                ],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err(format!(
                "user timer {id} not found for {character_name}@{server_name}"
            ));
        }
        let stored_client_id: Option<String> = conn
            .query_row(
                "SELECT client_id FROM user_timers WHERE id = ?1 AND character_name = ?2 AND server_name = ?3",
                rusqlite::params![id, character_name, server_name],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(UserTimer {
            id,
            character_name: character_name.to_string(),
            server_name: server_name.to_string(),
            label: timer.label.clone(),
            duration_seconds: timer.duration_seconds,
            started_at: timer.started_at.clone(),
            paused_at: timer.paused_at.clone(),
            area_key: timer.area_key.clone(),
            source: source.to_string(),
            client_id: stored_client_id,
        })
    } else {
        if let Some(client_id) = timer.client_id.as_deref() {
            conn.execute(
                "INSERT INTO user_timers (character_name, server_name, label, duration_seconds, started_at, paused_at, area_key, source, client_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(character_name, server_name, client_id) WHERE client_id IS NOT NULL
                 DO UPDATE SET label = excluded.label,
                               duration_seconds = excluded.duration_seconds,
                               started_at = excluded.started_at,
                               paused_at = excluded.paused_at,
                               area_key = excluded.area_key,
                               source = excluded.source",
                rusqlite::params![
                    character_name,
                    server_name,
                    &timer.label,
                    timer.duration_seconds,
                    &timer.started_at,
                    &timer.paused_at,
                    &timer.area_key,
                    source,
                    client_id,
                ],
            )
            .map_err(|e| e.to_string())?;
            let id: i64 = conn
                .query_row(
                    "SELECT id FROM user_timers WHERE character_name = ?1 AND server_name = ?2 AND client_id = ?3",
                    rusqlite::params![character_name, server_name, client_id],
                    |row| row.get(0),
                )
                .map_err(|e| e.to_string())?;
            Ok(UserTimer {
                id,
                character_name: character_name.to_string(),
                server_name: server_name.to_string(),
                label: timer.label.clone(),
                duration_seconds: timer.duration_seconds,
                started_at: timer.started_at.clone(),
                paused_at: timer.paused_at.clone(),
                area_key: timer.area_key.clone(),
                source: source.to_string(),
                client_id: Some(client_id.to_string()),
            })
        } else {
            conn.execute(
                "INSERT INTO user_timers (character_name, server_name, label, duration_seconds, started_at, paused_at, area_key, source)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                rusqlite::params![
                    character_name,
                    server_name,
                    &timer.label,
                    timer.duration_seconds,
                    &timer.started_at,
                    &timer.paused_at,
                    &timer.area_key,
                    source,
                ],
            )
            .map_err(|e| e.to_string())?;

            let id = conn.last_insert_rowid();
            Ok(UserTimer {
                id,
                character_name: character_name.to_string(),
                server_name: server_name.to_string(),
                label: timer.label.clone(),
                duration_seconds: timer.duration_seconds,
                started_at: timer.started_at.clone(),
                paused_at: timer.paused_at.clone(),
                area_key: timer.area_key.clone(),
                source: source.to_string(),
                client_id: None,
            })
        }
    }
}

fn delete_user_timer_db(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    id: i64,
) -> Result<(), String> {
    conn.execute(
        "DELETE FROM user_timers WHERE id = ?1 AND character_name = ?2 AND server_name = ?3",
        rusqlite::params![id, character_name, server_name],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// ── Commands ────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn get_user_timers(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
) -> Result<Vec<UserTimer>, String> {
    let conn = db.get().map_err(|e| e.to_string())?;
    list_user_timers(&conn, &character_name, &server_name)
}

#[tauri::command]
pub fn save_user_timer(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    timer: SaveTimerInput,
) -> Result<UserTimer, String> {
    let conn = db.get_write().map_err(|e| e.to_string())?;
    save_user_timer_db(&conn, &character_name, &server_name, &timer)
}

#[tauri::command]
pub fn delete_user_timer(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    id: i64,
) -> Result<(), String> {
    let conn = db.get_write().map_err(|e| e.to_string())?;
    delete_user_timer_db(&conn, &character_name, &server_name, id)
}

// ── Specta schema export (shared schema contract) ───────────────
// `timer` IPC payload shapes derive `specta::Type` so
// `src/types/timer.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test timer_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<UserTimer>()
        .register::<SaveTimerInput>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/timer.specta.ts` must equal
    /// what `export_bindings` derives from the `timer` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test timer_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_timer_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/types/timer.specta.ts",);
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
mod tests {
    use super::*;
    use crate::db::migrations::run_migrations;
    use rusqlite::Connection;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn, None).unwrap();
        conn
    }

    fn input(id: Option<i64>, label: &str) -> SaveTimerInput {
        SaveTimerInput {
            id,
            label: label.to_string(),
            duration_seconds: 60,
            started_at: "2026-12-30 10:00:00".to_string(),
            paused_at: None,
            area_key: None,
            source: Some("manual".to_string()),
            client_id: None,
        }
    }

    #[test]
    fn insert_and_list_are_identity_scoped() {
        let conn = setup();
        let alice =
            save_user_timer_db(&conn, "Alice", "Dreva", &input(None, "Alice timer")).unwrap();
        let bob = save_user_timer_db(&conn, "Bob", "Dreva", &input(None, "Bob timer")).unwrap();
        assert_ne!(alice.id, bob.id);
        assert_eq!(alice.character_name, "Alice");
        assert_eq!(alice.label, "Alice timer");
        assert_eq!(alice.source, "manual");

        let alice_rows = list_user_timers(&conn, "Alice", "Dreva").unwrap();
        assert_eq!(alice_rows.len(), 1);
        assert_eq!(alice_rows[0].id, alice.id);
        let bob_rows = list_user_timers(&conn, "Bob", "Dreva").unwrap();
        assert_eq!(bob_rows.len(), 1);
        assert_eq!(bob_rows[0].id, bob.id);
        assert!(
            list_user_timers(&conn, "Alice", "Other")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn insert_with_client_id_is_idempotent() {
        let conn = setup();
        let mut first = input(None, "Timer");
        first.client_id = Some("temp-1".to_string());
        let a = save_user_timer_db(&conn, "Alice", "Dreva", &first).unwrap();

        let mut retry = input(None, "Timer renamed");
        retry.client_id = Some("temp-1".to_string());
        retry.paused_at = Some("2026-12-30 10:00:30".to_string());
        let b = save_user_timer_db(&conn, "Alice", "Dreva", &retry).unwrap();

        assert_eq!(a.id, b.id, "retry must not create a duplicate row");
        let rows = list_user_timers(&conn, "Alice", "Dreva").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, a.id);
        assert_eq!(rows[0].label, "Timer renamed");
        assert_eq!(rows[0].paused_at.as_deref(), Some("2026-12-30 10:00:30"));
    }

    #[test]
    fn update_rejects_zero_rows_for_other_identity() {
        let conn = setup();
        let alice = save_user_timer_db(&conn, "Alice", "Dreva", &input(None, "Before")).unwrap();

        let mut cross = input(Some(alice.id), "Hijacked");
        cross.paused_at = Some("2026-12-30 10:00:30".to_string());
        let err = save_user_timer_db(&conn, "Bob", "Dreva", &cross).unwrap_err();
        assert!(err.contains("not found"), "unexpected error: {err}");
        let err = save_user_timer_db(
            &conn,
            "Alice",
            "Other",
            &input(Some(alice.id), "Wrong server"),
        )
        .unwrap_err();
        assert!(err.contains("not found"), "unexpected error: {err}");
        let rows = list_user_timers(&conn, "Alice", "Dreva").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, "Before");
        assert_eq!(rows[0].paused_at, None);

        let updated =
            save_user_timer_db(&conn, "Alice", "Dreva", &input(Some(alice.id), "After")).unwrap();
        assert_eq!(updated.id, alice.id);
        assert_eq!(updated.label, "After");
        assert_eq!(
            list_user_timers(&conn, "Alice", "Dreva").unwrap()[0].label,
            "After"
        );
    }

    #[test]
    fn update_by_id_persists_and_returns_stored_client_id() {
        let conn = setup();
        let mut first = input(None, "Timer");
        first.client_id = Some("temp-1".to_string());
        let created = save_user_timer_db(&conn, "Alice", "Dreva", &first).unwrap();
        assert_eq!(created.client_id.as_deref(), Some("temp-1"));

        let mut update = input(Some(created.id), "Timer renamed");
        update.client_id = Some("temp-2".to_string());
        let updated = save_user_timer_db(&conn, "Alice", "Dreva", &update).unwrap();
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.label, "Timer renamed");
        assert_eq!(
            updated.client_id.as_deref(),
            Some("temp-1"),
            "existing client_id must not be overwritten by a different supplied id"
        );

        let rows = list_user_timers(&conn, "Alice", "Dreva").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].client_id.as_deref(), Some("temp-1"));

        // A row with no client_id can adopt one on update.
        let no_client =
            save_user_timer_db(&conn, "Alice", "Dreva", &input(None, "No client")).unwrap();
        assert_eq!(no_client.client_id, None);
        let mut adopt = input(Some(no_client.id), "No client");
        adopt.client_id = Some("adopted".to_string());
        let adopted = save_user_timer_db(&conn, "Alice", "Dreva", &adopt).unwrap();
        assert_eq!(adopted.client_id.as_deref(), Some("adopted"));
    }

    #[test]
    fn delete_is_identity_scoped_and_idempotent() {
        let conn = setup();
        let alice =
            save_user_timer_db(&conn, "Alice", "Dreva", &input(None, "Alice timer")).unwrap();
        let bob = save_user_timer_db(&conn, "Bob", "Dreva", &input(None, "Bob timer")).unwrap();

        delete_user_timer_db(&conn, "Bob", "Dreva", alice.id).unwrap();
        assert_eq!(list_user_timers(&conn, "Alice", "Dreva").unwrap().len(), 1);
        delete_user_timer_db(&conn, "Alice", "Other", alice.id).unwrap();
        assert_eq!(list_user_timers(&conn, "Alice", "Dreva").unwrap().len(), 1);

        delete_user_timer_db(&conn, "Alice", "Dreva", alice.id).unwrap();
        assert!(
            list_user_timers(&conn, "Alice", "Dreva")
                .unwrap()
                .is_empty()
        );
        assert_eq!(list_user_timers(&conn, "Bob", "Dreva").unwrap().len(), 1);
        assert_eq!(
            list_user_timers(&conn, "Bob", "Dreva").unwrap()[0].id,
            bob.id
        );
        delete_user_timer_db(&conn, "Alice", "Dreva", alice.id).unwrap();
    }
}
