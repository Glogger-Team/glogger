//! Casino roulette outcome tracking.
//!
//! Project: Gorgon writes exactly one roulette event to the logs:
//! `[Status] Roulette ball ended on N!` — the winning number of a spin. The
//! player's own bet (amount + target) is an on-screen toast that is never
//! written to any log file, so only *outcomes* are recoverable. We persist
//! every observed winning number so the dashboard widget can show an
//! outcome-frequency pie chart that survives restarts and is seeded from
//! historical chat logs.
//!
//! Numbers are from a European single-zero wheel (0..=36). The widget derives
//! red/black/green buckets from the number; we keep the raw per-number counts
//! here so the frontend can slice them however it likes.

use serde::Serialize;
use std::fs;
use std::sync::Arc;
use tauri::State;

use super::backfill_cursors;
use super::{DbPool, DbRead};
use crate::chat_parser::parse_chat_line;
use crate::chat_status_parser::{ChatStatusEvent, parse_status_message};
use crate::settings::SettingsManager;

/// Count of spins that landed on a given number.
#[derive(Debug, Serialize, Clone, specta::Type)]
pub struct RouletteNumberCount {
    pub number: u32,
    pub count: u32,
}

/// Aggregate roulette outcome history for the dashboard widget.
#[derive(Debug, Serialize, Clone, Default, specta::Type)]
pub struct RouletteStats {
    /// Total spins observed.
    pub total: u32,
    /// Per-number counts, ascending by number (only numbers that appeared).
    pub counts: Vec<RouletteNumberCount>,
    /// ISO-ish "YYYY-MM-DD HH:MM:SS" of the most recent spin, if any.
    pub last_spun_at: Option<String>,
    /// The most recent winning number, if any.
    pub last_number: Option<u32>,
    /// Up to the last 10 winning numbers, most recent first.
    pub recent: Vec<u32>,
}

/// Persist a single roulette spin outcome. Idempotent via `idx_roulette_dedup`.
/// Rejects numbers outside the European wheel (0..=36), matching the parser
/// guard and the `roulette_results` CHECK constraint (migration v77).
pub fn record_roulette_result(
    conn: &rusqlite::Connection,
    spun_at: &str,
    number: u32,
) -> Result<(), String> {
    if number > 36 {
        return Err(format!(
            "Invalid roulette number: {number} (must be 0..=36)"
        ));
    }
    conn.execute(
        "INSERT OR IGNORE INTO roulette_results (spun_at, number) VALUES (?1, ?2)",
        rusqlite::params![spun_at, number],
    )
    .map(|_| ())
    .map_err(|e| format!("Failed to record roulette result: {e}"))
}

/// Aggregate all persisted spins into outcome stats.
pub fn aggregate_stats<C: DbRead + ?Sized>(conn: &C) -> Result<RouletteStats, String> {
    let mut stmt = conn
        .prepare(
            "SELECT number, COUNT(*) FROM roulette_results
             GROUP BY number ORDER BY number ASC",
        )
        .map_err(|e| format!("Query prepare error: {e}"))?;

    let rows = stmt
        .query_map([], |row| {
            Ok(RouletteNumberCount {
                number: row.get::<_, i64>(0)? as u32,
                count: row.get::<_, i64>(1)? as u32,
            })
        })
        .map_err(|e| format!("Query error: {e}"))?;

    let mut counts = Vec::new();
    let mut total = 0u32;
    for r in rows {
        let c = r.map_err(|e| format!("Row error: {e}"))?;
        total += c.count;
        counts.push(c);
    }

    // Most recent spin (separate query keeps the GROUP BY above clean).
    let (last_spun_at, last_number) = conn
        .query_row(
            "SELECT spun_at, number FROM roulette_results
             ORDER BY spun_at DESC, id DESC LIMIT 1",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u32)),
        )
        .map(|(ts, n)| (Some(ts), Some(n)))
        .unwrap_or((None, None));

    // Last 10 winning numbers, most recent first.
    let mut recent_stmt = conn
        .prepare(
            "SELECT number FROM roulette_results
             ORDER BY spun_at DESC, id DESC LIMIT 10",
        )
        .map_err(|e| format!("Query prepare error: {e}"))?;
    let recent = recent_stmt
        .query_map([], |row| Ok(row.get::<_, i64>(0)? as u32))
        .map_err(|e| format!("Query error: {e}"))?
        .collect::<Result<Vec<u32>, _>>()
        .map_err(|e| format!("Row error: {e}"))?;

    Ok(RouletteStats {
        total,
        counts,
        last_spun_at,
        last_number,
        recent,
    })
}

