use super::{DbRead, WriteConn};
use rusqlite::{OptionalExtension, Result, params};

/// Player data query functions
pub mod player_data {
    use super::*;

    /// Insert a market price observation
    pub fn insert_market_price(
        conn: &WriteConn,
        item_id: u32,
        price: f64,
        quantity: u32,
        vendor_type: &str,
        vendor_name: Option<&str>,
        notes: Option<&str>,
    ) -> Result<i64> {
        conn.query_row(
            "INSERT INTO market_prices (item_id, price, quantity, vendor_type, vendor_name, notes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) RETURNING id",
            params![item_id, price, quantity, vendor_type, vendor_name, notes],
            |row| row.get(0),
        )
    }

    /// Record a sale in sales history
    pub fn insert_sale(
        conn: &WriteConn,
        item_id: u32,
        quantity: u32,
        sale_price: f64,
        sale_method: &str,
        buyer_name: Option<&str>,
        notes: Option<&str>,
    ) -> Result<i64> {
        conn.query_row(
            "INSERT INTO sales_history (item_id, quantity, sale_price, sale_method, buyer_name, notes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) RETURNING id",
            params![item_id, quantity, sale_price, sale_method, buyer_name, notes],
            |row| row.get(0),
        )
    }
}

/// Survey-related queries
/// CDN data persistence queries
#[allow(dead_code)]
pub mod cdn_data {
    use super::*;

    /// Check if CDN data is loaded and get version
    pub fn get_cdn_version<C: DbRead + ?Sized>(conn: &C) -> Result<Option<u32>> {
        let version: Option<u32> = conn
            .query_row("SELECT version FROM cdn_version WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(version)
    }

    /// Update CDN version (upsert)
    pub fn set_cdn_version(conn: &WriteConn, version: u32) -> Result<()> {
        conn.execute(
            "INSERT OR REPLACE INTO cdn_version (id, version) VALUES (1, ?1)",
            params![version],
        )?;
        Ok(())
    }

    /// Clear all CDN data (for refresh)
    pub fn clear_cdn_data(conn: &WriteConn) -> Result<()> {
        conn.execute_batch(
            "DELETE FROM recipe_ingredients;
             DELETE FROM recipes;
             DELETE FROM abilities;
             DELETE FROM skills;
             DELETE FROM items;
             DELETE FROM npc_skills;
             DELETE FROM npcs;
             DELETE FROM quests;
             DELETE FROM xp_tables;
             DELETE FROM tsys_client_info;
             DELETE FROM item_uses;
             DELETE FROM areas;
             DELETE FROM achievements;
             DELETE FROM foods;",
        )?;
        Ok(())
    }
}

/// Log file position tracking (unified for all log types)
pub mod log_positions {
    use super::*;

    /// Get the last processed position for a log file
    pub fn get_position<C: DbRead + ?Sized>(conn: &C, file_path: &str) -> Result<u64> {
        let position: i64 = conn
            .query_row(
                "SELECT last_position FROM log_file_positions WHERE file_path = ?1",
                params![file_path],
                |row| row.get(0),
            )
            .unwrap_or(0);

        Ok(position as u64)
    }

    /// Get the last processed position and player name for a log file.
    /// Returns (position, player_name) so we can restore identity on resume.
    pub fn get_position_with_player<C: DbRead + ?Sized>(
        conn: &C,
        file_path: &str,
    ) -> Result<(u64, Option<String>)> {
        let result = conn.query_row(
            "SELECT last_position, player_name FROM log_file_positions WHERE file_path = ?1",
            params![file_path],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?)),
        );

