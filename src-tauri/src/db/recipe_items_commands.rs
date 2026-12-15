//! Per-character "kept on purpose" recipe item ids.
//!
//! Stored in SQLite (v109) so the existing character rename/delete lifecycle
//! carries them with the identity. No settings-save gating is involved.

use super::DbPool;
use rusqlite::TransactionBehavior;
use tauri::State;

#[tauri::command]
pub fn get_hidden_recipe_item_ids(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
) -> Result<Vec<i64>, String> {
    let conn = db.get().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT item_id FROM recipe_items_hidden
             WHERE character_name = ?1 AND server_name = ?2 ORDER BY item_id",
        )
        .map_err(|e| format!("Failed to prepare hidden recipe items query: {e}"))?;
    let rows = stmt
        .query_map([&character_name, &server_name], |row| row.get(0))
        .map_err(|e| format!("Query failed: {e}"))?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row.map_err(|e| format!("Row parse error: {e}"))?);
    }
    Ok(ids)
}

#[tauri::command]
pub fn set_hidden_recipe_item_ids(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    item_ids: Vec<i64>,
) -> Result<(), String> {
    let mut conn = db.get_write().map_err(|e| e.to_string())?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;
    tx.execute(
        "DELETE FROM recipe_items_hidden WHERE character_name = ?1 AND server_name = ?2",
        rusqlite::params![&character_name, &server_name],
    )
    .map_err(|e| format!("Failed to clear hidden recipe items: {e}"))?;
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO recipe_items_hidden (character_name, server_name, item_id)
                 VALUES (?1, ?2, ?3)",
            )
            .map_err(|e| format!("Failed to prepare hidden recipe items insert: {e}"))?;
        for item_id in item_ids {
            stmt.execute(rusqlite::params![&character_name, &server_name, item_id])
                .map_err(|e| format!("Failed to store hidden recipe item: {e}"))?;
        }
    }
    tx.commit().map_err(|e| format!("Failed to commit: {e}"))
}

/// One-time migration from legacy settings.json viewPreferences keys.
/// Inserts without wiping ids already written by the widget.
#[tauri::command]
pub fn migrate_legacy_hidden_recipe_items(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    item_ids: Vec<i64>,
) -> Result<(), String> {
    let mut conn = db.get_write().map_err(|e| e.to_string())?;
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
            stmt.execute(rusqlite::params![&character_name, &server_name, item_id])
                .map_err(|e| format!("Failed to migrate hidden recipe item: {e}"))?;
        }
    }
    tx.commit().map_err(|e| format!("Failed to commit: {e}"))
}
