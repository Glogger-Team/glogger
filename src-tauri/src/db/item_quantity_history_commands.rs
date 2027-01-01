use super::{DbPool, DbRead};
use crate::db::game_state_commands::normalize_contract_ts;
use rusqlite::OptionalExtension;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use tauri::{Emitter, Manager, State};

/// Source labels for `item_quantity_history.snapshot_type`.
pub const SNAPSHOT_IMPORT: &str = "import";
pub const SNAPSHOT_PERIODIC: &str = "periodic";

/// One point-in-time absolute quantity for an item. Counts are stacked totals
/// across every matching snapshot row (inventory = backpack, storage = vaults).
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct ItemQuantityPoint {
    pub timestamp: String,
    pub item_name: String,
    #[specta(type = Option<u32>)]
    pub item_type_id: Option<i64>,
    #[specta(type = i32)]
    pub inventory_count: i64,
    #[specta(type = i32)]
    pub storage_count: i64,
    #[specta(type = i32)]
    pub total_count: i64,
    pub snapshot_type: String,
}

/// Item picker entry: the latest point for one item under an identity.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct ItemQuantityItemSummary {
    pub item_name: String,
    #[specta(type = Option<u32>)]
    pub item_type_id: Option<i64>,
    #[specta(type = i32)]
    pub latest_total: i64,
    pub latest_timestamp: String,
}

fn require_non_empty(field: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        Err(format!("{field} is required"))
    } else {
        Ok(())
    }
}

/// Aggregate report rows by trimmed item name: inventory rows (`is_in_inventory`)
/// add to `inventory_count`, all other rows add to `storage_count`. Type ids
/// collapse to the smallest observed id for determinism.
pub fn aggregate_item_report_items(
    raw: &[(String, Option<i64>, i64, bool)],
) -> Vec<(String, Option<i64>, i64, i64)> {
    let mut grouped: BTreeMap<String, (Option<i64>, i64, i64)> = BTreeMap::new();
    for (item_name, item_type_id, stack_size, is_in_inventory) in raw {
        let name = item_name.trim();
        if name.is_empty() || *stack_size == 0 {
            continue;
        }
        let entry = grouped.entry(name.to_string()).or_insert((None, 0, 0));
        if let Some(tid) = item_type_id {
            entry.0 = Some(match entry.0 {
                Some(prev) => prev.min(*tid),
                None => *tid,
            });
        }
        if *is_in_inventory {
            entry.1 += *stack_size;
        } else {
            entry.2 += *stack_size;
        }
    }
    grouped
        .into_iter()
        .map(|(name, (type_id, inventory, storage))| (name, type_id, inventory, storage))
        .collect()
}

/// Insert one absolute item quantity row with `INSERT OR IGNORE` (replaying a
/// snapshot/import is idempotent). `total_count` is always inventory + storage.
#[allow(clippy::too_many_arguments)]
pub fn insert_item_quantity_history_row(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    item_name: &str,
    item_type_id: Option<i64>,
    inventory_count: i64,
    storage_count: i64,
    snapshot_type: &str,
) -> Result<bool, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("timestamp", timestamp)?;
    require_non_empty("item_name", item_name)?;
    require_non_empty("snapshot_type", snapshot_type)?;
    if inventory_count < 0 || storage_count < 0 {
        return Err("item quantity counts must be non-negative".to_string());
    }
    let timestamp = normalize_contract_ts(timestamp);
    let total_count = inventory_count + storage_count;
    conn.execute(
        "INSERT OR IGNORE INTO item_quantity_history
            (timestamp, character_name, server_name, item_name, item_type_id,
             inventory_count, storage_count, total_count, snapshot_type)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            timestamp,
            character_name.trim(),
            server_name.trim(),
            item_name.trim(),
            item_type_id,
            inventory_count,
            storage_count,
            total_count,
            snapshot_type.trim(),
        ],
    )
    .map(|n| n > 0)
    .map_err(|e| format!("Failed to insert item quantity history: {e}"))
}

fn insert_item_history_marker(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    snapshot_type: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT OR IGNORE INTO item_quantity_history_snapshots
            (timestamp, character_name, server_name, snapshot_type)
         VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![
            timestamp,
            character_name.trim(),
            server_name.trim(),
            snapshot_type.trim()
        ],
    )
    .map(|_| ())
    .map_err(|e| format!("Failed to insert item history snapshot marker: {e}"))
}

/// Whether a complete item-history snapshot (including an empty one) has
/// already been recorded at `timestamp`.
pub fn item_history_snapshot_exists(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
) -> Result<bool, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("timestamp", timestamp)?;
    let timestamp = normalize_contract_ts(timestamp);
    conn.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM item_quantity_history_snapshots
             WHERE character_name = ?1 AND server_name = ?2 AND timestamp = ?3
         )",
        rusqlite::params![character_name.trim(), server_name.trim(), timestamp],
        |row| row.get(0),
    )
    .map_err(|e| format!("Failed to check item history snapshot marker: {e}"))
}

