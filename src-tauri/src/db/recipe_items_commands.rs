//! Per-character "kept on purpose" recipe item ids.
//!
//! Stored in SQLite (v109) so the existing character rename/delete lifecycle
//! carries them with the identity. No settings-save gating is involved.

use super::{DbPool, DbRead};
use crate::settings::SettingsManager;
use rusqlite::{Connection, TransactionBehavior};
use std::sync::Arc;
use tauri::State;

const LEGACY_PREFIX: &str = "dashboard.recipe-items-known.hidden:";

fn validate_identity(character_name: &str, server_name: &str) -> Result<(), String> {
    if character_name.trim().is_empty() || server_name.trim().is_empty() {
        return Err("Character and server must not be blank".to_string());
    }
    Ok(())
}

/// Escapes '%' then '@' — the key shape the view-pref writer shipped.
fn escape_identity_part(value: &str) -> String {
    value.replace('%', "%25").replace('@', "%40")
}

/// The on-disk keys this feature wrote for ONE identity. The original raw key
/// is only safe when neither part contains a delimiter; otherwise it can name
/// a different identity's key and must never be deleted.
fn legacy_keys(character: &str, server: &str) -> Vec<String> {
    let escaped = format!(
        "{LEGACY_PREFIX}{}@{}",
        escape_identity_part(character),
        escape_identity_part(server)
    );
    let plain = format!("{character}@{server}");
    let unambiguous =
        plain.split('@').count() == 2 && !character.contains('%') && !server.contains('%');
    let raw = format!("{LEGACY_PREFIX}{plain}");
    if !unambiguous || escaped == raw {
        vec![escaped]
    } else {
        vec![escaped, raw]
    }
}

fn get_hidden_in_conn(
    conn: &impl DbRead,
    character_name: &str,
    server_name: &str,
) -> Result<Vec<i64>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT item_id FROM recipe_items_hidden
             WHERE character_name = ?1 AND server_name = ?2 ORDER BY item_id",
        )
        .map_err(|e| format!("Failed to prepare hidden recipe items query: {e}"))?;
    let rows = stmt
        .query_map([character_name, server_name], |row| row.get(0))
        .map_err(|e| format!("Query failed: {e}"))?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row.map_err(|e| format!("Row parse error: {e}"))?);
    }
    Ok(ids)
}

fn set_hidden_in_conn(
    conn: &mut Connection,
    character_name: &str,
    server_name: &str,
    item_ids: &[i64],
) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;
    tx.execute(
        "DELETE FROM recipe_items_hidden WHERE character_name = ?1 AND server_name = ?2",
        rusqlite::params![character_name, server_name],
    )
    .map_err(|e| format!("Failed to clear hidden recipe items: {e}"))?;
    {
        let mut stmt = tx
            .prepare(
                "INSERT OR IGNORE INTO recipe_items_hidden (character_name, server_name, item_id)
                 VALUES (?1, ?2, ?3)",
            )
            .map_err(|e| format!("Failed to prepare hidden recipe items insert: {e}"))?;
        for item_id in item_ids {
            stmt.execute(rusqlite::params![character_name, server_name, item_id])
                .map_err(|e| format!("Failed to store hidden recipe item: {e}"))?;
        }
    }
    tx.commit().map_err(|e| format!("Failed to commit: {e}"))
}

fn migrate_hidden_in_conn(
    conn: &mut Connection,
    character_name: &str,
    server_name: &str,
    item_ids: &[i64],
) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;
    {
        let mut stmt = tx
            .prepare(
                "INSERT OR IGNORE INTO recipe_items_hidden
                     (character_name, server_name, item_id)
                 VALUES (?1, ?2, ?3)",
            )
            .map_err(|e| format!("Failed to prepare legacy hidden items insert: {e}"))?;
        for item_id in item_ids {
            stmt.execute(rusqlite::params![character_name, server_name, item_id])
                .map_err(|e| format!("Failed to migrate hidden recipe item: {e}"))?;
        }
    }
    tx.commit().map_err(|e| format!("Failed to commit: {e}"))
}