        match result {
            Ok((pos, name)) => Ok((pos as u64, name)),
            Err(_) => Ok((0, None)),
        }
    }

    /// Update the last processed position for a log file
    pub fn update_position(
        conn: &rusqlite::Connection,
        file_path: &str,
        file_type: &str,
        position: u64,
        player_name: Option<&str>,
        metadata: Option<&str>,
    ) -> Result<()> {
        // Monotonic by default: never move a stored cursor BACKWARD. A stale
        // backfill racing the live tail reads an old offset, parses, then
        // commits last — without this guard it would overwrite the tail's
        // larger position, regressing the cursor and replaying lines the
        // tail already ingested. MAX() keeps the larger of old/new even if
        // the stale scan commits later.
        //
        // Legitimate resets (log truncation / rotation: the watcher saw the
        // file shrink and restarted from 0) must NOT be blocked by MAX —
        // use force_position() for those.
        conn.execute(
            "INSERT INTO log_file_positions (file_path, file_type, last_position, player_name, metadata, last_processed)
             VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP)
             ON CONFLICT(file_path) DO UPDATE SET
                last_position = MAX(last_position, ?3),
                player_name = COALESCE(?4, player_name),
                metadata = COALESCE(?5, metadata),
                last_processed = CURRENT_TIMESTAMP",
            params![file_path, file_type, position as i64, player_name, metadata],
        )?;

        Ok(())
    }

    /// Force the stored position to an exact value — used ONLY for
    /// legitimate cursor resets (log truncation / rotation detected by the
    /// watcher: file size < saved position). Bypasses the monotonic MAX
    /// guard.
    pub fn force_position(
        conn: &rusqlite::Connection,
        file_path: &str,
        file_type: &str,
        position: u64,
        player_name: Option<&str>,
        metadata: Option<&str>,
    ) -> Result<()> {
        conn.execute(
            "INSERT INTO log_file_positions (file_path, file_type, last_position, player_name, metadata, last_processed)
             VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP)
             ON CONFLICT(file_path) DO UPDATE SET
                last_position = ?3,
                player_name = COALESCE(?4, player_name),
                metadata = COALESCE(?5, metadata),
                last_processed = CURRENT_TIMESTAMP",
            params![file_path, file_type, position as i64, player_name, metadata],
        )?;

        Ok(())
    }

    /// Get all positions for a specific file type
    #[allow(dead_code)]
    pub fn get_positions_by_type<C: DbRead + ?Sized>(
        conn: &C,
        file_type: &str,
    ) -> Result<Vec<(String, u64)>> {
        let mut stmt = conn.prepare(
            "SELECT file_path, last_position FROM log_file_positions WHERE file_type = ?1 ORDER BY last_processed DESC"
        )?;

        let rows = stmt.query_map([file_type], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64))
        })?;

        let mut positions = Vec::new();
        for row in rows {
            positions.push(row?);
        }

        Ok(positions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_db;
    use r2d2_sqlite::SqliteConnectionManager;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "queries_{prefix}_{}_{}_{}",
                std::process::id(),
                nanos,
                n
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn write_pool(dir: &Path) -> r2d2::Pool<SqliteConnectionManager> {
        let path = dir.join("test.db");
        test_db::write_file(&path).expect("write template db");
        let manager = SqliteConnectionManager::file(&path).with_init(|conn| {
            conn.execute_batch(
                "PRAGMA journal_mode=WAL;
                 PRAGMA busy_timeout=5000;
                 PRAGMA synchronous=NORMAL;
                 PRAGMA foreign_keys=ON;",
            )
        });
        r2d2::Pool::builder()
            .max_size(1)
            .connection_timeout(Duration::from_secs(15))
            .build(manager)
            .expect("writes pool")
    }

    fn seed_item(conn: &rusqlite::Connection, id: u32) {
        conn.execute(
            "INSERT INTO items (id, name, raw_json) VALUES (?1, 'Test Item', '{}')",
            [id],
        )
        .expect("seed item");
    }

    #[test]
    fn insert_market_price_roundtrips_and_enforces_constraints() {
        let dir = TempDirGuard::new("market");
        let pool = write_pool(dir.path());
        let conn = pool.get().expect("write conn");
        seed_item(&conn, 1);

        let first = player_data::insert_market_price(
            &conn,
            1,
            12.5,
            3,
            "bazaar",
            Some("Bob"),
            Some("note"),
        )
        .expect("insert market price");
        let second =
            player_data::insert_market_price(&conn, 1, 8.0, 1, "player_vendor", None, None)
                .expect("insert nullable market price");
        assert!(first > 0);
        assert!(second > first);

        let row = conn
            .query_row(
                "SELECT item_id, price, quantity, vendor_type, vendor_name, notes
                 FROM market_prices WHERE id = ?1",
                params![first],
                |r| {
                    Ok((
                        r.get::<_, u32>(0)?,
                        r.get::<_, f64>(1)?,
                        r.get::<_, u32>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .expect("read market price");
        assert_eq!(
            row,
            (
                1,
                12.5,
                3,
                "bazaar".to_string(),
                Some("Bob".to_string()),
                Some("note".to_string())
            )
        );

        let nullable = conn
            .query_row(
                "SELECT vendor_type, vendor_name, notes FROM market_prices WHERE id = ?1",
                params![second],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .expect("read nullable market price");
        assert_eq!(nullable, ("player_vendor".to_string(), None, None));

        assert!(player_data::insert_market_price(&conn, 1, 1.0, 1, "bogus", None, None).is_err());
        assert!(
            player_data::insert_market_price(&conn, 999, 1.0, 1, "bazaar", None, None).is_err()
        );
    }

    #[test]
    fn insert_sale_roundtrips_and_enforces_constraints() {
        let dir = TempDirGuard::new("sale");
        let pool = write_pool(dir.path());
        let conn = pool.get().expect("write conn");
        seed_item(&conn, 7);

        let first =
            player_data::insert_sale(&conn, 7, 2, 45.25, "bazaar", Some("Cara"), Some("sold"))
                .expect("insert sale");
        let second =
            player_data::insert_sale(&conn, 7, 1, 5.0, "vendor", None, None).expect("insert sale");
        assert!(first > 0);
        assert!(second > first);

        let row = conn
            .query_row(
                "SELECT item_id, quantity, sale_price, sale_method, buyer_name, notes
                 FROM sales_history WHERE id = ?1",
                params![first],
                |r| {
                    Ok((
                        r.get::<_, u32>(0)?,
                        r.get::<_, u32>(1)?,
                        r.get::<_, f64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .expect("read sale");
        assert_eq!(
            row,
            (
                7,
                2,
                45.25,
                "bazaar".to_string(),
                Some("Cara".to_string()),
                Some("sold".to_string())
            )
        );

        let nullable = conn
            .query_row(
                "SELECT sale_method, buyer_name, notes FROM sales_history WHERE id = ?1",
                params![second],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .expect("read nullable sale");
        assert_eq!(nullable, ("vendor".to_string(), None, None));

        assert!(player_data::insert_sale(&conn, 7, 1, 1.0, "bogus", None, None).is_err());
        assert!(player_data::insert_sale(&conn, 999, 1, 1.0, "vendor", None, None).is_err());
    }

    #[test]
    fn cdn_version_roundtrip_and_clear_cdn_data() {
        let dir = TempDirGuard::new("cdn");
        let pool = write_pool(dir.path());
        let conn = pool.get().expect("write conn");

        assert_eq!(cdn_data::get_cdn_version(&*conn).unwrap(), None);
        cdn_data::set_cdn_version(&conn, 494).expect("set version");
        assert_eq!(cdn_data::get_cdn_version(&*conn).unwrap(), Some(494));
        cdn_data::set_cdn_version(&conn, 500).expect("update version");
        assert_eq!(cdn_data::get_cdn_version(&*conn).unwrap(), Some(500));
        let version_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM cdn_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version_rows, 1);

        conn.execute_batch(
            "INSERT INTO items (id, name, raw_json) VALUES (1, 'Item', '{}');
             INSERT INTO skills (id, name, raw_json) VALUES (1, 'Skill', '{}');
             INSERT INTO abilities (id, name, raw_json) VALUES (1, 'Ability', '{}');
             INSERT INTO recipes (id, name, raw_json) VALUES (1, 'Recipe', '{}');
             INSERT INTO recipe_ingredients (recipe_id, item_id, description, stack_size)
                 VALUES (1, 1, 'Ingredient', 1);
             INSERT INTO npcs (key, name, raw_json) VALUES ('Npc_1', 'Npc', '{}');
             INSERT INTO npc_skills (npc_key, skill) VALUES ('Npc_1', 'Skill');
             INSERT INTO quests (internal_name, raw_data) VALUES ('Quest_1', '{}');
             INSERT INTO areas (key, friendly_name, raw_json) VALUES ('Area_1', 'Area', '{}');
             INSERT INTO foods (item_id, name, food_category, food_level, effect_descs, keywords)
                 VALUES (1, 'Food', 'Meal', 1, '[]', '[]');
             INSERT INTO event_log (event_type, event_data) VALUES ('test', '{}');",
        )
        .expect("seed cdn tables");

        cdn_data::clear_cdn_data(&conn).expect("clear cdn data");

        for table in [
            "recipe_ingredients",
            "recipes",
            "abilities",
            "skills",
            "items",
            "npc_skills",
            "npcs",
            "quests",
            "areas",
            "foods",
        ] {
            let count: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 0, "{table} should be empty after clear_cdn_data");
        }
        let event_rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM event_log", [], |r| r.get(0))
            .unwrap();
        assert_eq!(event_rows, 1);
        assert_eq!(cdn_data::get_cdn_version(&*conn).unwrap(), Some(500));
    }

    #[test]
    fn log_positions_update_is_monotonic_and_preserves_identity() {
        let conn = test_db::connection();

        assert_eq!(log_positions::get_position(&conn, "Chat.log").unwrap(), 0);
        assert_eq!(
            log_positions::get_position_with_player(&conn, "Chat.log").unwrap(),
            (0, None)
        );

        log_positions::update_position(
            &conn,
            "Chat.log",
            "chat",
            100,
            Some("Alice"),
            Some("meta1"),
        )
        .expect("insert position");
        assert_eq!(log_positions::get_position(&conn, "Chat.log").unwrap(), 100);
        assert_eq!(
            log_positions::get_position_with_player(&conn, "Chat.log").unwrap(),
            (100, Some("Alice".to_string()))
        );

        // A stale lower offset must not move the cursor backward, and NULL
        // player/metadata must preserve the stored identity.
        log_positions::update_position(&conn, "Chat.log", "chat", 40, None, None)
            .expect("stale update");
        assert_eq!(log_positions::get_position(&conn, "Chat.log").unwrap(), 100);
        assert_eq!(
            log_positions::get_position_with_player(&conn, "Chat.log").unwrap(),
            (100, Some("Alice".to_string()))
        );
        let metadata: Option<String> = conn
            .query_row(
                "SELECT metadata FROM log_file_positions WHERE file_path = 'Chat.log'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(metadata.as_deref(), Some("meta1"));

        log_positions::update_position(&conn, "Chat.log", "chat", 250, Some("Bob"), Some("meta2"))
            .expect("advance position");
        assert_eq!(log_positions::get_position(&conn, "Chat.log").unwrap(), 250);
        assert_eq!(
            log_positions::get_position_with_player(&conn, "Chat.log").unwrap(),
            (250, Some("Bob".to_string()))
        );

        // Equal position still updates non-position fields.
        log_positions::update_position(&conn, "Chat.log", "chat", 250, Some("Cara"), Some("meta3"))
            .expect("same-position identity update");
        assert_eq!(
            log_positions::get_position_with_player(&conn, "Chat.log").unwrap(),
            (250, Some("Cara".to_string()))
        );
        let metadata: Option<String> = conn
            .query_row(
                "SELECT metadata FROM log_file_positions WHERE file_path = 'Chat.log'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(metadata.as_deref(), Some("meta3"));
    }

    #[test]
    fn force_position_allows_cursor_reset_and_coalesces_optional_fields() {
        let conn = test_db::connection();
        log_positions::update_position(
            &conn,
            "Player.log",
            "player",
            500,
            Some("Alice"),
            Some("m1"),
        )
        .expect("insert position");

        log_positions::force_position(&conn, "Player.log", "player", 0, None, None)
            .expect("reset position");
        assert_eq!(log_positions::get_position(&conn, "Player.log").unwrap(), 0);
        assert_eq!(
            log_positions::get_position_with_player(&conn, "Player.log").unwrap(),
            (0, Some("Alice".to_string()))
        );
        let metadata: Option<String> = conn
            .query_row(
                "SELECT metadata FROM log_file_positions WHERE file_path = 'Player.log'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(metadata.as_deref(), Some("m1"));

        log_positions::force_position(&conn, "Player.log", "player", 75, Some("Bob"), Some("m2"))
            .expect("forward force");
        assert_eq!(
            log_positions::get_position_with_player(&conn, "Player.log").unwrap(),
            (75, Some("Bob".to_string()))
        );

        // Forcing a row that does not exist yet inserts it.
        log_positions::force_position(&conn, "New.log", "chat", 12, None, None)
            .expect("insert via force");
        assert_eq!(
            log_positions::get_position_with_player(&conn, "New.log").unwrap(),
            (12, None)
        );
    }

    #[test]
    fn log_positions_queries_filter_by_type_and_report_recent_first() {
        let conn = test_db::connection();

        log_positions::update_position(&conn, "chat1.log", "chat", 10, Some("A"), None)
            .expect("insert chat1");
        log_positions::update_position(&conn, "player1.log", "player", 20, Some("B"), None)
            .expect("insert player");
        log_positions::update_position(&conn, "chat2.log", "chat", 30, Some("C"), None)
            .expect("insert chat2");
        conn.execute_batch(
            "UPDATE log_file_positions SET last_processed = '2026-01-01 00:00:00'
                WHERE file_path = 'chat1.log';
             UPDATE log_file_positions SET last_processed = '2026-01-02 00:00:00'
                WHERE file_path = 'chat2.log';
             UPDATE log_file_positions SET last_processed = '2026-01-03 00:00:00'
                WHERE file_path = 'player1.log';",
        )
        .expect("pin timestamps");

        assert_eq!(
            log_positions::get_positions_by_type(&conn, "chat").unwrap(),
            vec![("chat2.log".to_string(), 30), ("chat1.log".to_string(), 10)]
        );
        assert_eq!(
            log_positions::get_positions_by_type(&conn, "player").unwrap(),
            vec![("player1.log".to_string(), 20)]
        );
        assert!(
            log_positions::get_positions_by_type(&conn, "other")
                .unwrap()
                .is_empty()
        );
        assert!(
            log_positions::update_position(&conn, "bogus.log", "bogus", 1, None, None).is_err()
        );
    }
}