fn positive_items_before(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
) -> Result<Vec<(String, Option<i64>)>, String> {
    let previous_timestamp: Option<String> = conn
        .query_row(
            "SELECT timestamp FROM item_quantity_history_snapshots
             WHERE character_name = ?1 AND server_name = ?2 AND timestamp < ?3
             ORDER BY timestamp DESC LIMIT 1",
            rusqlite::params![character_name.trim(), server_name.trim(), timestamp],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Failed to read previous snapshot marker: {e}"))?;
    let Some(previous_timestamp) = previous_timestamp else {
        return Ok(Vec::new());
    };
    let mut stmt = conn
        .prepare(
            "SELECT item_name, item_type_id
             FROM item_quantity_history
             WHERE character_name = ?1 AND server_name = ?2
               AND timestamp = ?3 AND total_count > 0",
        )
        .map_err(|e| format!("Failed to prepare disappearing-item read: {e}"))?;
    let rows = stmt
        .query_map(
            rusqlite::params![
                character_name.trim(),
                server_name.trim(),
                previous_timestamp
            ],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?)),
        )
        .map_err(|e| format!("Failed to read previous snapshot items: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to collect previous snapshot items: {e}"))
}

/// Record a pre-grouped absolute item snapshot slice. Duplicate
/// `(timestamp, identity, item_name)` rows are ignored. Items that were
/// positive in the immediately preceding snapshot but are absent here receive
/// a zero row at this timestamp so sold-out items drop to 0 instead of
/// flat-lining at their last observed count. When inserting an older snapshot
/// between existing points, positive items absent from the next existing
/// snapshot are zero-filled there too so out-of-order imports cannot leave a
/// stale positive tail.
pub fn record_item_report_slice(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    grouped: &[(String, Option<i64>, i64, i64)],
    snapshot_type: &str,
) -> Result<usize, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("timestamp", timestamp)?;
    require_non_empty("snapshot_type", snapshot_type)?;
    let timestamp = normalize_contract_ts(timestamp);
    insert_item_history_marker(conn, character_name, server_name, &timestamp, snapshot_type)?;
    let current_names: std::collections::HashSet<String> = grouped
        .iter()
        .map(|(name, _, _, _)| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect();
    let previous_positive = positive_items_before(conn, character_name, server_name, &timestamp)?;
    let next_snapshot: Option<(String, String)> = conn
        .query_row(
            "SELECT timestamp, snapshot_type FROM item_quantity_history_snapshots
             WHERE character_name = ?1 AND server_name = ?2 AND timestamp > ?3
             ORDER BY timestamp LIMIT 1",
            rusqlite::params![character_name.trim(), server_name.trim(), timestamp],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| format!("Failed to read next snapshot: {e}"))?;

    let mut inserted = 0usize;
    let mut current_positive: Vec<(String, Option<i64>)> = Vec::new();
    for (item_name, item_type_id, inventory_count, storage_count) in grouped {
        let trimmed = item_name.trim();
        if trimmed.is_empty() {
            continue;
        }
        if *inventory_count + *storage_count > 0 {
            current_positive.push((trimmed.to_string(), *item_type_id));
        }
        if insert_item_quantity_history_row(
            conn,
            character_name,
            server_name,
            &timestamp,
            trimmed,
            *item_type_id,
            *inventory_count,
            *storage_count,
            snapshot_type,
        )? {
            inserted += 1;
        }
    }
    for (previous_name, previous_type_id) in previous_positive {
        if current_names.contains(previous_name.trim()) {
            continue;
        }
        if insert_item_quantity_history_row(
            conn,
            character_name,
            server_name,
            &timestamp,
            &previous_name,
            previous_type_id,
            0,
            0,
            snapshot_type,
        )? {
            inserted += 1;
        }
    }
    if let Some((next_ts, next_type)) = next_snapshot {
        let existing_at_next: std::collections::HashSet<String> = {
            let mut stmt = conn
                .prepare(
                    "SELECT item_name FROM item_quantity_history
                     WHERE character_name = ?1 AND server_name = ?2 AND timestamp = ?3",
                )
                .map_err(|e| format!("Failed to prepare next snapshot items: {e}"))?;
            let rows = stmt
                .query_map(
                    rusqlite::params![character_name.trim(), server_name.trim(), next_ts],
                    |row| row.get::<_, String>(0),
                )
                .map_err(|e| format!("Failed to read next snapshot items: {e}"))?;
            rows.collect::<Result<std::collections::HashSet<_>, _>>()
                .map_err(|e| format!("Failed to collect next snapshot items: {e}"))?
        };
        for (item_name, item_type_id) in current_positive {
            if existing_at_next.contains(&item_name) {
                continue;
            }
            if insert_item_quantity_history_row(
                conn,
                character_name,
                server_name,
                &next_ts,
                &item_name,
                item_type_id,
                0,
                0,
                &next_type,
            )? {
                inserted += 1;
            }
        }
    }
    Ok(inserted)
}