/// Delete only this identity's legacy keys. `update_with` writes to disk before
/// publishing, so an error here reaches the caller instead of being swallowed.
fn purge_legacy_settings(
    settings_manager: &SettingsManager,
    character: &str,
    server: &str,
) -> Result<(), String> {
    let keys = legacy_keys(character, server);
    settings_manager.update_with(move |settings| {
        let Some(prefs) = settings
            .view_preferences
            .as_mut()
            .and_then(|value| value.as_object_mut())
        else {
            return false;
        };
        let mut removed = false;
        for key in &keys {
            if prefs.remove(key).is_some() {
                removed = true;
            }
        }
        removed
    })?;
    Ok(())
}

#[tauri::command]
pub fn get_hidden_recipe_item_ids(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
) -> Result<Vec<i64>, String> {
    validate_identity(&character_name, &server_name)?;
    let conn = db.get().map_err(|e| e.to_string())?;
    get_hidden_in_conn(&conn, &character_name, &server_name)
}

#[tauri::command]
pub fn set_hidden_recipe_item_ids(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    item_ids: Vec<i64>,
) -> Result<(), String> {
    validate_identity(&character_name, &server_name)?;
    let mut conn = db.get_write().map_err(|e| e.to_string())?;
    set_hidden_in_conn(&mut conn, &character_name, &server_name, &item_ids)
}

/// One-time migration from legacy settings.json viewPreferences keys.
/// Inserts without wiping ids already written by the widget; the keys are
/// removed from settings only after the insert and a successful disk write.
#[tauri::command]
pub fn migrate_legacy_hidden_recipe_items(
    db: State<'_, DbPool>,
    settings_manager: State<'_, Arc<SettingsManager>>,
    character_name: String,
    server_name: String,
    item_ids: Vec<i64>,
) -> Result<(), String> {
    validate_identity(&character_name, &server_name)?;
    {
        let mut conn = db.get_write().map_err(|e| e.to_string())?;
        migrate_hidden_in_conn(&mut conn, &character_name, &server_name, &item_ids)?;
    }
    purge_legacy_settings(&settings_manager, &character_name, &server_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        conn
    }

    #[test]
    fn set_replaces_all_ids_and_dedupes_input() {
        let mut conn = setup();
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, 2, 2]).unwrap();
        assert_eq!(
            get_hidden_in_conn(&conn, "Alice", "Server").unwrap(),
            [1, 2]
        );
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[3]).unwrap();
        assert_eq!(get_hidden_in_conn(&conn, "Alice", "Server").unwrap(), [3]);
        assert!(
            get_hidden_in_conn(&conn, "Bob", "Server")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn migration_is_idempotent_and_keeps_widget_writes() {
        let mut conn = setup();
        migrate_hidden_in_conn(&mut conn, "Alice", "Server", &[7, 7]).unwrap();
        migrate_hidden_in_conn(&mut conn, "Alice", "Server", &[7, 8]).unwrap();
        assert_eq!(
            get_hidden_in_conn(&conn, "Alice", "Server").unwrap(),
            [7, 8]
        );
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[9]).unwrap();
        migrate_hidden_in_conn(&mut conn, "Alice", "Server", &[7]).unwrap();
        assert_eq!(
            get_hidden_in_conn(&conn, "Alice", "Server").unwrap(),
            [7, 9]
        );
        assert!(
            get_hidden_in_conn(&conn, "Bob", "Server")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn legacy_keys_never_target_another_identity() {
        let plain = legacy_keys("Bob", "Server");
        assert_eq!(plain, vec![format!("{LEGACY_PREFIX}Bob@Server")]);
        let escaped = legacy_keys("A@B", "Server");
        assert_eq!(escaped, vec![format!("{LEGACY_PREFIX}A%40B@Server")]);
        // A raw key with '%' could be another identity's escaped key.
        assert!(!legacy_keys("A%25B", "Server").contains(&format!("{LEGACY_PREFIX}A%25B@Server")));
    }

    #[test]
    fn blank_identity_is_rejected() {
        assert!(validate_identity("", "Server").is_err());
        assert!(validate_identity("Alice", "  ").is_err());
        assert!(validate_identity("Alice", "Server").is_ok());
    }
}
