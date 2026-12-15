//! Per-character "kept on purpose" recipe item ids.
//!
//! Stored in SQLite (v109) so the existing character rename/delete lifecycle
//! carries them with the identity. No settings-save gating is involved.

use super::{DbPool, DbRead};
use crate::settings::SettingsManager;
use rusqlite::{Connection, TransactionBehavior};
use serde_json::Map as JsonMap;
use serde_json::Value as JsonValue;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::State;

const LEGACY_PREFIX: &str = "dashboard.recipe-items-known.hidden:";

type LegacyGroups = HashMap<(String, String), Vec<i64>>;

fn validate_identity(character_name: &str, server_name: &str) -> Result<(), String> {
    if character_name.trim().is_empty() || server_name.trim().is_empty() {
        return Err("Character and server must not be blank".to_string());
    }
    Ok(())
}

/// Reverse of the shipped view-pref escaping: '%40' then '%25', so a literal
/// '%40' (escaped as '%2540') survives correctly.
fn unescape_identity_part(value: &str) -> String {
    value.replace("%40", "@").replace("%25", "%")
}

/// Collect every legacy key into per-identity id lists. Malformed or empty
/// values are left in place rather than purged as if they were migrated.
fn collect_legacy_hidden(prefs: &JsonMap<String, JsonValue>) -> (LegacyGroups, Vec<String>) {
    let mut by_identity: LegacyGroups = HashMap::new();
    let mut keys = Vec::new();
    for (key, value) in prefs {
        let Some(rest) = key.strip_prefix(LEGACY_PREFIX) else {
            continue;
        };
        // rsplit_once('@') handles both escaped delimiters and the raw form.
        let Some((character_enc, server_enc)) = rest.rsplit_once('@') else {
            continue;
        };
        let character = unescape_identity_part(character_enc);
        let server = unescape_identity_part(server_enc);
        if character.trim().is_empty() || server.trim().is_empty() {
            continue;
        }
        let ids: Vec<i64> = value
            .as_object()
            .and_then(|object| object.get("hiddenItemIds"))
            .and_then(|ids| ids.as_array())
            .map(|ids| ids.iter().filter_map(|id| id.as_i64()).collect())
            .unwrap_or_default();
        if ids.is_empty() {
            continue;
        }
        by_identity
            .entry((character, server))
            .or_default()
            .extend(ids);
        keys.push(key.clone());
    }
    (by_identity, keys)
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

fn insert_legacy_groups_in_conn(
    conn: &mut Connection,
    groups: &LegacyGroups,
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
        for ((character, server), ids) in groups {
            for item_id in ids {
                stmt.execute(rusqlite::params![character, server, item_id])
                    .map_err(|e| format!("Failed to migrate hidden recipe item: {e}"))?;
            }
        }
    }
    tx.commit().map_err(|e| format!("Failed to commit: {e}"))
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

/// One-time startup migration of the whole legacy key family into SQLite.
/// Runs before any character lifecycle op, so the keys cannot be stranded by
/// a rename/delete that happens before the widget first loads. Only keys whose
/// extraction produced ids are removed; malformed entries are left for retry.
#[tauri::command]
pub fn migrate_all_legacy_hidden_recipe_items(
    db: State<'_, DbPool>,
    settings_manager: State<'_, Arc<SettingsManager>>,
) -> Result<usize, String> {
    let settings = settings_manager.get();
    let Some(prefs) = settings
        .view_preferences
        .as_ref()
        .and_then(|value| value.as_object())
    else {
        return Ok(0);
    };
    let (by_identity, keys) = collect_legacy_hidden(prefs);
    if keys.is_empty() {
        return Ok(0);
    }
    {
        let mut conn = db.get_write().map_err(|e| e.to_string())?;
        insert_legacy_groups_in_conn(&mut conn, &by_identity)?;
    }
    let migrated = keys.len();
    // Disk write before publish: an error here reaches the caller, so keys stay
    // on disk and a later startup retries rather than losing the ids.
    settings_manager.update_with(None, move |settings| {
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
    Ok(migrated)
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
        let mut groups = HashMap::new();
        groups.insert(("Alice".into(), "Server".into()), vec![7, 7]);
        insert_legacy_groups_in_conn(&mut conn, &groups).unwrap();
        groups.insert(("Alice".into(), "Server".into()), vec![7, 8]);
        insert_legacy_groups_in_conn(&mut conn, &groups).unwrap();
        assert_eq!(
            get_hidden_in_conn(&conn, "Alice", "Server").unwrap(),
            [7, 8]
        );
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[9]).unwrap();
        groups.insert(("Alice".into(), "Server".into()), vec![7]);
        insert_legacy_groups_in_conn(&mut conn, &groups).unwrap();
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
    fn ids_are_scoped_by_server_as_well_as_character() {
        let mut conn = setup();
        set_hidden_in_conn(&mut conn, "Alice", "Dreva", &[1]).unwrap();
        set_hidden_in_conn(&mut conn, "Alice", "Sergorn", &[2]).unwrap();
        assert_eq!(get_hidden_in_conn(&conn, "Alice", "Dreva").unwrap(), [1]);
        assert_eq!(get_hidden_in_conn(&conn, "Alice", "Sergorn").unwrap(), [2]);
    }

    #[test]
    fn startup_collects_only_valid_legacy_keys() {
        let mut prefs = JsonMap::new();
        prefs.insert(
            format!("{LEGACY_PREFIX}Bob@Dreva"),
            serde_json::json!({ "hiddenItemIds": [1, 2, 1] }),
        );
        prefs.insert(
            format!("{LEGACY_PREFIX}A%40B@Dreva"),
            serde_json::json!({ "hiddenItemIds": [3] }),
        );
        // Raw key with an '@' inside the character name: only rsplit_once
        // decodes it to the same identity as the escaped key above.
        prefs.insert(
            format!("{LEGACY_PREFIX}A@B@Dreva"),
            serde_json::json!({ "hiddenItemIds": [4] }),
        );
        prefs.insert(
            format!("{LEGACY_PREFIX}Broken@Dreva"),
            serde_json::json!({ "hiddenItemIds": [] }),
        );
        prefs.insert("unrelated.key".to_string(), serde_json::json!({ "x": 1 }));
        let (groups, keys) = collect_legacy_hidden(&prefs);
        assert_eq!(
            groups.get(&("Bob".into(), "Dreva".into())),
            Some(&vec![1, 2, 1])
        );
        assert_eq!(
            groups.get(&("A@B".into(), "Dreva".into())),
            Some(&vec![3, 4])
        );
        assert_eq!(keys.len(), 3);
        assert!(!keys.iter().any(|key| key.contains("Broken")));
    }

    #[test]
    fn set_is_atomic_when_an_insert_fails_mid_batch() {
        let mut conn = setup();
        conn.execute_batch(
            "CREATE TRIGGER fail_bad_item BEFORE INSERT ON recipe_items_hidden
             WHEN NEW.item_id = -1 BEGIN SELECT RAISE(ABORT, 'bad item'); END;",
        )
        .unwrap();
        let result = set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, -1, 2]);
        assert!(result.is_err());
        assert!(
            get_hidden_in_conn(&conn, "Alice", "Server")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn blank_identity_is_rejected() {
        assert!(validate_identity("", "Server").is_err());
        assert!(validate_identity("Alice", "  ").is_err());
        assert!(validate_identity("Alice", "Server").is_ok());
    }
}