/// Record a raw storage-report item list (name, type id, stack size,
/// is_in_inventory) as one aggregate snapshot slice.
pub fn record_item_report_items(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    raw: &[(String, Option<i64>, i64, bool)],
    snapshot_type: &str,
) -> Result<usize, String> {
    let grouped = aggregate_item_report_items(raw);
    record_item_report_slice(
        conn,
        character_name,
        server_name,
        timestamp,
        &grouped,
        snapshot_type,
    )
}

/// Fill/repair item history from an already-stored inventory snapshot id.
pub fn record_item_history_from_snapshot(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    snapshot_id: i64,
) -> Result<usize, String> {
    let raw: Vec<(String, Option<i64>, i64, bool)> = {
        let mut stmt = conn
            .prepare(
                "SELECT item_name, type_id, stack_size, is_in_inventory
                 FROM character_snapshot_items
                 WHERE item_snapshot_id = ?1",
            )
            .map_err(|e| format!("Failed to prepare snapshot item read: {e}"))?;
        let rows = stmt
            .query_map(rusqlite::params![snapshot_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    Some(row.get::<_, i64>(1)?),
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)? != 0,
                ))
            })
            .map_err(|e| format!("Failed to read snapshot items: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Failed to collect snapshot items: {e}"))?
    };
    record_item_report_items(
        conn,
        character_name,
        server_name,
        timestamp,
        &raw,
        SNAPSHOT_IMPORT,
    )
}

fn merge_state_item(
    grouped: &mut BTreeMap<String, (Option<i64>, i64, i64)>,
    item_name: &str,
    item_type_id: Option<i64>,
    stack_size: i64,
    is_inventory: bool,
) {
    let name = item_name.trim();
    if name.is_empty() || stack_size == 0 {
        return;
    }
    let entry = grouped.entry(name.to_string()).or_insert((None, 0, 0));
    if let Some(tid) = item_type_id {
        entry.0 = Some(match entry.0 {
            Some(prev) => prev.min(tid),
            None => tid,
        });
    }
    if is_inventory {
        entry.1 += stack_size;
    } else {
        entry.2 += stack_size;
    }
}

