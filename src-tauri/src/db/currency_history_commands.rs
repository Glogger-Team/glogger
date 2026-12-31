use super::{DbPool, DbRead};
use crate::db::game_state_commands::normalize_contract_ts;
use rusqlite::OptionalExtension;
use serde::Serialize;
use tauri::State;

/// Source labels for `currency_quantity_history.source`.
pub const SOURCE_SNAPSHOT_IMPORT: &str = "snapshot_import";
pub const SOURCE_CHAT_EVENT: &str = "chat_event";
pub const SOURCE_PERIODIC: &str = "periodic";
pub const SOURCE_SESSION_BOUNDARY: &str = "session_boundary";

/// One absolute currency quantity point. `amount` is the absolute balance at
/// `timestamp`; `delta` is the signed change from the previous point for the
/// same character/server/currency (0 when there is no previous point).
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct CurrencyQuantityPoint {
    pub timestamp: String,
    pub currency_key: String,
    #[specta(type = i32)]
    pub amount: i64,
    #[specta(type = i32)]
    pub delta: i64,
    pub source: String,
}

fn require_non_empty(field: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        Err(format!("{field} is required"))
    } else {
        Ok(())
    }
}

/// Insert one absolute history point with `INSERT OR IGNORE` (the PK is
/// `(timestamp, character_name, server_name, currency_key)`). Returns whether
/// a row was inserted. Timestamps normalize to space-format naive UTC so
/// ordering against chat/periodic stamps stays like-with-like.
#[allow(clippy::too_many_arguments)]
pub fn insert_currency_quantity_history_row(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    currency_key: &str,
    amount: i64,
    delta: i64,
    source: &str,
) -> Result<bool, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("timestamp", timestamp)?;
    require_non_empty("currency_key", currency_key)?;
    require_non_empty("source", source)?;
    let timestamp = normalize_contract_ts(timestamp);
    conn.execute(
        "INSERT OR IGNORE INTO currency_quantity_history
            (timestamp, character_name, server_name, currency_key, amount, delta, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            timestamp,
            character_name.trim(),
            server_name.trim(),
            currency_key.trim(),
            amount,
            delta,
            source.trim(),
        ],
    )
    .map(|n| n > 0)
    .map_err(|e| format!("Failed to insert currency quantity history: {e}"))
}

/// Latest `amount` strictly before `timestamp` for this identity/currency (the
/// baseline a new snapshot's delta is measured against).
fn latest_amount_before(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    timestamp: &str,
) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT amount FROM currency_quantity_history
         WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
           AND timestamp < ?4
         ORDER BY timestamp DESC, rowid DESC LIMIT 1",
        rusqlite::params![
            character_name.trim(),
            server_name.trim(),
            currency_key.trim(),
            timestamp
        ],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| format!("Failed to read prior currency history: {e}"))
}

fn latest_amount_at_or_before(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    timestamp: &str,
) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT amount FROM currency_quantity_history
         WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
           AND timestamp <= ?4
         ORDER BY timestamp DESC, rowid DESC LIMIT 1",
        rusqlite::params![
            character_name.trim(),
            server_name.trim(),
            currency_key.trim(),
            timestamp
        ],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| format!("Failed to read prior currency history: {e}"))
}