/// Aggregate persisted roulette outcomes for the dashboard widget.
#[tauri::command]
pub fn get_roulette_stats(db: State<'_, DbPool>) -> Result<RouletteStats, String> {
    let conn = db
        .get()
        .map_err(|e| format!("Database connection error: {e}"))?;
    aggregate_stats(&conn)
}

/// Read every `Chat-*.log` in the ChatLogs directory and persist any roulette
/// spin outcomes found. Idempotent (unique index). Returns rows inserted.
pub fn backfill_from_chat_logs(settings: &SettingsManager, db: &DbPool) -> Result<usize, String> {
    let Some(dir) = settings.get_chat_logs_dir() else {
        return Ok(0);
    };
    if !dir.is_dir() {
        return Ok(0);
    }

    let entries = fs::read_dir(&dir).map_err(|e| format!("Failed to read ChatLogs dir: {e}"))?;
    let cursors = {
        let conn = db
            .get()
            .map_err(|e| format!("Database connection error: {e}"))?;
        backfill_cursors::roulette::load(&conn)?
    };
    let mut positions: Vec<(String, u64, String)> = Vec::new();
    let mut inserted = 0usize;

    for entry in entries.flatten() {
        let path = entry.path();
        let is_chat_log = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.starts_with("Chat-") && n.ends_with(".log"))
            .unwrap_or(false);
        if !is_chat_log {
            continue;
        }

        let key = path.to_string_lossy().into_owned();
        let saved = cursors
            .get(&key)
            .cloned()
            .unwrap_or(backfill_cursors::Cursor {
                position: 0,
                identity: None,
            });
        let (bytes, new_position, identity) = match backfill_cursors::read_window(&path, &saved) {
            Ok(Some(window)) => window,
            Ok(None) => continue,
            Err(e) => {
                eprintln!("[backfill] skipping {}: {e}", path.display());
                continue;
            }
        };
        positions.push((key, new_position, identity));

        // Parse first, writer second; the lookback window can replay rows,
        // which INSERT OR IGNORE makes harmless.
        let text = String::from_utf8_lossy(&bytes);
        let spins: Vec<(String, u32)> = {
            let mut out = Vec::new();
            for line in text.lines() {
                let Some(msg) = parse_chat_line(line) else {
                    continue;
                };
                if let Some(ChatStatusEvent::RouletteResult { timestamp, number }) =
                    parse_status_message(&msg)
                {
                    out.push((timestamp, number));
                }
            }
            out
        };
        if spins.is_empty() {
            continue;
        }

        let mut conn = db
            .get_write()
            .map_err(|e| format!("Database connection error: {e}"))?;
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| format!("Failed to begin transaction: {e}"))?;
        for (timestamp, number) in &spins {
            // Defense in depth alongside the parser guard and the DB CHECK:
            // never let one bad row abort the whole file's transaction.
            if *number > 36 {
                continue;
            }
            let n = tx
                .execute(
                    "INSERT OR IGNORE INTO roulette_results (spun_at, number)
                     VALUES (?1, ?2)",
                    rusqlite::params![timestamp, number],
                )
                .map_err(|e| format!("Insert error: {e}"))?;
            inserted += n;
        }
        tx.commit().map_err(|e| format!("Commit error: {e}"))?;
        drop(conn); // release the writer before the next file
    }

    if !positions.is_empty() {
        let mut conn = match db.get_write() {
            Ok(conn) => conn,
            Err(e) => {
                eprintln!(
                    "[backfill] roulette cursor writer unavailable: {e}; positions will replay"
                );
                return Ok(inserted);
            }
        };
        let tx = match conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) {
            Ok(tx) => tx,
            Err(e) => {
                eprintln!("[backfill] roulette cursor tx failed: {e}; positions will replay");
                return Ok(inserted);
            }
        };
        if let Err(e) = backfill_cursors::roulette::save(&tx, &positions) {
            eprintln!("[backfill] roulette cursor save failed: {e}; positions will replay");
            drop(tx);
        } else if let Err(e) = tx.commit() {
            eprintln!("[backfill] roulette cursor commit failed: {e}; positions will replay");
        }
    }
    Ok(inserted)
}