/// Snapshot the current `game_state_inventory` + `game_state_storage` owned
/// totals aggregated by item name (periodic / session-boundary recording).
pub fn snapshot_current_item_quantities(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    snapshot_type: &str,
) -> Result<usize, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;

    let mut grouped: BTreeMap<String, (Option<i64>, i64, i64)> = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT item_name, item_type_id, stack_size FROM game_state_inventory
                 WHERE character_name = ?1 AND server_name = ?2",
            )
            .map_err(|e| format!("Failed to prepare inventory quantity read: {e}"))?;
        let rows = stmt
            .query_map(
                rusqlite::params![character_name.trim(), server_name.trim()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .map_err(|e| format!("Failed to read inventory quantities: {e}"))?;
        for row in rows {
            let (name, type_id, stack) =
                row.map_err(|e| format!("Failed to read inventory quantity row: {e}"))?;
            merge_state_item(&mut grouped, &name, type_id, stack, true);
        }
    }
    {
        let mut stmt = conn
            .prepare(
                "SELECT item_name, item_type_id, stack_size FROM game_state_storage
                 WHERE character_name = ?1 AND server_name = ?2",
            )
            .map_err(|e| format!("Failed to prepare storage quantity read: {e}"))?;
        let rows = stmt
            .query_map(
                rusqlite::params![character_name.trim(), server_name.trim()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .map_err(|e| format!("Failed to read storage quantities: {e}"))?;
        for row in rows {
            let (name, type_id, stack) =
                row.map_err(|e| format!("Failed to read storage quantity row: {e}"))?;
            merge_state_item(&mut grouped, &name, type_id, stack, false);
        }
    }

    if grouped.is_empty() {
        // No game-state inventory/storage rows were ever observed for this
        // identity (or they were cleared): do not write an authoritative empty
        // snapshot that would zero-fill backfilled/historical quantities.
        return Ok(0);
    }
    let slice: Vec<(String, Option<i64>, i64, i64)> = grouped
        .into_iter()
        .map(|(name, (type_id, inventory, storage))| (name, type_id, inventory, storage))
        .collect();
    record_item_report_slice(
        conn,
        character_name,
        server_name,
        timestamp,
        &slice,
        snapshot_type,
    )
}

/// Transactional wrapper for live periodic/session-boundary item snapshots.
pub fn snapshot_current_item_quantities_atomic(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    timestamp: &str,
    snapshot_type: &str,
) -> Result<usize, String> {
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to start item snapshot transaction: {e}"))?;
    let inserted = snapshot_current_item_quantities(
        &tx,
        character_name,
        server_name,
        timestamp,
        snapshot_type,
    )?;
    tx.commit()
        .map_err(|e| format!("Failed to commit item snapshot: {e}"))?;
    Ok(inserted)
}

#[derive(Debug, Clone)]
struct ParsedItemHistorySnapshot {
    character_name: String,
    server_name: String,
    timestamp: String,
    grouped: Vec<(String, Option<i64>, i64, i64)>,
}

/// Pure filesystem/JSON pass over historical `*_items_*.json` Storage reports.
/// Performs all file reads and parsing before any DB write connection is
/// checked out (db/mod.rs parse-first invariant) and dedupes reports whose
/// timestamps normalize identically.
fn parse_item_reports_dir(
    reports_dir: &Path,
    character_name: &str,
    server_name: &str,
) -> Result<Vec<ParsedItemHistorySnapshot>, String> {
    if !reports_dir.is_dir() {
        return Ok(Vec::new());
    }
    let entries = std::fs::read_dir(reports_dir)
        .map_err(|e| format!("Failed to read Reports directory: {e}"))?;
    let mut files: Vec<std::path::PathBuf> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.ends_with(".json") && name.contains("_items_")
        })
        .map(|entry| entry.path())
        .collect();
    files.sort();

    let mut snapshots = Vec::new();
    let mut seen_timestamps: std::collections::HashSet<(String, String, String)> =
        std::collections::HashSet::new();
    for path in files {
        let contents = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let report: super::inventory_commands::StorageReport = match serde_json::from_str(&contents)
        {
            Ok(r) => r,
            Err(_) => continue,
        };
        if report.report != "Storage" {
            continue;
        }
        let report_character = report.character.trim();
        let report_server = report.server_name.trim();
        if report_character.is_empty()
            || report_character == "???"
            || report_character != character_name.trim()
            || report_server != server_name.trim()
        {
            continue;
        }
        let normalized_timestamp = normalize_contract_ts(&report.timestamp);
        if !seen_timestamps.insert((
            report_character.to_string(),
            report_server.to_string(),
            normalized_timestamp,
        )) {
            continue;
        }
        let raw: Vec<(String, Option<i64>, i64, bool)> = report
            .items
            .iter()
            .map(|item| {
                (
                    item.name.clone(),
                    Some(item.type_id),
                    item.stack_size,
                    item.is_in_inventory.unwrap_or(false),
                )
            })
            .collect();
        snapshots.push(ParsedItemHistorySnapshot {
            character_name: report_character.to_string(),
            server_name: report_server.to_string(),
            timestamp: report.timestamp,
            grouped: aggregate_item_report_items(&raw),
        });
    }
    Ok(snapshots)
}

fn write_parsed_item_history(
    conn: &rusqlite::Connection,
    snapshots: &[ParsedItemHistorySnapshot],
) -> Result<u32, String> {
    if snapshots.is_empty() {
        return Ok(0);
    }
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to start item history backfill transaction: {e}"))?;
    let mut inserted = 0u32;
    for snapshot in snapshots {
        inserted += record_item_report_slice(
            &tx,
            &snapshot.character_name,
            &snapshot.server_name,
            &snapshot.timestamp,
            &snapshot.grouped,
            SNAPSHOT_IMPORT,
        )? as u32;
    }
    tx.commit()
        .map_err(|e| format!("Failed to commit item history backfill: {e}"))?;
    Ok(inserted)
}

/// Backfill item history directly from historical `*_items_*.json` Storage
/// reports for one character/server. Writes only `item_quantity_history`
/// rows (does not touch snapshots or live `game_state_*` inventory), so
/// scanning old files cannot clobber current state. Parses all files first,
/// then writes in one IMMEDIATE transaction.
#[cfg(test)]
pub fn backfill_item_quantity_history_from_reports_dir(
    conn: &rusqlite::Connection,
    reports_dir: &Path,
    character_name: &str,
    server_name: &str,
) -> Result<u32, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    let snapshots = parse_item_reports_dir(reports_dir, character_name, server_name)?;
    write_parsed_item_history(conn, &snapshots)
}

/// Tauri scan command: backfill `item_quantity_history` from the configured
/// game Reports directory for the active character/server. Async +
/// `spawn_blocking`: parse runs off the main thread before the write pool is
/// checked out.
#[tauri::command]
pub async fn backfill_item_quantity_history(
    app: tauri::AppHandle,
    character_name: String,
    server_name: String,
) -> Result<u32, String> {
    require_non_empty("character_name", &character_name)?;
    require_non_empty("server_name", &server_name)?;
    let settings = app
        .try_state::<std::sync::Arc<crate::settings::SettingsManager>>()
        .map(|s| s.inner().clone())
        .ok_or_else(|| "SettingsManager not managed yet".to_string())?;
    let db = app
        .try_state::<DbPool>()
        .map(|s| s.inner().clone())
        .ok_or_else(|| "DbPool not managed yet".to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let current = settings.get();
        if current.game_data_path.is_empty() {
            return Err("Game data path not configured".to_string());
        }
        let reports_dir = Path::new(&current.game_data_path).join("Reports");
        let snapshots = parse_item_reports_dir(&reports_dir, &character_name, &server_name)?;
        let inserted = if snapshots.is_empty() {
            0
        } else {
            let conn = db.get_write().map_err(|e| format!("Database error: {e}"))?;
            write_parsed_item_history(&conn, &snapshots)?
        };
        if inserted > 0 {
            app.emit("game-state-updated", vec!["item_quantity_history"])
                .ok();
        }
        Ok(inserted)
    })
    .await
    .map_err(|e| format!("Backfill task failed: {e}"))?
}