/// Recompute the immediately following row's `delta` after inserting or
/// updating `amount` at `timestamp`. Out-of-order imports/backfills and
/// same-second chat merges must not leave the successor's delta stale.
fn refresh_successor_delta(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    timestamp: &str,
    amount: i64,
) -> Result<(), String> {
    let next: Option<(i64, i64)> = conn
        .query_row(
            "SELECT amount, rowid FROM currency_quantity_history
             WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
               AND timestamp > ?4
             ORDER BY timestamp, rowid LIMIT 1",
            rusqlite::params![
                character_name.trim(),
                server_name.trim(),
                currency_key.trim(),
                timestamp
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| format!("Failed to read successor currency history: {e}"))?;
    if let Some((next_amount, rowid)) = next {
        conn.execute(
            "UPDATE currency_quantity_history SET delta = ?1 WHERE rowid = ?2",
            rusqlite::params![next_amount - amount, rowid],
        )
        .map_err(|e| format!("Failed to refresh successor currency delta: {e}"))?;
    }
    Ok(())
}

/// Record a batch of absolute currency values for one timestamp (report import,
/// periodic snapshot, or session boundary). Each row's `delta` is measured
/// against the latest strictly-earlier point for the same character/server/key
/// (0 for the first point), and any existing successor row's delta is
/// refreshed so out-of-order imports preserve the delta invariant. Duplicate
/// `(timestamp, identity, key)` rows are ignored so replaying a snapshot is
/// idempotent.
pub fn record_currency_snapshot_slice(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    currencies: &[(String, i64)],
    source: &str,
) -> Result<usize, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("timestamp", timestamp)?;
    require_non_empty("source", source)?;
    let timestamp = normalize_contract_ts(timestamp);
    let mut inserted = 0usize;
    for (currency_key, amount) in currencies {
        if currency_key.trim().is_empty() {
            continue;
        }
        let previous =
            latest_amount_before(conn, character_name, server_name, currency_key, &timestamp)?;
        let delta = previous.map_or(0, |prev| amount - prev);
        if insert_currency_quantity_history_row(
            conn,
            character_name,
            server_name,
            &timestamp,
            currency_key,
            *amount,
            delta,
            source,
        )? {
            refresh_successor_delta(
                conn,
                character_name,
                server_name,
                currency_key,
                &timestamp,
                *amount,
            )?;
            inserted += 1;
        }
    }
    Ok(inserted)
}