/// Tauri command wrapper around [`backfill_from_chat_logs`].
#[tauri::command]
pub fn backfill_roulette_from_chat_logs(
    settings: State<'_, Arc<SettingsManager>>,
    db: State<'_, DbPool>,
) -> Result<usize, String> {
    backfill_from_chat_logs(&settings, &db)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE roulette_results (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                spun_at TEXT NOT NULL,
                number INTEGER NOT NULL
            );
            CREATE UNIQUE INDEX idx_roulette_dedup
                ON roulette_results(spun_at, number);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn test_record_is_idempotent() {
        let conn = setup();
        for _ in 0..3 {
            record_roulette_result(&conn, "2026-06-25 21:58:40", 25).unwrap();
        }
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM roulette_results", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "same spin re-recorded must dedup via unique index");
    }

    #[test]
    fn test_aggregate_counts_and_total() {
        let conn = setup();
        for (ts, num) in [
            ("2026-06-25 21:51:03", 31),
            ("2026-06-25 21:52:09", 23),
            ("2026-06-25 21:55:25", 8),
            ("2026-06-25 21:56:29", 0),
            ("2026-06-25 21:58:40", 25),
            ("2026-06-25 22:00:00", 25),
        ] {
            record_roulette_result(&conn, ts, num).unwrap();
        }
        let stats = aggregate_stats(&conn).unwrap();
        assert_eq!(stats.total, 6);
        // 25 appeared twice.
        let c25 = stats.counts.iter().find(|c| c.number == 25).unwrap();
        assert_eq!(c25.count, 2);
        // Counts ascending by number; first is 0.
        assert_eq!(stats.counts.first().unwrap().number, 0);
        // Most recent spin.
        assert_eq!(stats.last_number, Some(25));
        assert_eq!(stats.last_spun_at.as_deref(), Some("2026-06-25 22:00:00"));
        // Recent list is most-recent-first.
        assert_eq!(stats.recent.first(), Some(&25));
        assert_eq!(stats.recent, vec![25, 25, 0, 8, 23, 31]);
    }

    #[test]
    fn test_aggregate_empty() {
        let conn = setup();
        let stats = aggregate_stats(&conn).unwrap();
        assert_eq!(stats.total, 0);
        assert!(stats.counts.is_empty());
        assert_eq!(stats.last_number, None);
    }

    #[test]
    fn test_record_rejects_out_of_range() {
        let conn = setup();
        record_roulette_result(&conn, "2026-06-25 21:58:40", 0).unwrap();
        record_roulette_result(&conn, "2026-06-25 21:59:40", 36).unwrap();
        assert!(record_roulette_result(&conn, "2026-06-25 22:00:00", 37).is_err());
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM roulette_results", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2, "out-of-range spin must not be stored");
    }

    #[test]
    fn test_migrated_check_rejects_out_of_range() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY);
             CREATE TABLE roulette_results (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                spun_at TEXT NOT NULL,
                number INTEGER NOT NULL
            );
            CREATE UNIQUE INDEX idx_roulette_dedup
                ON roulette_results(spun_at, number);
            -- Minimal fixture: only roulette_results exists at v76. The
            -- later migrations that touch item_transactions (v82 purge,
            -- v91 VIP logging, v94 receipt backfill) all guard on table
            -- existence, so the full chain runs without it.
            INSERT INTO roulette_results (spun_at, number)
                VALUES ('2026-06-25 21:58:40', 37);
            INSERT INTO schema_migrations (version) VALUES (76);",
        )
        .unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();
        // Pre-existing out-of-range row is purged by the rebuild.
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM roulette_results", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        // Boundaries pass; 37 is rejected by the CHECK itself.
        conn.execute(
            "INSERT INTO roulette_results (spun_at, number) VALUES ('t1', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO roulette_results (spun_at, number) VALUES ('t2', 36)",
            [],
        )
        .unwrap();
        assert!(
            conn.execute(
                "INSERT INTO roulette_results (spun_at, number) VALUES ('t3', 37)",
                [],
            )
            .is_err()
        );
    }
}

// ── Specta schema export (TODO.md:113 shared schema contract) ───────────────
// `roulette` IPC payload shapes derive `specta::Type` so
// `src/types/roulette.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test roulette_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<RouletteNumberCount>()
        .register::<RouletteStats>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/roulette.specta.ts` must equal
    /// what `export_bindings` derives from the `roulette` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test roulette_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_roulette_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/roulette.specta.ts",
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