#[tauri::command]
pub fn get_item_quantity_history(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    item_name: String,
    start_ts: String,
    end_ts: String,
) -> Result<Vec<ItemQuantityPoint>, String> {
    let conn = db.get().map_err(|e| format!("Database error: {e}"))?;
    get_item_quantity_history_for(
        &conn,
        &character_name,
        &server_name,
        &item_name,
        &start_ts,
        &end_ts,
    )
}

pub fn get_item_quantity_history_for<C: DbRead + ?Sized>(
    conn: &C,
    character_name: &str,
    server_name: &str,
    item_name: &str,
    start_ts: &str,
    end_ts: &str,
) -> Result<Vec<ItemQuantityPoint>, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("item_name", item_name)?;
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
            "SELECT timestamp, item_name, item_type_id, inventory_count,
                    storage_count, total_count, snapshot_type
             FROM item_quantity_history
             WHERE character_name = ?1 AND server_name = ?2 AND item_name = ?3
               AND timestamp >= ?4 AND timestamp <= ?5
             ORDER BY timestamp, rowid",
        )
        .map_err(|e| format!("Query error: {e}"))?;
    let rows = stmt
        .query_map(
            rusqlite::params![
                character_name.trim(),
                server_name.trim(),
                item_name.trim(),
                start_ts,
                end_ts
            ],
            |row| {
                Ok(ItemQuantityPoint {
                    timestamp: row.get(0)?,
                    item_name: row.get(1)?,
                    item_type_id: row.get(2)?,
                    inventory_count: row.get(3)?,
                    storage_count: row.get(4)?,
                    total_count: row.get(5)?,
                    snapshot_type: row.get(6)?,
                })
            },
        )
        .map_err(|e| format!("Query error: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Row error: {e}"))
}

#[tauri::command]
pub fn get_item_quantity_at(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
    item_name: String,
    timestamp: String,
) -> Result<Option<ItemQuantityPoint>, String> {
    let conn = db.get().map_err(|e| format!("Database error: {e}"))?;
    get_item_quantity_at_for(&conn, &character_name, &server_name, &item_name, &timestamp)
}

