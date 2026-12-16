//! Per-character "kept on purpose" recipe item ids.
//!
//! Stored in SQLite (v109) so the existing character rename/delete lifecycle
//! carries them with the identity. Dev profiles are disposable, so there is no
//! migration from the retired settings.json view-preference keys.

use super::{DbPool, DbRead};
use rusqlite::{Connection, TransactionBehavior};
use tauri::State;

fn validate_identity(character_name: &str, server_name: &str) -> Result<(), String> {
    if character_name.trim().is_empty() || server_name.trim().is_empty() {
        return Err("Character and server must not be blank".to_string());
    }
    Ok(())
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
    // Validate inside the write transaction so a concurrent delete/creation
    // cannot make a reader-then-writer check stale, and reject bad ids.
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM user_characters
                       WHERE character_name = ?1 AND server_name = ?2)
                OR EXISTS(SELECT 1 FROM game_state_inventory
                       WHERE character_name = ?1 AND server_name = ?2)",
            rusqlite::params![character_name, server_name],
            |row| row.get(0),
        )
        .map_err(|e| format!("Failed to look up character: {e}"))?;
    if !exists {
        return Err(format!(
            "Unknown character: {character_name} on {server_name}"
        ));
    }
    if item_ids.iter().any(|id| *id < 0) {
        return Err("hidden item ids must be non-negative".to_string());
    }
    // Positive ids must exist in the CDN catalog; check before any delete so a
    // bad id leaves the previous hidden set untouched.
    let mut missing: Vec<i64> = Vec::new();
    {
        let mut exists_stmt = tx
            .prepare("SELECT EXISTS(SELECT 1 FROM items WHERE id = ?1)")
            .map_err(|e| format!("Failed to prepare item lookup: {e}"))?;
        for item_id in item_ids.iter().copied().filter(|id| *id > 0) {
            if missing.contains(&item_id) {
                continue;
            }
            let known: bool = exists_stmt
                .query_row(rusqlite::params![item_id], |row| row.get(0))
                .map_err(|e| format!("Failed to look up item {item_id}: {e}"))?;
            if !known {
                missing.push(item_id);
            }
        }
    }
    if !missing.is_empty() {
        missing.sort_unstable();
        let listed = missing
            .iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!("Unknown recipe item ids: {listed}"));
    }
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
    // Existence and id validation happen inside set_hidden_in_conn's write tx.
    let mut conn = db.get_write().map_err(|e| e.to_string())?;
    set_hidden_in_conn(&mut conn, &character_name, &server_name, &item_ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        for id in [1, 2, 3] {
            conn.execute(
                "INSERT INTO items (id, name, raw_json) VALUES (?1, ?2, '{}')",
                rusqlite::params![id, format!("Item {id}")],
            )
            .unwrap();
        }
        for (character, server) in [
            ("Alice", "Server"),
            ("Bob", "Server"),
            ("Alice", "Dreva"),
            ("Alice", "Sergorn"),
        ] {
            conn.execute(
                "INSERT INTO user_characters (character_name, server_name, source)
                 VALUES (?1, ?2, 'manual')",
                rusqlite::params![character, server],
            )
            .unwrap();
        }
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
    fn ids_are_scoped_by_server_as_well_as_character() {
        let mut conn = setup();
        set_hidden_in_conn(&mut conn, "Alice", "Dreva", &[1]).unwrap();
        set_hidden_in_conn(&mut conn, "Alice", "Sergorn", &[2]).unwrap();
        assert_eq!(get_hidden_in_conn(&conn, "Alice", "Dreva").unwrap(), [1]);
        assert_eq!(get_hidden_in_conn(&conn, "Alice", "Sergorn").unwrap(), [2]);
    }

    #[test]
    fn set_is_atomic_when_an_insert_fails_mid_batch() {
        let mut conn = setup();
        conn.execute_batch(
            "CREATE TRIGGER fail_bad_item BEFORE INSERT ON recipe_items_hidden
             WHEN NEW.item_id = 2 BEGIN SELECT RAISE(ABORT, 'bad item'); END;",
        )
        .unwrap();
        let result = set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, 2, 3]);
        assert!(result.is_err());
        assert!(
            get_hidden_in_conn(&conn, "Alice", "Server")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn negative_item_ids_are_rejected() {
        let mut conn = setup();
        let err = set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, -1]).unwrap_err();
        assert!(err.contains("non-negative"));
    }

    #[test]
    fn unknown_positive_item_id_is_rejected() {
        let mut conn = setup();
        let err = set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, 999, 500]).unwrap_err();
        assert!(err.contains("500"));
        assert!(err.contains("999"));
        assert!(
            get_hidden_in_conn(&conn, "Alice", "Server")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn unknown_positive_id_leaves_previous_rows_untouched() {
        let mut conn = setup();
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, 2]).unwrap();
        let err = set_hidden_in_conn(&mut conn, "Alice", "Server", &[3, 999]).unwrap_err();
        assert!(err.contains("999"));
        assert_eq!(
            get_hidden_in_conn(&conn, "Alice", "Server").unwrap(),
            [1, 2]
        );
    }

    #[test]
    fn unknown_identity_is_rejected() {
        let mut conn = setup();
        assert!(set_hidden_in_conn(&mut conn, "Nobody", "Server", &[1]).is_err());
    }

    #[test]
    fn adopted_identity_with_inventory_rows_is_accepted() {
        let mut conn = setup();
        conn.execute(
            "INSERT INTO game_state_inventory
                (character_name,server_name,instance_id,item_name,item_type_id,stack_size,slot_index,last_confirmed_at,source)
             VALUES ('Adopted','Server',7,'Sword',1,1,0,'2026-01-01','log')",
            [],
        )
        .unwrap();
        assert!(set_hidden_in_conn(&mut conn, "Adopted", "Server", &[1]).is_ok());
        assert_eq!(get_hidden_in_conn(&conn, "Adopted", "Server").unwrap(), [1]);
    }

    #[test]
    fn valid_item_ids_are_accepted() {
        let mut conn = setup();
        assert!(set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, 2, 3]).is_ok());
        assert_eq!(
            get_hidden_in_conn(&conn, "Alice", "Server").unwrap(),
            [1, 2, 3]
        );
    }

    #[test]
    fn blank_identity_is_rejected() {
        assert!(validate_identity("", "Server").is_err());
        assert!(validate_identity("Alice", "  ").is_err());
        assert!(validate_identity("Alice", "Server").is_ok());
    }
}
