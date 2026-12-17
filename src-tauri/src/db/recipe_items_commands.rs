//! Per-character "kept on purpose" recipe item ids.
//!
//! Stored in SQLite (v109) so the existing character rename/delete lifecycle
//! carries them with the identity. Dev profiles are disposable, so there is no
//! migration from the retired settings.json view-preference keys.

use super::{DbPool, DbRead};
use crate::cdn_commands::GameDataState;
use rusqlite::{Connection, TransactionBehavior};
use std::collections::HashSet;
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
    item_in_catalog: impl Fn(i64) -> bool,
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
    // Load existing hidden ids inside the transaction so a pre-existing row
    // whose id is no longer in the loaded catalog does not poison every future
    // replace-all write (the widget echoes persisted ids back on each save).
    // Only newly introduced unknown ids are rejected; legacy rows stay until a
    // Show-all clear drops them. Validation happens before any delete so a bad
    // id leaves the previous hidden set untouched.
    let existing: HashSet<i64> = {
        let mut stmt = tx
            .prepare(
                "SELECT item_id FROM recipe_items_hidden
                 WHERE character_name = ?1 AND server_name = ?2",
            )
            .map_err(|e| format!("Failed to prepare hidden recipe items query: {e}"))?;
        let rows = stmt
            .query_map(rusqlite::params![character_name, server_name], |row| {
                row.get(0)
            })
            .map_err(|e| format!("Query failed: {e}"))?;
        let mut ids = HashSet::new();
        for row in rows {
            ids.insert(row.map_err(|e| format!("Row parse error: {e}"))?);
        }
        ids
    };
    let mut missing: Vec<i64> = Vec::new();
    for item_id in item_ids.iter().copied().filter(|id| *id > 0) {
        if item_in_catalog(item_id) || existing.contains(&item_id) {
            continue;
        }
        if !missing.contains(&item_id) {
            missing.push(item_id);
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
pub async fn set_hidden_recipe_item_ids(
    db: State<'_, DbPool>,
    state: State<'_, GameDataState>,
    character_name: String,
    server_name: String,
    item_ids: Vec<i64>,
) -> Result<(), String> {
    validate_identity(&character_name, &server_name)?;
    // Validate against the same in-memory catalog the recipe-items widget
    // reads; SQLite `items` can lag after force_refresh_cdn (which swaps
    // GameDataState without persisting) or a failed startup persistence.
    let catalog_ids: HashSet<i64> = {
        let data = state.read().await;
        item_ids
            .iter()
            .copied()
            .filter(|id| *id > 0 && u32::try_from(*id).is_ok_and(|id| data.items.contains_key(&id)))
            .collect()
    };
    // Existence and id validation happen inside set_hidden_in_conn's write tx.
    let mut conn = db.get_write().map_err(|e| e.to_string())?;
    set_hidden_in_conn(&mut conn, &character_name, &server_name, &item_ids, |id| {
        catalog_ids.contains(&id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn catalog_contains(id: i64) -> bool {
        matches!(id, 1..=3)
    }

    fn only_id_1_in_loaded_catalog(id: i64) -> bool {
        id == 1
    }

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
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
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, 2, 2], catalog_contains).unwrap();
        assert_eq!(
            get_hidden_in_conn(&conn, "Alice", "Server").unwrap(),
            [1, 2]
        );
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[3], catalog_contains).unwrap();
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
        set_hidden_in_conn(&mut conn, "Alice", "Dreva", &[1], catalog_contains).unwrap();
        set_hidden_in_conn(&mut conn, "Alice", "Sergorn", &[2], catalog_contains).unwrap();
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
        let result = set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, 2, 3], catalog_contains);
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
        let err = set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, -1], catalog_contains)
            .unwrap_err();
        assert!(err.contains("non-negative"));
    }

    #[test]
    fn unknown_positive_item_id_is_rejected() {
        let mut conn = setup();
        let err = set_hidden_in_conn(
            &mut conn,
            "Alice",
            "Server",
            &[1, 999, 500],
            catalog_contains,
        )
        .unwrap_err();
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
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, 2], catalog_contains).unwrap();
        let err = set_hidden_in_conn(&mut conn, "Alice", "Server", &[3, 999], catalog_contains)
            .unwrap_err();
        assert!(err.contains("999"));
        assert_eq!(
            get_hidden_in_conn(&conn, "Alice", "Server").unwrap(),
            [1, 2]
        );
    }

    #[test]
    fn validates_against_loaded_catalog_not_stale_items_table() {
        let mut conn = setup();
        // Simulate SQLite `items` lagging behind the loaded catalog: stale
        // row 2 is present in the table while catalog id 1 is absent from it.
        conn.execute(
            "INSERT INTO items (id, name, raw_json) VALUES (2, 'Stale Item', '{}')",
            [],
        )
        .unwrap();
        assert!(
            set_hidden_in_conn(
                &mut conn,
                "Alice",
                "Server",
                &[1],
                only_id_1_in_loaded_catalog,
            )
            .is_ok()
        );
        let err = set_hidden_in_conn(
            &mut conn,
            "Alice",
            "Server",
            &[2],
            only_id_1_in_loaded_catalog,
        )
        .unwrap_err();
        assert!(err.contains("2"));
        assert_eq!(get_hidden_in_conn(&conn, "Alice", "Server").unwrap(), [1]);
    }

    #[test]
    fn pre_existing_unknown_hidden_id_does_not_block_valid_writes() {
        let mut conn = setup();
        conn.execute(
            "INSERT INTO recipe_items_hidden (character_name, server_name, item_id)
             VALUES ('Alice', 'Server', 999)",
            [],
        )
        .unwrap();
        // The widget echoes the persisted legacy id plus a newly hidden valid id.
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[999, 1], catalog_contains).unwrap();
        assert_eq!(
            get_hidden_in_conn(&conn, "Alice", "Server").unwrap(),
            [1, 999]
        );
        // A legacy row does not permit introducing another unknown id.
        let err = set_hidden_in_conn(
            &mut conn,
            "Alice",
            "Server",
            &[999, 1, 500],
            catalog_contains,
        )
        .unwrap_err();
        assert!(err.contains("500"));
        assert_eq!(
            get_hidden_in_conn(&conn, "Alice", "Server").unwrap(),
            [1, 999]
        );
        // Show all clears the legacy row and fresh valid hides work afterward.
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[], catalog_contains).unwrap();
        assert!(
            get_hidden_in_conn(&conn, "Alice", "Server")
                .unwrap()
                .is_empty()
        );
        set_hidden_in_conn(&mut conn, "Alice", "Server", &[2], catalog_contains).unwrap();
        assert_eq!(get_hidden_in_conn(&conn, "Alice", "Server").unwrap(), [2]);
    }

    #[test]
    fn unknown_identity_is_rejected() {
        let mut conn = setup();
        assert!(set_hidden_in_conn(&mut conn, "Nobody", "Server", &[1], catalog_contains).is_err());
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
        assert!(set_hidden_in_conn(&mut conn, "Adopted", "Server", &[1], catalog_contains).is_ok());
        assert_eq!(get_hidden_in_conn(&conn, "Adopted", "Server").unwrap(), [1]);
    }

    #[test]
    fn valid_item_ids_are_accepted() {
        let mut conn = setup();
        assert!(
            set_hidden_in_conn(&mut conn, "Alice", "Server", &[1, 2, 3], catalog_contains).is_ok()
        );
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