pub fn get_item_quantity_at_for<C: DbRead + ?Sized>(
    conn: &C,
    character_name: &str,
    server_name: &str,
    item_name: &str,
    timestamp: &str,
) -> Result<Option<ItemQuantityPoint>, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("item_name", item_name)?;
    require_non_empty("timestamp", timestamp)?;
    let timestamp = normalize_contract_ts(timestamp);
    conn.query_row(
        "SELECT timestamp, item_name, item_type_id, inventory_count,
                storage_count, total_count, snapshot_type
         FROM item_quantity_history
         WHERE character_name = ?1 AND server_name = ?2 AND item_name = ?3
           AND timestamp <= ?4
         ORDER BY timestamp DESC, rowid DESC LIMIT 1",
        rusqlite::params![
            character_name.trim(),
            server_name.trim(),
            item_name.trim(),
            timestamp
        ],
        |row| {
            Ok(ItemQuantityPoint {
                timestamp: row.get(0)?,
                item_name: row.get(1)?,
                item_type_id: row.get(2)?,
                inventory_count: row.get(3)?,
                storage_count: row.get(4)?,
                total_count: row.get(5)?,
                snapshot_type: row.get(6)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("Query error: {e}"))
}

/// Tauri picker command: latest item history point per item for an identity.
#[tauri::command]
pub fn get_item_quantity_items(
    db: State<'_, DbPool>,
    character_name: String,
    server_name: String,
) -> Result<Vec<ItemQuantityItemSummary>, String> {
    let conn = db.get().map_err(|e| format!("Database error: {e}"))?;
    get_item_quantity_items_for(&conn, &character_name, &server_name)
}

pub fn get_item_quantity_items_for<C: DbRead + ?Sized>(
    conn: &C,
    character_name: &str,
    server_name: &str,
) -> Result<Vec<ItemQuantityItemSummary>, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    let mut stmt = conn
        .prepare(
            "SELECT h.item_name, h.item_type_id, h.total_count, h.timestamp
             FROM item_quantity_history h
             JOIN (
                 SELECT item_name, MAX(timestamp) AS max_ts
                 FROM item_quantity_history
                 WHERE character_name = ?1 AND server_name = ?2
                 GROUP BY item_name
             ) latest
               ON latest.item_name = h.item_name
              AND latest.max_ts = h.timestamp
             WHERE h.character_name = ?1 AND h.server_name = ?2
             ORDER BY h.item_name COLLATE NOCASE, h.item_name",
        )
        .map_err(|e| format!("Query error: {e}"))?;
    let rows = stmt
        .query_map(
            rusqlite::params![character_name.trim(), server_name.trim()],
            |row| {
                Ok(ItemQuantityItemSummary {
                    item_name: row.get(0)?,
                    item_type_id: row.get(1)?,
                    latest_total: row.get(2)?,
                    latest_timestamp: row.get(3)?,
                })
            },
        )
        .map_err(|e| format!("Query error: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Row error: {e}"))
}

// ── Specta schema export (shared schema contract) ───────────────
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test item_quantity_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<ItemQuantityPoint>()
        .register::<ItemQuantityItemSummary>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    #[test]
    fn test_item_quantity_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/itemQuantity.specta.ts",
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

    #[test]
    fn insert_aggregates_and_queries_range_and_point() {
        let conn = setup();
        let raw = vec![
            ("Sword".to_string(), Some(9), 2, true),
            ("Sword".to_string(), Some(9), 3, false),
            ("Potion".to_string(), Some(4), 5, false),
        ];
        assert_eq!(
            record_item_report_items(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26T12:00:00Z",
                &raw,
                SNAPSHOT_IMPORT,
            )
            .unwrap(),
            2
        );
        // Duplicate timestamp is a no-op and does not overwrite the first row.
        assert_eq!(
            record_item_report_items(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:00:00",
                &[("Sword".to_string(), Some(9), 99, true)],
                SNAPSHOT_IMPORT,
            )
            .unwrap(),
            0
        );
        assert_eq!(
            record_item_report_items(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 13:00:00",
                &[
                    ("Sword".to_string(), Some(9), 1, true),
                    ("Sword".to_string(), Some(9), 2, false),
                ],
                SNAPSHOT_PERIODIC,
            )
            .unwrap(),
            2,
            "Sword plus zero row for disappeared Potion"
        );
        let rows = get_item_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "Sword",
            "2026-10-26 12:00:00",
            "2026-10-26 13:00:00",
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (
                rows[0].timestamp.as_str(),
                rows[0].inventory_count,
                rows[0].storage_count,
                rows[0].total_count
            ),
            ("2026-10-26 12:00:00", 2, 3, 5)
        );
        assert_eq!(
            (
                rows[1].inventory_count,
                rows[1].storage_count,
                rows[1].total_count
            ),
            (1, 2, 3)
        );
        assert_eq!(rows[1].item_type_id, Some(9));
        let at = get_item_quantity_at_for(&conn, "Zen", "Dreva", "Sword", "2026-10-26T13:30:00Z")
            .unwrap()
            .unwrap();
        assert_eq!(at.timestamp, "2026-10-26 13:00:00");
        let potion =
            get_item_quantity_at_for(&conn, "Zen", "Dreva", "Potion", "2026-10-26 13:00:00")
                .unwrap()
                .unwrap();
        assert_eq!(
            (
                potion.inventory_count,
                potion.storage_count,
                potion.total_count
            ),
            (0, 0, 0),
            "sold-out item drops to zero"
        );
        assert!(
            get_item_quantity_at_for(&conn, "Zen", "Dreva", "Sword", "2026-10-26 11:59:59")
                .unwrap()
                .is_none()
        );
        assert!(
            get_item_quantity_history_for(
                &conn,
                "Zen",
                "Dreva",
                "Sword",
                "2026-10-26 14:00:00",
                "2026-10-26 12:00:00",
            )
            .unwrap()
            .is_empty()
        );
        assert!(
            get_item_quantity_history_for(&conn, "Zen", "Dreva", "Sword", "", "2026-10-26")
                .is_err()
        );
    }

    #[test]
    fn items_summary_returns_latest_row_per_item() {
        let conn = setup();
        record_item_report_items(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[
                ("Sword".to_string(), Some(9), 2, true),
                ("Apple".to_string(), Some(4), 5, false),
            ],
            SNAPSHOT_IMPORT,
        )
        .unwrap();
        record_item_report_items(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 13:00:00",
            &[("Sword".to_string(), Some(9), 1, true)],
            SNAPSHOT_PERIODIC,
        )
        .unwrap();
        let items = get_item_quantity_items_for(&conn, "Zen", "Dreva").unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].item_name, "Apple");
        assert_eq!(items[0].latest_total, 0);
        assert_eq!(items[0].latest_timestamp, "2026-10-26 13:00:00");
        assert_eq!(items[1].item_name, "Sword");
        assert_eq!(items[1].latest_total, 1);
        assert_eq!(items[1].latest_timestamp, "2026-10-26 13:00:00");
        // Other identity is isolated.
        assert!(
            get_item_quantity_items_for(&conn, "Other", "Dreva")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn out_of_order_snapshot_zero_fills_next_snapshot_for_disappeared_items() {
        let conn = setup();
        record_item_report_items(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 13:00:00",
            &[("Sword".to_string(), Some(9), 1, true)],
            SNAPSHOT_PERIODIC,
        )
        .unwrap();
        // Insert an older snapshot containing Potion; Potion is absent from the
        // existing 13:00 snapshot so that next snapshot must gain a zero row.
        record_item_report_items(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 11:00:00",
            &[
                ("Sword".to_string(), Some(9), 1, true),
                ("Potion".to_string(), Some(4), 3, false),
            ],
            SNAPSHOT_IMPORT,
        )
        .unwrap();
        let potion = get_item_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "Potion",
            "2026-10-26 00:00:00",
            "2026-10-26 23:59:59",
        )
        .unwrap();
        assert_eq!(potion.len(), 2);
        assert_eq!(potion[0].total_count, 3);
        assert_eq!(
            (
                potion[1].timestamp.as_str(),
                potion[1].total_count,
                potion[1].snapshot_type.as_str()
            ),
            ("2026-10-26 13:00:00", 0, SNAPSHOT_PERIODIC),
            "next existing snapshot gains zero row for item absent in it"
        );
        assert_eq!(
            get_item_quantity_at_for(&conn, "Zen", "Dreva", "Potion", "2026-10-26 14:00:00")
                .unwrap()
                .unwrap()
                .total_count,
            0,
            "stale positive tail is repaired"
        );
    }

    #[test]
    fn empty_snapshot_marker_zero_fills_out_of_order_positive_snapshots() {
        let conn = setup();
        // T2 is an empty snapshot recorded first: marker exists, no item rows.
        assert_eq!(
            record_item_report_items(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:00:00",
                &[],
                SNAPSHOT_IMPORT
            )
            .unwrap(),
            0
        );
        assert!(
            item_history_snapshot_exists(&conn, "Zen", "Dreva", "2026-10-26 12:00:00").unwrap()
        );
        // Older positive snapshot T1 must zero-fill the next marker T2.
        assert_eq!(
            record_item_report_items(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 11:00:00",
                &[
                    ("Sword".to_string(), Some(9), 5, true),
                    ("Potion".to_string(), Some(4), 2, false),
                ],
                SNAPSHOT_IMPORT,
            )
            .unwrap(),
            4,
            "A/B positives at T1 plus zero rows at empty T2"
        );
        let at_t2 = get_item_quantity_at_for(&conn, "Zen", "Dreva", "Sword", "2026-10-26 12:00:00")
            .unwrap()
            .unwrap();
        assert_eq!(
            (at_t2.timestamp.as_str(), at_t2.total_count),
            ("2026-10-26 12:00:00", 0)
        );
        // T3 A: previous marker T2 has no positive rows, so B stays 0 at T3.
        assert_eq!(
            record_item_report_items(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 13:00:00",
                &[("Sword".to_string(), Some(9), 3, true)],
                SNAPSHOT_IMPORT,
            )
            .unwrap(),
            1
        );
        let potion_at_t3 =
            get_item_quantity_at_for(&conn, "Zen", "Dreva", "Potion", "2026-10-26 13:00:00")
                .unwrap()
                .unwrap();
        assert_eq!(potion_at_t3.total_count, 0);
        assert_eq!(potion_at_t3.timestamp, "2026-10-26 12:00:00");
    }

    #[test]
    fn snapshot_repair_trims_and_skips_blank_names() {
        let conn = setup();
        conn.execute_batch(
            "INSERT INTO character_item_snapshots (id, character_name, server_name, snapshot_timestamp, raw_json)
             VALUES (1,'Zen','Dreva','2026-10-26T12:00:00Z','{}');
             INSERT INTO character_snapshot_items
                (item_snapshot_id, type_id, storage_vault, is_in_inventory, stack_size, item_name)
             VALUES (1, 9, '', 1, 2, '  Sword  '),
                    (1, 9, '', 1, 3, 'Sword'),
                    (1, 4, '', 0, 5, '   '),
                    (1, 4, '', 0, 6, '');",
        )
        .unwrap();
        assert_eq!(
            record_item_history_from_snapshot(&conn, "Zen", "Dreva", "2026-10-26 12:00:00", 1)
                .unwrap(),
            1
        );
        let sword = get_item_quantity_at_for(&conn, "Zen", "Dreva", "Sword", "2026-10-26 12:00:00")
            .unwrap()
            .unwrap();
        assert_eq!((sword.inventory_count, sword.total_count), (5, 5));
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM item_quantity_history", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(rows, 1, "blank names skipped and trimmed names merged");
    }

    #[test]
    fn backfill_reads_historical_report_files_without_duplicate_overwrite() {
        let conn = setup();
        let n = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "item_history_backfill_test_{}_{}",
            std::process::id(),
            n.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("temp reports dir");
        let report = |character: &str, timestamp: &str, items: &str| {
            format!(
                r#"{{"Character":"{character}","ServerName":"Dreva","Timestamp":"{timestamp}","Report":"Storage","ReportVersion":1,"Items":[{items}]}}"#
            )
        };
        let item = |name: &str, stack: i64, in_inv: bool| {
            format!(
                r#"{{"TypeID":9,"StorageVault":"NPC_A","StackSize":{stack},"Name":"{name}","IsInInventory":{in_inv}}}"#
            )
        };
        std::fs::write(
            dir.join("Character_Zen_Dreva_items_2026-10-26-12-00-00Z.json"),
            report(
                "Zen",
                "2026-10-26T12:00:00Z",
                &format!("{},{}", item("Sword", 2, true), item("Potion", 3, false)),
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("Character_Zen_Dreva_items_2026-10-26-13-00-00Z.json"),
            report(
                "Zen",
                "2026-10-26 13:00:00",
                &format!("{},{}", item("Sword", 1, true), item("Potion", 4, false)),
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("Character_Other_Dreva_items_2026-10-26-12-00-00Z.json"),
            report("Other", "2026-10-26T12:00:00Z", &item("Sword", 9, true)),
        )
        .unwrap();
        assert_eq!(
            backfill_item_quantity_history_from_reports_dir(&conn, &dir, "Zen", "Dreva").unwrap(),
            4
        );
        let sword = get_item_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "Sword",
            "2026-10-26 00:00:00",
            "2026-10-26 23:59:59",
        )
        .unwrap();
        assert_eq!(sword.len(), 2);
        assert_eq!((sword[0].inventory_count, sword[0].storage_count), (2, 0));
        assert_eq!((sword[1].inventory_count, sword[1].storage_count), (1, 0));
        // Other characters are excluded; a second scan inserts nothing.
        assert!(
            get_item_quantity_history_for(
                &conn,
                "Other",
                "Dreva",
                "Sword",
                "2026-10-26 00:00:00",
                "2026-10-26 23:59:59",
            )
            .unwrap()
            .is_empty()
        );
        assert_eq!(
            backfill_item_quantity_history_from_reports_dir(&conn, &dir, "Zen", "Dreva").unwrap(),
            0
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn snapshot_current_item_quantities_skips_empty_game_state() {
        let conn = setup();
        record_item_report_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[("Sword".to_string(), Some(9), 5, 0)],
            SNAPSHOT_IMPORT,
        )
        .unwrap();
        assert_eq!(
            snapshot_current_item_quantities_atomic(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:30:00",
                SNAPSHOT_PERIODIC,
            )
            .unwrap(),
            0
        );
        let rows = get_item_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "Sword",
            "2026-10-26 12:00:00",
            "2026-10-26 12:30:00",
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].timestamp, "2026-10-26 12:00:00");
        assert_eq!(rows[0].total_count, 5);
    }

    #[test]
    fn snapshot_current_item_quantities_groups_inventory_and_storage() {
        let conn = setup();
        conn.execute_batch(
            "INSERT INTO game_state_inventory
                (character_name, server_name, instance_id, item_name, item_type_id, stack_size, last_confirmed_at, source)
             VALUES ('Zen','Dreva',-1,'Sword',9,2,'2026-10-26','snapshot'),
                    ('Zen','Dreva',-2,'Sword',9,3,'2026-10-26','snapshot');
             INSERT INTO game_state_storage
                (character_name, server_name, vault_key, instance_id, item_name, item_type_id, stack_size, last_confirmed_at, source)
             VALUES ('Zen','Dreva','NPC_A',-1,'Sword',9,4,'2026-10-26','snapshot'),
                    ('Zen','Dreva','NPC_B',-2,'Potion',4,6,'2026-10-26','snapshot');",
        )
        .unwrap();
        assert_eq!(
            snapshot_current_item_quantities_atomic(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:00:00",
                SNAPSHOT_PERIODIC,
            )
            .unwrap(),
            2
        );
        let sword = get_item_quantity_at_for(&conn, "Zen", "Dreva", "Sword", "2026-10-26 12:00:00")
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                sword.inventory_count,
                sword.storage_count,
                sword.total_count
            ),
            (5, 4, 9)
        );
        assert_eq!(sword.snapshot_type, SNAPSHOT_PERIODIC);
        let potion =
            get_item_quantity_at_for(&conn, "Zen", "Dreva", "Potion", "2026-10-26 12:00:00")
                .unwrap()
                .unwrap();
        assert_eq!((potion.inventory_count, potion.storage_count), (0, 6));
    }
}