/// Snapshot the current `game_state_currencies` rows for one character/server
/// into `currency_quantity_history` (periodic / session-boundary recording).
/// `game_state_currencies.amount` is REAL; currency balances are integers, so
/// values are rounded to the same integer shape used by report imports.
///
/// GOLD is overlaid from the anchored `currency_estimate` when present because
/// live council/coin chat accrual updates `currency_estimate.delta_since`, not
/// `game_state_currencies` — otherwise periodic/boundary rows would regress the
/// GOLD series to the stale export balance after live chat events. When GOLD
/// is unanchored (legacy/no export anchor), any history point at or after
/// `game_state_currencies.last_confirmed_at` is used instead of the stale
/// confirmed balance (same-second chat events supersede the confirmed row).
pub fn snapshot_game_state_currencies(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    source: &str,
) -> Result<usize, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    let mut stmt = conn
        .prepare(
            "SELECT currency_name, amount FROM game_state_currencies
             WHERE character_name = ?1 AND server_name = ?2
             ORDER BY currency_name",
        )
        .map_err(|e| format!("Failed to prepare currency snapshot read: {e}"))?;
    let rows = stmt
        .query_map(
            rusqlite::params![character_name.trim(), server_name.trim()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?)),
        )
        .map_err(|e| format!("Failed to read game state currencies: {e}"))?;
    let mut currencies = Vec::new();
    for row in rows {
        let (key, amount) = row.map_err(|e| format!("Failed to read game state currency: {e}"))?;
        currencies.push((key, amount.round() as i64));
    }
    drop(stmt);

    let anchored_gold: Option<(i64, i64)> = conn
        .query_row(
            "SELECT anchor_amount, delta_since FROM currency_estimate
             WHERE character_name = ?1 AND server_name = ?2
               AND currency_name = 'GOLD' AND anchor_at IS NOT NULL",
            rusqlite::params![character_name.trim(), server_name.trim()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| format!("Failed to read anchored currency estimate: {e}"))?;
    if let Some((anchor_amount, delta_since)) = anchored_gold {
        let live_amount = anchor_amount + delta_since;
        if let Some((_, amount)) = currencies.iter_mut().find(|(key, _)| key == "GOLD") {
            *amount = live_amount;
        } else {
            currencies.push(("GOLD".to_string(), live_amount));
        }
    } else if let Some((_, gold_amount)) = currencies.iter_mut().find(|(key, _)| key == "GOLD") {
        let latest_history: Option<(String, i64)> = conn
            .query_row(
                "SELECT timestamp, amount FROM currency_quantity_history
                 WHERE character_name = ?1 AND server_name = ?2
                   AND currency_key = 'GOLD'
                 ORDER BY timestamp DESC, rowid DESC LIMIT 1",
                rusqlite::params![character_name.trim(), server_name.trim()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("Failed to read latest GOLD history: {e}"))?;
        if let Some((hist_ts, hist_amount)) = latest_history {
            let last_confirmed: Option<String> = conn
                .query_row(
                    "SELECT last_confirmed_at FROM game_state_currencies
                     WHERE character_name = ?1 AND server_name = ?2
                       AND currency_name = 'GOLD'",
                    rusqlite::params![character_name.trim(), server_name.trim()],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()
                .map_err(|e| format!("Failed to read GOLD confirmation time: {e}"))?
                .flatten();
            if let Some(last_confirmed) = last_confirmed
                && normalize_contract_ts(&hist_ts) >= normalize_contract_ts(&last_confirmed)
            {
                *gold_amount = hist_amount;
            }
        }
    }

    record_currency_snapshot_slice(
        conn,
        character_name,
        server_name,
        timestamp,
        &currencies,
        source,
    )
}

/// Transactional wrapper for live periodic/session-boundary snapshots: opens
/// an IMMEDIATE transaction over the checked-out write connection, writes the
/// whole batch, and commits only on success.
pub fn snapshot_game_state_currencies_atomic(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    source: &str,
) -> Result<usize, String> {
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to start currency snapshot transaction: {e}"))?;
    let inserted =
        snapshot_game_state_currencies(&tx, character_name, server_name, timestamp, source)?;
    tx.commit()
        .map_err(|e| format!("Failed to commit currency snapshot: {e}"))?;
    Ok(inserted)
}

/// Record one live chat-derived currency delta into the absolute series.
/// `currency_estimate` is the source of truth for the anchored absolute level
/// (`anchor_amount + delta_since`, updated by `accrue_currency_delta` before
/// this call); events at exactly `anchor_at` are already covered by the export
/// snapshot and return `Ok(false)` without mutating it. Pre-anchor/unanchored
/// events fall back to the latest history point plus this delta. Stored
/// `delta` is always derived from the previous strictly-earlier point
/// (`0` for the first point), and successor deltas are refreshed after
/// insert/update.
pub fn record_chat_currency_delta(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    event_ts: &str,
    currency_key: &str,
    delta: i64,
) -> Result<bool, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("event_ts", event_ts)?;
    require_non_empty("currency_key", currency_key)?;
    let timestamp = normalize_contract_ts(event_ts);

    let anchored: Option<(i64, Option<String>, i64)> = conn
        .query_row(
            "SELECT anchor_amount, anchor_at, delta_since FROM currency_estimate
             WHERE character_name = ?1 AND server_name = ?2 AND currency_name = ?3",
            rusqlite::params![
                character_name.trim(),
                server_name.trim(),
                currency_key.trim()
            ],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| format!("Failed to read currency estimate: {e}"))?;

    let amount = match anchored {
        Some((_, Some(anchor_at), _)) if timestamp.as_str() == anchor_at.as_str() => {
            return Ok(false);
        }
        Some((anchor_amount, Some(anchor_at), delta_since))
            if timestamp.as_str() > anchor_at.as_str() =>
        {
            anchor_amount + delta_since
        }
        _ => {
            let previous = latest_amount_at_or_before(
                conn,
                character_name,
                server_name,
                currency_key,
                &timestamp,
            )?;
            previous.map_or(delta, |prev| prev + delta)
        }
    };
    let previous_strict =
        latest_amount_before(conn, character_name, server_name, currency_key, &timestamp)?;
    let stored_delta = previous_strict.map_or(0, |prev| amount - prev);

    let changed = conn
        .execute(
            "INSERT INTO currency_quantity_history
                (timestamp, character_name, server_name, currency_key, amount, delta, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(timestamp, character_name, server_name, currency_key) DO UPDATE SET
                amount = excluded.amount,
                delta = excluded.delta,
                source = excluded.source",
            rusqlite::params![
                timestamp,
                character_name.trim(),
                server_name.trim(),
                currency_key.trim(),
                amount,
                stored_delta,
                SOURCE_CHAT_EVENT,
            ],
        )
        .map_err(|e| format!("Failed to record chat currency history: {e}"))?;
    if changed > 0 {
        refresh_successor_delta(
            conn,
            character_name,
            server_name,
            currency_key,
            &timestamp,
            amount,
        )?;
    }
    Ok(changed > 0)
}

/// Tauri insert command: insert one absolute currency quantity history point.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn insert_currency_quantity_history(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    timestamp: String,
    currency_key: String,
    amount: i64,
    delta: i64,
    source: String,
) -> Result<bool, String> {
    let conn = db.get_write().map_err(|e| format!("Database error: {e}"))?;
    let tx = rusqlite::Transaction::new_unchecked(&conn, rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Database error: {e}"))?;
    let inserted = insert_currency_quantity_history_row(
        &tx,
        &character_name,
        &server_name,
        &timestamp,
        &currency_key,
        amount,
        delta,
        &source,
    )?;
    if inserted {
        let normalized_ts = normalize_contract_ts(&timestamp);
        refresh_successor_delta(
            &tx,
            &character_name,
            &server_name,
            &currency_key,
            &normalized_ts,
            amount,
        )?;
    }
    tx.commit().map_err(|e| format!("Database error: {e}"))?;
    Ok(inserted)
}

/// Tauri range-query command: history points for one currency in `[start_ts,
/// end_ts]`, ordered chronologically. Empty bounds are a caller error;
/// inverted bounds return an empty series (matching `get_council_history`).
#[tauri::command]
pub fn get_currency_quantity_history(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    currency_key: String,
    start_ts: String,
    end_ts: String,
) -> Result<Vec<CurrencyQuantityPoint>, String> {
    let conn = db.get().map_err(|e| format!("Database error: {e}"))?;
    get_currency_quantity_history_for(
        &conn,
        &character_name,
        &server_name,
        &currency_key,
        &start_ts,
        &end_ts,
    )
}

/// Split out from the command so tests can exercise it without Tauri state.
pub fn get_currency_quantity_history_for<C: DbRead + ?Sized>(
    conn: &C,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    start_ts: &str,
    end_ts: &str,
) -> Result<Vec<CurrencyQuantityPoint>, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("currency_key", currency_key)?;
    if start_ts.trim().is_empty() || end_ts.trim().is_empty() {
        return Err("start_ts and end_ts are required (space-format naive UTC)".to_string());
    }
    let start_ts = normalize_contract_ts(start_ts);
    let end_ts = normalize_contract_ts(end_ts);
    if start_ts > end_ts {
        return Ok(Vec::new());
    }
    let mut stmt = conn
        .prepare(
            "SELECT timestamp, currency_key, amount, delta, source
             FROM currency_quantity_history
             WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
               AND timestamp >= ?4 AND timestamp <= ?5
             ORDER BY timestamp, rowid",
        )
        .map_err(|e| format!("Query error: {e}"))?;
    let rows = stmt
        .query_map(
            rusqlite::params![
                character_name.trim(),
                server_name.trim(),
                currency_key.trim(),
                start_ts,
                end_ts
            ],
            |row| {
                Ok(CurrencyQuantityPoint {
                    timestamp: row.get(0)?,
                    currency_key: row.get(1)?,
                    amount: row.get(2)?,
                    delta: row.get(3)?,
                    source: row.get(4)?,
                })
            },
        )
        .map_err(|e| format!("Query error: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Row error: {e}"))
}

/// Tauri point-in-time query command: latest absolute point at or before
/// `timestamp` ("how much X on date Y?").
#[tauri::command]
pub fn get_currency_quantity_at(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    currency_key: String,
    timestamp: String,
) -> Result<Option<CurrencyQuantityPoint>, String> {
    let conn = db.get().map_err(|e| format!("Database error: {e}"))?;
    get_currency_quantity_at_for(
        &conn,
        &character_name,
        &server_name,
        &currency_key,
        &timestamp,
    )
}

/// Split out from the command so tests can exercise it without Tauri state.
pub fn get_currency_quantity_at_for<C: DbRead + ?Sized>(
    conn: &C,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    timestamp: &str,
) -> Result<Option<CurrencyQuantityPoint>, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("currency_key", currency_key)?;
    require_non_empty("timestamp", timestamp)?;
    let timestamp = normalize_contract_ts(timestamp);
    conn.query_row(
        "SELECT timestamp, currency_key, amount, delta, source
         FROM currency_quantity_history
         WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
           AND timestamp <= ?4
         ORDER BY timestamp DESC, rowid DESC LIMIT 1",
        rusqlite::params![
            character_name.trim(),
            server_name.trim(),
            currency_key.trim(),
            timestamp
        ],
        |row| {
            Ok(CurrencyQuantityPoint {
                timestamp: row.get(0)?,
                currency_key: row.get(1)?,
                amount: row.get(2)?,
                delta: row.get(3)?,
                source: row.get(4)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("Query error: {e}"))
}

// ── Specta schema export (shared schema contract) ───────────────
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test currency_history_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default().register::<CurrencyQuantityPoint>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    #[test]
    fn test_currency_history_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/currencyHistory.specta.ts",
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::run_migrations;
    use rusqlite::Connection;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().expect("memory db");
        run_migrations(&conn, None).expect("migrations");
        conn
    }

    fn point(conn: &Connection, key: &str) -> Option<CurrencyQuantityPoint> {
        get_currency_quantity_at_for(conn, "Zen", "Dreva", key, "2026-12-31 23:59:59").unwrap()
    }

    #[test]
    fn insert_normalizes_timestamp_and_queries_range_and_point() {
        let conn = setup();
        assert!(
            insert_currency_quantity_history_row(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26T12:00:00Z",
                "GOLD",
                1000,
                0,
                SOURCE_SNAPSHOT_IMPORT,
            )
            .unwrap()
        );
        // Duplicate PK/Timestamp ignored, does not overwrite the first row.
        assert!(
            !insert_currency_quantity_history_row(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:00:00",
                "GOLD",
                9999,
                99,
                SOURCE_PERIODIC,
            )
            .unwrap()
        );
        assert!(
            insert_currency_quantity_history_row(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 13:00:00",
                "GOLD",
                1050,
                50,
                SOURCE_CHAT_EVENT,
            )
            .unwrap()
        );
        assert!(
            insert_currency_quantity_history_row(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 14:00:00",
                "GOLD",
                900,
                -150,
                SOURCE_PERIODIC,
            )
            .unwrap()
        );
        // Other identity/key are isolated.
        insert_currency_quantity_history_row(
            &conn,
            "Alt",
            "Dreva",
            "2026-10-26 13:00:00",
            "GOLD",
            77,
            0,
            SOURCE_PERIODIC,
        )
        .unwrap();
        insert_currency_quantity_history_row(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 13:00:00",
            "FAEENERGY",
            5,
            0,
            SOURCE_PERIODIC,
        )
        .unwrap();

        let range = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 13:00:00",
        )
        .unwrap();
        assert_eq!(range.len(), 2);
        assert_eq!(range[0].amount, 1000);
        assert_eq!(range[0].source, SOURCE_SNAPSHOT_IMPORT);
        assert_eq!(range[1].amount, 1050);
        assert_eq!(range[1].delta, 50);

        let at =
            get_currency_quantity_at_for(&conn, "Zen", "Dreva", "GOLD", "2026-10-26T13:30:00Z")
                .unwrap()
                .unwrap();
        assert_eq!(at.timestamp, "2026-10-26 13:00:00");
        assert_eq!(at.amount, 1050);
        assert!(
            get_currency_quantity_at_for(&conn, "Zen", "Dreva", "GOLD", "2026-10-26 11:59:59")
                .unwrap()
                .is_none()
        );
        assert!(
            get_currency_quantity_history_for(
                &conn,
                "Zen",
                "Dreva",
                "GOLD",
                "2026-10-26 14:00:00",
                "2026-10-26 12:00:00",
            )
            .unwrap()
            .is_empty()
        );
        assert!(
            get_currency_quantity_history_for(&conn, "Zen", "Dreva", "GOLD", "", "2026-10-26")
                .is_err()
        );
        assert!(get_currency_quantity_at_for(&conn, "Zen", "Dreva", "GOLD", "").is_err());
        assert_eq!(point(&conn, "GOLD").unwrap().amount, 900);
    }

    #[test]
    fn snapshot_slices_compute_deltas_against_previous_points() {
        let conn = setup();
        let first = vec![("GOLD".to_string(), 100), ("GUILDCREDITS".to_string(), 5)];
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:00:00",
                &first,
                SOURCE_SNAPSHOT_IMPORT,
            )
            .unwrap(),
            2
        );
        let second = vec![("GOLD".to_string(), 80), ("GUILDCREDITS".to_string(), 5)];
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 13:00:00",
                &second,
                SOURCE_PERIODIC,
            )
            .unwrap(),
            2
        );
        // Replaying the first timestamp is a no-op.
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:00:00",
                &first,
                SOURCE_SNAPSHOT_IMPORT,
            )
            .unwrap(),
            0
        );
        let gold = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 13:00:00",
        )
        .unwrap();
        assert_eq!(gold.len(), 2);
        assert_eq!((gold[0].delta, gold[1].delta), (0, -20));
        let guild = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GUILDCREDITS",
            "2026-10-26 12:00:00",
            "2026-10-26 13:00:00",
        )
        .unwrap();
        assert_eq!((guild[0].delta, guild[1].delta), (0, 0));
    }

    #[test]
    fn snapshot_game_state_rounds_amounts_and_isolates_identity() {
        let conn = setup();
        conn.execute_batch(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES
                ('Zen','Dreva','GOLD',1234.6,'2026-10-26','snapshot'),
                ('Zen','Dreva','FAEENERGY',4.4,'2026-10-26','snapshot'),
                ('Alt','Dreva','GOLD',999,'2026-10-26','snapshot');",
        )
        .unwrap();
        assert_eq!(
            snapshot_game_state_currencies(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:00:00",
                SOURCE_PERIODIC,
            )
            .unwrap(),
            2
        );
        assert_eq!(point(&conn, "GOLD").unwrap().amount, 1235);
        assert_eq!(point(&conn, "FAEENERGY").unwrap().amount, 4);
        assert_eq!(point(&conn, "GOLD").unwrap().source, SOURCE_PERIODIC);
        assert!(
            get_currency_quantity_history_for(
                &conn,
                "Alt",
                "Dreva",
                "GOLD",
                "2026-10-26 00:00:00",
                "2026-10-26 23:59:59",
            )
            .unwrap()
            .is_empty()
        );
    }

    #[test]
    fn chat_delta_uses_anchor_and_aggregates_same_second() {
        let conn = setup();
        conn.execute(
            "INSERT INTO currency_estimate
                (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00',50)",
            [],
        )
        .unwrap();
        // Caller (`accrue_currency_delta`) has already updated delta_since.
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 50,)
                .unwrap()
        );
        let row = point(&conn, "GOLD").unwrap();
        assert_eq!(
            (row.amount, row.delta, row.source.as_str()),
            (1050, 0, "chat_event"),
            "first history point has delta 0 per contract"
        );

        // Two events in the same second aggregate deltas and keep the newest
        // absolute amount.
        conn.execute(
            "UPDATE currency_estimate SET delta_since = 30 WHERE character_name='Zen' AND server_name='Dreva'",
            [],
        )
        .unwrap();
        record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:06:00", "GOLD", -20)
            .unwrap();
        conn.execute(
            "UPDATE currency_estimate SET delta_since = 40 WHERE character_name='Zen' AND server_name='Dreva'",
            [],
        )
        .unwrap();
        record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:06:00", "GOLD", 10)
            .unwrap();
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:05:00",
            "2026-10-26 12:06:00",
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[1].amount, rows[1].delta), (1040, -10));
    }

    #[test]
    fn snapshot_uses_anchored_live_gold_estimate() {
        let conn = setup();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[("GOLD".to_string(), 1000)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO currency_estimate
                (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00',50)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00','snapshot')",
            [],
        )
        .unwrap();
        record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 50)
            .unwrap();
        snapshot_game_state_currencies(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:30:00",
            SOURCE_PERIODIC,
        )
        .unwrap();
        let periodic =
            get_currency_quantity_at_for(&conn, "Zen", "Dreva", "GOLD", "2026-10-26 12:30:00")
                .unwrap()
                .unwrap();
        assert_eq!(periodic.amount, 1050, "anchored live GOLD estimate wins");
        assert_eq!(periodic.delta, 0, "no regression against chat_event level");
        assert_eq!(periodic.source, SOURCE_PERIODIC);
    }

    #[test]
    fn out_of_order_snapshot_refreshes_successor_delta() {
        let conn = setup();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[("GOLD".to_string(), 100)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 14:00:00",
            &[("GOLD".to_string(), 130)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 13:00:00",
            &[("GOLD".to_string(), 110)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 14:00:00",
        )
        .unwrap();
        let deltas: Vec<i64> = rows.iter().map(|p| p.delta).collect();
        assert_eq!(deltas, vec![0, 10, 20], "successor delta recomputed");
    }

    #[test]
    fn chat_delta_same_second_snapshot_collision_supersedes_snapshot() {
        let conn = setup();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[("GOLD".to_string(), 100)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:01:00",
            &[("GOLD".to_string(), 130)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:02:00",
            &[("GOLD".to_string(), 140)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:01:00", "GOLD", 5)
                .unwrap()
        );
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:02:00",
        )
        .unwrap();
        assert_eq!(
            (rows[1].amount, rows[1].delta, rows[1].source.as_str()),
            (135, 35, SOURCE_CHAT_EVENT),
            "snapshot delta + event delta preserved against previous strict amount"
        );
        assert_eq!(
            rows[2].delta, 5,
            "successor delta updated after chat collision"
        );
    }

    #[test]
    fn chat_delta_fallback_accumulates_without_anchor() {
        let conn = setup();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 5)
                .unwrap()
        );
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:06:00", "GOLD", 3)
                .unwrap()
        );
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:10:00",
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].amount, rows[0].delta), (5, 0));
        assert_eq!((rows[1].amount, rows[1].delta), (8, 3));
    }

    #[test]
    fn snapshot_unanchored_gold_keeps_newer_chat_history() {
        let conn = setup();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[("GOLD".to_string(), 1000)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26T12:00:00Z','snapshot')",
            [],
        )
        .unwrap();
        record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 50)
            .unwrap();
        snapshot_game_state_currencies(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:30:00",
            SOURCE_PERIODIC,
        )
        .unwrap();
        let periodic =
            get_currency_quantity_at_for(&conn, "Zen", "Dreva", "GOLD", "2026-10-26 12:30:00")
                .unwrap()
                .unwrap();
        assert_eq!(
            periodic.amount, 1050,
            "newer unanchored chat history wins over stale confirmed row"
        );
        assert_eq!(periodic.delta, 0);
    }

    #[test]
    fn snapshot_unanchored_gold_honors_same_second_chat_override() {
        let conn = setup();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[("GOLD".to_string(), 1000)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26T12:00:00Z','snapshot')",
            [],
        )
        .unwrap();
        // Unanchored chat event at the confirmed second supersedes the row.
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:00:00", "GOLD", 50)
                .unwrap()
        );
        snapshot_game_state_currencies(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:30:00",
            SOURCE_PERIODIC,
        )
        .unwrap();
        let periodic =
            get_currency_quantity_at_for(&conn, "Zen", "Dreva", "GOLD", "2026-10-26 12:30:00")
                .unwrap()
                .unwrap();
        assert_eq!(
            periodic.amount, 1050,
            "same-second chat_event history wins over equal confirmed timestamp"
        );
        assert_eq!(periodic.delta, 0);
    }

    #[test]
    fn chat_delta_at_anchor_timestamp_is_skipped() {
        let conn = setup();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[("GOLD".to_string(), 1000)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO currency_estimate
                (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00',0)",
            [],
        )
        .unwrap();
        assert!(
            !record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:00:00", "GOLD", 50)
                .unwrap(),
            "anchor-equal event is already covered by the export snapshot"
        );
        let row = point(&conn, "GOLD").unwrap();
        assert_eq!((row.amount, row.delta), (1000, 0));
        assert_eq!(row.source, SOURCE_SNAPSHOT_IMPORT);
    }
}
