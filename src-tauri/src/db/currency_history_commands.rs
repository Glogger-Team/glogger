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

// ---------------------------------------------------------------------------
// Series invariant and single reducer
// ---------------------------------------------------------------------------
//
// INVARIANT (per character/server/currency timeline ordered by timestamp):
//   1. Timestamps are unique and normalized to space-format naive UTC.
//   2. Every row stores an absolute `amount`.
//   3. `delta(row_i) = row_i.amount - row_{i-1}.amount` (0 for the first row).
//   4. Derived rows (`derived = 1`) are `chat_event` rows, anchored-GOLD
//      `periodic`/`session_boundary` overlay rows, and any `periodic`/
//      `session_boundary` row bounded from an existing history point (non-GOLD
//      or unanchored GOLD): their amount is computed from preceding state, so
//      an earlier point change shifts them. Shifts stop at the next absolute
//      observation (`derived = 0`).
//   5. Absolute observations (`derived = 0`: `snapshot_import`, `manual`, and
//      periodic/session rows recording a fresh confirmed game-state balance)
//      keep authoritative amounts and act as barriers. `snapshot_import` is
//      authoritative and replaces a same-timestamp row (an identical replay is
//      a no-op); other observations fill vacant timestamps only.
//   6. An out-of-order chat event does not overwrite any existing non-chat row
//      at its timestamp (skip). A latest-row same-second chat event may
//      supersede only a derived row or an unanchored (`anchor.is_none()`)
//      absolute row, never a `manual` row; the target preserves the overridden
//      row's `derived` flag (an absolute row stays an absolute barrier).
//   7. Provisional pre-anchor chat rows: `chat_event` rows before the first
//      absolute observation are fallbacks from zero (no baseline existed).
//      The first `snapshot_import` arriving with no absolute observation before
//      its timestamp drops those derived rows before it, making chat-first and
//      report-first arrival orders equivalent.
//
// Every writer loads the local window around its timestamp, runs
// `reduce_series_window`, and persists the diff. No writer computes deltas or
// shifts rows directly.

#[derive(Debug, Clone, PartialEq)]
struct SeriesRow {
    timestamp: String,
    amount: i64,
    delta: i64,
    source: String,
    derived: bool,
}

struct SeriesWindow {
    prev: Option<SeriesRow>,
    existing: Option<SeriesRow>,
    after: Vec<SeriesRow>,
    has_absolute_before: bool,
}

struct ReducedWindow {
    target: Option<SeriesRow>,
    after: Vec<SeriesRow>,
    target_written: bool,
    drop_derived_before: Option<String>,
}

#[derive(Debug, Clone)]
struct ChatAnchor {
    amount: i64,
    at: String,
    delta_since: i64,
}

enum SeriesWrite<'a> {
    Observation {
        timestamp: String,
        amount: i64,
        source: &'a str,
    },
    Chat {
        timestamp: String,
        delta: i64,
    },
}

impl SeriesWrite<'_> {
    fn timestamp(&self) -> &str {
        match self {
            SeriesWrite::Observation { timestamp, .. } | SeriesWrite::Chat { timestamp, .. } => {
                timestamp
            }
        }
    }
}

fn load_chat_anchor(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
) -> Result<Option<ChatAnchor>, String> {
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
    Ok(anchored.and_then(|(amount, at, delta_since)| {
        at.map(|at| ChatAnchor {
            amount,
            at: normalize_contract_ts(&at),
            delta_since,
        })
    }))
}

fn unchanged_window(window: &SeriesWindow) -> ReducedWindow {
    ReducedWindow {
        target: window.existing.clone(),
        after: window.after.clone(),
        target_written: false,
        drop_derived_before: None,
    }
}

/// Apply `shift` to derived rows after the target until the next absolute
/// observation, then recompute every delta in the reduced window.
fn shift_and_recompute_deltas(
    prev: Option<&SeriesRow>,
    target: Option<&mut SeriesRow>,
    after: &[SeriesRow],
    shift: i64,
    shift_before: Option<&str>,
) -> Vec<SeriesRow> {
    let mut rows = after.to_vec();
    let mut absolute_observation_seen = false;
    for row in rows.iter_mut() {
        let before_limit = shift_before.is_none_or(|limit| row.timestamp.as_str() < limit);
        if row.derived && !absolute_observation_seen && before_limit {
            row.amount += shift;
        } else if !row.derived {
            absolute_observation_seen = true;
        }
    }
    let mut prev_amount = prev.map(|p| p.amount);
    if let Some(target) = target {
        target.delta = prev_amount.map_or(0, |amount| target.amount - amount);
        prev_amount = Some(target.amount);
    }
    for row in rows.iter_mut() {
        row.delta = prev_amount.map_or(0, |amount| row.amount - amount);
        prev_amount = Some(row.amount);
    }
    rows
}

/// The single reducer for all currency history mutations.
fn reduce_series_window(
    window: &SeriesWindow,
    write: &SeriesWrite<'_>,
    anchor: Option<&ChatAnchor>,
    derived_write: bool,
) -> Result<ReducedWindow, String> {
    let timestamp = write.timestamp();
    match write {
        SeriesWrite::Observation {
            timestamp: _,
            amount,
            source,
        } => {
            let source = source.trim();
            if let Some(existing) = &window.existing {
                if source != SOURCE_SNAPSHOT_IMPORT
                    || (existing.amount == *amount
                        && existing.source == source
                        && existing.derived == derived_write)
                {
                    return Ok(unchanged_window(window));
                }
                let drop_provisional =
                    source == SOURCE_SNAPSHOT_IMPORT && !window.has_absolute_before;
                let prev_target = if drop_provisional {
                    None
                } else {
                    window.prev.as_ref()
                };
                let shift = *amount - existing.amount;
                let mut target = SeriesRow {
                    timestamp: timestamp.to_string(),
                    amount: *amount,
                    delta: 0,
                    source: source.to_string(),
                    derived: derived_write,
                };
                let after = shift_and_recompute_deltas(
                    prev_target,
                    Some(&mut target),
                    &window.after,
                    shift,
                    anchor
                        .filter(|anchor| timestamp < anchor.at.as_str())
                        .map(|anchor| anchor.at.as_str()),
                );
                Ok(ReducedWindow {
                    target: Some(target),
                    after,
                    target_written: true,
                    drop_derived_before: if drop_provisional {
                        Some(timestamp.to_string())
                    } else {
                        None
                    },
                })
            } else {
                let drop_provisional =
                    source == SOURCE_SNAPSHOT_IMPORT && !window.has_absolute_before;
                let prev_target = if drop_provisional {
                    None
                } else {
                    window.prev.as_ref()
                };
                let base_amount = match &window.prev {
                    Some(prev) => prev.amount,
                    None => match anchor {
                        Some(anchor) if timestamp >= anchor.at.as_str() => anchor.amount,
                        Some(_) => 0,
                        None => 0,
                    },
                };
                // A derived observation reflects the already-current level at
                // its timestamp; inserting it re-derives deltas only.
                let shift = if derived_write {
                    0
                } else {
                    *amount - base_amount
                };
                let mut target = SeriesRow {
                    timestamp: timestamp.to_string(),
                    amount: *amount,
                    delta: 0,
                    source: source.to_string(),
                    derived: derived_write,
                };
                let after = shift_and_recompute_deltas(
                    prev_target,
                    Some(&mut target),
                    &window.after,
                    shift,
                    anchor
                        .filter(|anchor| timestamp < anchor.at.as_str())
                        .map(|anchor| anchor.at.as_str()),
                );
                Ok(ReducedWindow {
                    target: Some(target),
                    after,
                    target_written: true,
                    drop_derived_before: if drop_provisional {
                        Some(timestamp.to_string())
                    } else {
                        None
                    },
                })
            }
        }
        SeriesWrite::Chat {
            timestamp: _,
            delta,
        } => {
            if anchor.is_some_and(|anchor| timestamp == anchor.at.as_str()) {
                return Ok(unchanged_window(window));
            }
            if window.prev.is_none() && anchor.is_some_and(|a| timestamp < a.at.as_str()) {
                return Ok(unchanged_window(window));
            }
            let out_of_order = !window.after.is_empty();
            if let Some(existing) = &window.existing {
                if out_of_order && existing.source != SOURCE_CHAT_EVENT {
                    return Ok(unchanged_window(window));
                }
                if existing.source == "manual" {
                    return Ok(unchanged_window(window));
                }
                if !existing.derived && anchor.is_some() {
                    return Ok(unchanged_window(window));
                }
                let shift = *delta;
                let mut target = SeriesRow {
                    timestamp: timestamp.to_string(),
                    amount: existing.amount + delta,
                    delta: 0,
                    source: SOURCE_CHAT_EVENT.to_string(),
                    derived: existing.derived,
                };
                let after = shift_and_recompute_deltas(
                    window.prev.as_ref(),
                    Some(&mut target),
                    &window.after,
                    shift,
                    None,
                );
                return Ok(ReducedWindow {
                    target: Some(target),
                    after,
                    target_written: true,
                    drop_derived_before: None,
                });
            }

            let (amount, shift) = if out_of_order {
                let base_amount = match (&window.prev, anchor) {
                    (Some(prev), _) => prev.amount,
                    (None, Some(anchor)) if timestamp > anchor.at.as_str() => anchor.amount,
                    _ => 0,
                };
                (base_amount + delta, *delta)
            } else {
                let amount = match anchor {
                    Some(anchor) if timestamp > anchor.at.as_str() => match &window.prev {
                        Some(prev) if prev.timestamp.as_str() > anchor.at.as_str() => {
                            prev.amount + delta
                        }
                        _ => anchor.amount + anchor.delta_since,
                    },
                    _ => window
                        .prev
                        .as_ref()
                        .map_or(*delta, |prev| prev.amount + delta),
                };
                (amount, 0)
            };
            let mut target = SeriesRow {
                timestamp: timestamp.to_string(),
                amount,
                delta: 0,
                source: SOURCE_CHAT_EVENT.to_string(),
                derived: true,
            };
            let after = shift_and_recompute_deltas(
                window.prev.as_ref(),
                Some(&mut target),
                &window.after,
                shift,
                None,
            );
            Ok(ReducedWindow {
                target: Some(target),
                after,
                target_written: true,
                drop_derived_before: None,
            })
        }
    }
}

fn series_row_from_sql(row: &rusqlite::Row<'_>) -> rusqlite::Result<SeriesRow> {
    Ok(SeriesRow {
        timestamp: row.get(0)?,
        amount: row.get(1)?,
        delta: row.get(2)?,
        source: row.get(3)?,
        derived: row.get::<_, i64>(4)? != 0,
    })
}

/// Load `prev` (< timestamp), `existing` (== timestamp), and `after` rows up
/// to and including the first absolute observation (the rebase barrier).
fn load_series_window(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    timestamp: &str,
) -> Result<SeriesWindow, String> {
    let prev = conn
        .query_row(
            "SELECT timestamp, amount, delta, source, derived FROM currency_quantity_history
             WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
               AND timestamp < ?4
             ORDER BY timestamp DESC LIMIT 1",
            rusqlite::params![character_name, server_name, currency_key, timestamp],
            series_row_from_sql,
        )
        .optional()
        .map_err(|e| format!("Failed to read prior currency history: {e}"))?;
    let existing = conn
        .query_row(
            "SELECT timestamp, amount, delta, source, derived FROM currency_quantity_history
             WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
               AND timestamp = ?4",
            rusqlite::params![character_name, server_name, currency_key, timestamp],
            series_row_from_sql,
        )
        .optional()
        .map_err(|e| format!("Failed to read existing currency history: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT timestamp, amount, delta, source, derived FROM currency_quantity_history
             WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
               AND timestamp > ?4
             ORDER BY timestamp",
        )
        .map_err(|e| format!("Failed to prepare later currency history: {e}"))?;
    let mut rows = stmt
        .query(rusqlite::params![
            character_name,
            server_name,
            currency_key,
            timestamp
        ])
        .map_err(|e| format!("Failed to read later currency history: {e}"))?;
    let mut after = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|e| format!("Failed to read later currency history: {e}"))?
    {
        let row = series_row_from_sql(row)
            .map_err(|e| format!("Failed to read later currency history: {e}"))?;
        let is_barrier = !row.derived;
        after.push(row);
        if is_barrier {
            break;
        }
    }
    let has_absolute_before: bool = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM currency_quantity_history
                WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
                  AND timestamp < ?4 AND derived = 0
             )",
            rusqlite::params![character_name, server_name, currency_key, timestamp],
            |row| row.get(0),
        )
        .map_err(|e| format!("Failed to read absolute currency history: {e}"))?;
    Ok(SeriesWindow {
        prev,
        existing,
        after,
        has_absolute_before,
    })
}

/// Persist the reducer diff for one window.
fn persist_series_window(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    old: &SeriesWindow,
    new: &ReducedWindow,
) -> Result<bool, String> {
    let character_name = character_name.trim();
    let server_name = server_name.trim();
    let currency_key = currency_key.trim();
    let mut changed = false;
    if let Some(before) = &new.drop_derived_before {
        conn.execute(
            "DELETE FROM currency_quantity_history
             WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
               AND timestamp < ?4 AND derived = 1",
            rusqlite::params![character_name, server_name, currency_key, before],
        )
        .map_err(|e| format!("Failed to drop provisional currency history: {e}"))?;
        changed = true;
    }
    let written_target = if new.target != old.existing {
        new.target.as_ref()
    } else {
        None
    };
    if let Some(target) = written_target {
        if old.existing.is_some() {
            conn.execute(
                "UPDATE currency_quantity_history
                 SET amount = ?1, delta = ?2, source = ?3, derived = ?4
                 WHERE character_name = ?5 AND server_name = ?6
                   AND currency_key = ?7 AND timestamp = ?8",
                rusqlite::params![
                    target.amount,
                    target.delta,
                    target.source,
                    target.derived as i64,
                    character_name,
                    server_name,
                    currency_key,
                    target.timestamp
                ],
            )
            .map_err(|e| format!("Failed to update currency history: {e}"))?;
        } else {
            conn.execute(
                "INSERT INTO currency_quantity_history
                    (timestamp, character_name, server_name, currency_key, amount, delta, source, derived)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                rusqlite::params![
                    target.timestamp,
                    character_name,
                    server_name,
                    currency_key,
                    target.amount,
                    target.delta,
                    target.source,
                    target.derived as i64
                ],
            )
            .map_err(|e| format!("Failed to insert currency history: {e}"))?;
        }
        changed = true;
    }
    for (old_row, new_row) in old.after.iter().zip(new.after.iter()) {
        if old_row != new_row {
            conn.execute(
                "UPDATE currency_quantity_history
                 SET amount = ?1, delta = ?2, source = ?3, derived = ?4
                 WHERE character_name = ?5 AND server_name = ?6
                   AND currency_key = ?7 AND timestamp = ?8",
                rusqlite::params![
                    new_row.amount,
                    new_row.delta,
                    new_row.source,
                    new_row.derived as i64,
                    character_name,
                    server_name,
                    currency_key,
                    new_row.timestamp
                ],
            )
            .map_err(|e| format!("Failed to update currency history: {e}"))?;
            changed = true;
        }
    }
    Ok(changed)
}

/// Apply one history write through the reducer and persist the diff. Chat rows
/// are always derived; observations default to absolute unless a writer passes
/// an explicit derived kind via `apply_series_write_kind`.
fn apply_series_write(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    write: &SeriesWrite<'_>,
) -> Result<bool, String> {
    let derived = match write {
        SeriesWrite::Chat { .. } => true,
        SeriesWrite::Observation { source, .. } => source.trim() == SOURCE_CHAT_EVENT,
    };
    apply_series_write_kind(
        conn,
        character_name,
        server_name,
        currency_key,
        write,
        derived,
    )
}

fn apply_series_write_kind(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    write: &SeriesWrite<'_>,
    derived_write: bool,
) -> Result<bool, String> {
    require_non_empty("character_name", character_name)?;
    require_non_empty("server_name", server_name)?;
    require_non_empty("currency_key", currency_key)?;
    require_non_empty("timestamp", write.timestamp())?;
    let timestamp = normalize_contract_ts(write.timestamp());
    let normalized = match write {
        SeriesWrite::Observation { amount, source, .. } => {
            require_non_empty("source", source)?;
            SeriesWrite::Observation {
                timestamp: timestamp.clone(),
                amount: *amount,
                source: source.trim(),
            }
        }
        SeriesWrite::Chat { delta, .. } => SeriesWrite::Chat {
            timestamp: timestamp.clone(),
            delta: *delta,
        },
    };
    let character_name = character_name.trim();
    let server_name = server_name.trim();
    let currency_key = currency_key.trim();
    let anchor = load_chat_anchor(conn, character_name, server_name, currency_key)?;
    let window = load_series_window(conn, character_name, server_name, currency_key, &timestamp)?;
    let derived_write = derived_write || matches!(write, SeriesWrite::Chat { .. });
    let reduced = reduce_series_window(&window, &normalized, anchor.as_ref(), derived_write)?;
    persist_series_window(
        conn,
        character_name,
        server_name,
        currency_key,
        &window,
        &reduced,
    )?;
    Ok(reduced.target_written)
}

/// Latest recorded timestamp and amount at/before `timestamp`.
fn latest_row_at_or_before(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    timestamp: &str,
) -> Result<Option<(String, i64)>, String> {
    conn.query_row(
        "SELECT timestamp, amount FROM currency_quantity_history
         WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
           AND timestamp <= ?4
         ORDER BY timestamp DESC, rowid DESC LIMIT 1",
        rusqlite::params![
            character_name.trim(),
            server_name.trim(),
            currency_key.trim(),
            timestamp
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(|e| format!("Failed to read prior currency history: {e}"))
}

/// Latest recorded timestamp for one identity/currency, if any.
fn latest_history_timestamp(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT timestamp FROM currency_quantity_history
         WHERE character_name = ?1 AND server_name = ?2 AND currency_key = ?3
         ORDER BY timestamp DESC, rowid DESC LIMIT 1",
        rusqlite::params![
            character_name.trim(),
            server_name.trim(),
            currency_key.trim()
        ],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| format!("Failed to read latest currency history: {e}"))
}

/// Record a batch of absolute currency values for one timestamp (report import,
/// periodic snapshot, or session boundary). Every currency goes through the
/// series reducer: observations are authoritative/barrier rows per the
/// invariant, chat rows are rebased up to the next observation, and deltas are
/// re-derived for the reduced window. Identical `snapshot_import` replay and
/// duplicate non-import timestamps are no-ops.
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
    let character = character_name.trim();
    let server = server_name.trim();
    let source = source.trim();
    let mut written = 0usize;
    for (currency_key, amount) in currencies {
        let currency_key = currency_key.trim();
        if currency_key.is_empty() {
            continue;
        }
        let write = SeriesWrite::Observation {
            timestamp: timestamp.clone(),
            amount: *amount,
            source,
        };
        if apply_series_write(conn, character, server, currency_key, &write)? {
            written += 1;
        }
    }
    Ok(written)
}

/// Bound a game-state currency balance to the snapshot timestamp: returns the
/// amount to record plus whether it is a derived history bound (true) or the
/// fresh confirmed game-state value (false), or `None` when the row must be
/// dropped because no history point exists at/before the snapshot while the
/// confirmation and later history lie in the future.
fn bounded_snapshot_amount(
    conn: &rusqlite::Connection,
    character_name: &str,
    server_name: &str,
    currency_key: &str,
    snapshot_ts: &str,
    game_amount: i64,
    last_confirmed: Option<&str>,
) -> Result<Option<(i64, bool)>, String> {
    let latest_before =
        latest_row_at_or_before(conn, character_name, server_name, currency_key, snapshot_ts)?;
    let later_history_exists =
        latest_history_timestamp(conn, character_name, server_name, currency_key)?
            .is_some_and(|latest| normalize_contract_ts(&latest).as_str() > snapshot_ts);
    let last_confirmed_norm = last_confirmed.map(normalize_contract_ts);
    let confirmed_after_snapshot = last_confirmed_norm
        .as_deref()
        .is_some_and(|lc| lc > snapshot_ts);
    match latest_before {
        Some((hist_ts, hist_amount)) => {
            let hist_norm = normalize_contract_ts(&hist_ts);
            let use_hist = confirmed_after_snapshot
                || match &last_confirmed_norm {
                    Some(lc) => hist_norm.as_str() >= lc.as_str(),
                    None => later_history_exists,
                };
            Ok(Some(if use_hist {
                (hist_amount, true)
            } else {
                (game_amount, false)
            }))
        }
        None => {
            if confirmed_after_snapshot && later_history_exists {
                Ok(None)
            } else {
                Ok(Some((game_amount, false)))
            }
        }
    }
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
            "SELECT currency_name, amount, last_confirmed_at FROM game_state_currencies
             WHERE character_name = ?1 AND server_name = ?2
             ORDER BY currency_name",
        )
        .map_err(|e| format!("Failed to prepare currency snapshot read: {e}"))?;
    let rows = stmt
        .query_map(
            rusqlite::params![character_name.trim(), server_name.trim()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, f64>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .map_err(|e| format!("Failed to read game state currencies: {e}"))?;
    let mut raw_currencies = Vec::new();
    for row in rows {
        let (key, amount, last_confirmed) =
            row.map_err(|e| format!("Failed to read game state currency: {e}"))?;
        raw_currencies.push((key, amount.round() as i64, last_confirmed));
    }
    drop(stmt);

    let snapshot_ts = normalize_contract_ts(timestamp);
    let mut currencies: Vec<(String, i64, bool)> = Vec::new();
    let mut gold_state: Option<(i64, Option<String>)> = None;
    for (key, amount, last_confirmed) in raw_currencies {
        if key == "GOLD" {
            gold_state = Some((amount, last_confirmed));
            continue;
        }
        if let Some((bounded, derived)) = bounded_snapshot_amount(
            conn,
            character_name,
            server_name,
            &key,
            &snapshot_ts,
            amount,
            last_confirmed.as_deref(),
        )? {
            currencies.push((key, bounded, derived));
        }
    }

    let anchored_gold: Option<(i64, String, i64)> = conn
        .query_row(
            "SELECT anchor_amount, anchor_at, delta_since FROM currency_estimate
             WHERE character_name = ?1 AND server_name = ?2
               AND currency_name = 'GOLD' AND anchor_at IS NOT NULL",
            rusqlite::params![character_name.trim(), server_name.trim()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| format!("Failed to read anchored currency estimate: {e}"))?;
    if let Some((anchor_amount, anchor_at, delta_since)) = anchored_gold {
        let latest_before =
            latest_row_at_or_before(conn, character_name, server_name, "GOLD", &snapshot_ts)?;
        let later_history_exists =
            latest_history_timestamp(conn, character_name, server_name, "GOLD")?.is_some_and(
                |latest| normalize_contract_ts(&latest).as_str() > snapshot_ts.as_str(),
            );
        // A snapshot before the anchor cannot use the future anchor level: if
        // a bounded earlier point exists use it, otherwise drop GOLD entirely
        // (matching non-GOLD bounded_snapshot_amount).
        let live_amount: Option<i64> = match &latest_before {
            Some((row_ts, row_amount)) => {
                if row_ts.as_str() > anchor_at.as_str() || later_history_exists {
                    Some(*row_amount)
                } else if snapshot_ts.as_str() >= anchor_at.as_str() {
                    Some(anchor_amount + delta_since)
                } else {
                    Some(*row_amount)
                }
            }
            None => {
                if snapshot_ts.as_str() >= anchor_at.as_str() {
                    if later_history_exists {
                        Some(anchor_amount)
                    } else {
                        Some(anchor_amount + delta_since)
                    }
                } else {
                    None
                }
            }
        };
        if let Some(live_amount) = live_amount {
            currencies.push(("GOLD".to_string(), live_amount, true));
        }
    } else if let Some((gold_amount, last_confirmed)) = gold_state {
        let bounded = bounded_snapshot_amount(
            conn,
            character_name,
            server_name,
            "GOLD",
            &snapshot_ts,
            gold_amount,
            last_confirmed.as_deref(),
        )?;
        if let Some((bounded, derived)) = bounded {
            currencies.push(("GOLD".to_string(), bounded, derived));
        }
    }
    currencies.sort_by(|a, b| a.0.cmp(&b.0));

    let mut written = 0usize;
    for (currency_key, amount, derived) in &currencies {
        let write = SeriesWrite::Observation {
            timestamp: timestamp.to_string(),
            amount: *amount,
            source,
        };
        if apply_series_write_kind(
            conn,
            character_name,
            server_name,
            currency_key,
            &write,
            *derived,
        )? {
            written += 1;
        }
    }
    Ok(written)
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

/// Record one live chat-derived currency delta through the series reducer.
/// `currency_estimate` supplies the optional anchor context (anchor amount,
/// anchor timestamp, accumulated delta since anchor); the reducer owns all
/// skip/conflict/rebasing/delta rules against the stored timeline.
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
    let write = SeriesWrite::Chat {
        timestamp: event_ts.to_string(),
        delta,
    };
    apply_series_write(conn, character_name, server_name, currency_key, &write)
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
    source: String,
) -> Result<bool, String> {
    let conn = db.get_write().map_err(|e| format!("Database error: {e}"))?;
    let tx = rusqlite::Transaction::new_unchecked(&conn, rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Database error: {e}"))?;
    let write = SeriesWrite::Observation {
        timestamp,
        amount,
        source: &source,
    };
    let inserted = apply_series_write(&tx, &character_name, &server_name, &currency_key, &write)?;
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
            apply_series_write(
                &conn,
                "Zen",
                "Dreva",
                "GOLD",
                &SeriesWrite::Observation {
                    timestamp: "2026-10-26T12:00:00Z".to_string(),
                    amount: 1000,
                    source: SOURCE_SNAPSHOT_IMPORT,
                },
            )
            .unwrap()
        );
        // Duplicate PK/Timestamp ignored, does not overwrite the first row.
        assert!(
            !apply_series_write(
                &conn,
                "Zen",
                "Dreva",
                "GOLD",
                &SeriesWrite::Observation {
                    timestamp: "2026-10-26 12:00:00".to_string(),
                    amount: 9999,
                    source: SOURCE_PERIODIC,
                },
            )
            .unwrap()
        );
        assert!(
            apply_series_write(
                &conn,
                "Zen",
                "Dreva",
                "GOLD",
                &SeriesWrite::Chat {
                    timestamp: "2026-10-26T13:00:00Z".to_string(),
                    delta: 50,
                },
            )
            .unwrap()
        );
        assert!(
            apply_series_write(
                &conn,
                "Zen",
                "Dreva",
                "GOLD",
                &SeriesWrite::Observation {
                    timestamp: "2026-10-26 14:00:00".to_string(),
                    amount: 900,
                    source: SOURCE_PERIODIC,
                },
            )
            .unwrap()
        );
        // Other identity/key are isolated.
        apply_series_write(
            &conn,
            "Alt",
            "Dreva",
            "GOLD",
            &SeriesWrite::Observation {
                timestamp: "2026-10-26 13:00:00".to_string(),
                amount: 77,
                source: SOURCE_PERIODIC,
            },
        )
        .unwrap();
        apply_series_write(
            &conn,
            "Zen",
            "Dreva",
            "FAEENERGY",
            &SeriesWrite::Observation {
                timestamp: "2026-10-26 13:00:00".to_string(),
                amount: 5,
                source: SOURCE_PERIODIC,
            },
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
        // Caller (`accrue_currency_delta`) has already updated delta_since and
        // inserted the council_events ledger row.
        conn.execute_batch(
            "INSERT INTO council_events
                (character_name, server_name, event_ts, delta, kind, source_line_id)
             VALUES ('Zen','Dreva','2026-10-26 12:05:00',50,'coins_looted','test:1');",
        )
        .unwrap();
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
        conn.execute_batch(
            "INSERT INTO council_events
                (character_name, server_name, event_ts, delta, kind, source_line_id)
             VALUES ('Zen','Dreva','2026-10-26 12:06:00',-20,'councils_changed','test:2');",
        )
        .unwrap();
        record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:06:00", "GOLD", -20)
            .unwrap();
        conn.execute(
            "UPDATE currency_estimate SET delta_since = 40 WHERE character_name='Zen' AND server_name='Dreva'",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO council_events
                (character_name, server_name, event_ts, delta, kind, source_line_id)
             VALUES ('Zen','Dreva','2026-10-26 12:06:00',10,'councils_changed','test:3');",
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
        conn.execute_batch(
            "INSERT INTO council_events
                (character_name, server_name, event_ts, delta, kind, source_line_id)
             VALUES ('Zen','Dreva','2026-10-26 12:05:00',50,'coins_looted','test:1');",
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
    fn chat_delta_same_second_snapshot_import_is_ignored() {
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
            !record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:01:00", "GOLD", 5)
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
            (130, 30, SOURCE_SNAPSHOT_IMPORT),
            "authoritative snapshot import row is not overwritten by same-second chat"
        );
        assert_eq!(
            rows[2].delta, 10,
            "later rows are not rebased when the snapshot import is authoritative"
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
    fn out_of_order_periodic_snapshot_bounds_anchored_gold_overlay() {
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
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00',110)",
            [],
        )
        .unwrap();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:10:00", "GOLD", 110)
                .unwrap()
        );
        conn.execute(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES ('Zen','Dreva','GOLD',1110,'2026-10-26T12:10:00Z','snapshot')",
            [],
        )
        .unwrap();
        snapshot_game_state_currencies(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:05:00",
            SOURCE_PERIODIC,
        )
        .unwrap();
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:10:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 1000, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:05:00", 1000, 0, SOURCE_PERIODIC),
                ("2026-10-26 12:10:00", 1110, 110, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn out_of_order_periodic_snapshot_bounds_unanchored_gold_overlay() {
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
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:10:00", "GOLD", 50)
                .unwrap()
        );
        conn.execute(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES ('Zen','Dreva','GOLD',150,'2026-10-26T12:10:00Z','snapshot')",
            [],
        )
        .unwrap();
        snapshot_game_state_currencies(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:05:00",
            SOURCE_PERIODIC,
        )
        .unwrap();
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:10:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 100, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:05:00", 100, 0, SOURCE_PERIODIC),
                ("2026-10-26 12:10:00", 150, 50, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn out_of_order_periodic_snapshot_bounds_non_gold_rows() {
        let conn = setup();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[("FAEENERGY".to_string(), 5)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:10:00",
            &[("FAEENERGY".to_string(), 8)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES ('Zen','Dreva','FAEENERGY',8,'2026-10-26T12:10:00Z','snapshot')",
            [],
        )
        .unwrap();
        snapshot_game_state_currencies(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:05:00",
            SOURCE_PERIODIC,
        )
        .unwrap();
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "FAEENERGY",
            "2026-10-26 12:00:00",
            "2026-10-26 12:10:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 5, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:05:00", 5, 0, SOURCE_PERIODIC),
                ("2026-10-26 12:10:00", 8, 3, SOURCE_SNAPSHOT_IMPORT),
            ]
        );
    }

    #[test]
    fn observation_before_anchored_first_chat_row_does_not_shift_chat() {
        let conn = setup();
        conn.execute(
            "INSERT INTO currency_estimate
                (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00',50)",
            [],
        )
        .unwrap();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 50)
                .unwrap()
        );
        assert!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:03:00",
                &[("GOLD".to_string(), 1000)],
                SOURCE_PERIODIC,
            )
            .unwrap()
                == 1
        );
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:05:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:03:00", 1000, 0, SOURCE_PERIODIC),
                ("2026-10-26 12:05:00", 1050, 50, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn provisional_drop_keeps_deleted_row_level_as_shift_base() {
        let conn = setup();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:00:00", "GOLD", 50)
                .unwrap()
        );
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 30)
                .unwrap()
        );
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:03:00",
                &[("GOLD".to_string(), 1100)],
                SOURCE_SNAPSHOT_IMPORT,
            )
            .unwrap(),
            1
        );
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:05:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:03:00", 1100, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:05:00", 1130, 30, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn pre_anchor_fallback_chat_dropped_when_anchor_report_arrives() {
        let conn = setup();
        // Unanchored live chat at 12:05 (+50) records fallback amount 50.
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 50)
                .unwrap()
        );
        let fallback = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:05:00",
        )
        .unwrap();
        assert_eq!(
            fallback
                .iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta))
                .collect::<Vec<_>>(),
            vec![("2026-10-26 12:05:00", 50, 0)]
        );
        // Later report at 12:10 (anchor 1100@12:10) arrives with no absolute
        // observation before it: the provisional fallback row is dropped,
        // matching report-first arrival where the pre-anchor chat is skipped.
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:10:00",
                &[("GOLD".to_string(), 1100)],
                SOURCE_SNAPSHOT_IMPORT,
            )
            .unwrap(),
            1
        );
        conn.execute(
            "INSERT INTO currency_estimate
                (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
             VALUES ('Zen','Dreva','GOLD',1100,'2026-10-26 12:10:00',0)",
            [],
        )
        .unwrap();
        let after_report = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:10:00",
        )
        .unwrap();
        assert_eq!(
            after_report
                .iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![("2026-10-26 12:10:00", 1100, 0, SOURCE_SNAPSHOT_IMPORT)]
        );
        // Older report at 12:00 inserts an absolute point; no fabricated chat
        // row reappears.
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:00:00",
                &[("GOLD".to_string(), 1000)],
                SOURCE_SNAPSHOT_IMPORT,
            )
            .unwrap(),
            1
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
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 1000, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:10:00", 1100, 100, SOURCE_SNAPSHOT_IMPORT),
            ]
        );
    }

    #[test]
    fn pre_anchor_chat_without_earlier_history_point_is_skipped() {
        let conn = setup();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:05:00",
            &[("GOLD".to_string(), 1000)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO currency_estimate
                (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:05:00',0)",
            [],
        )
        .unwrap();
        assert!(
            !record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:00:00", "GOLD", 50)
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
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![("2026-10-26 12:05:00", 1000, 0, SOURCE_SNAPSHOT_IMPORT)]
        );
    }

    #[test]
    fn anchored_gold_snapshot_overlay_prefers_newer_history_row() {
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
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00',10)",
            [],
        )
        .unwrap();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:10:00", "GOLD", 10)
                .unwrap()
        );
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:05:00",
            &[("GOLD".to_string(), 1100)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        conn.execute(
            "UPDATE currency_estimate SET anchor_amount = 1100,
                anchor_at = '2026-10-26 12:05:00', delta_since = 0
             WHERE character_name='Zen' AND server_name='Dreva' AND currency_name='GOLD'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES ('Zen','Dreva','GOLD',1100,'2026-10-26T12:05:00Z','snapshot')",
            [],
        )
        .unwrap();
        snapshot_game_state_currencies(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:30:00",
            SOURCE_PERIODIC,
        )
        .unwrap();
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:30:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 1000, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:05:00", 1100, 100, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:10:00", 1110, 10, SOURCE_CHAT_EVENT),
                ("2026-10-26 12:30:00", 1110, 0, SOURCE_PERIODIC),
            ]
        );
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
    fn snapshot_import_supersedes_same_second_chat_event_and_refreshes_successor() {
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
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:01:00", "GOLD", 5)
                .unwrap()
        );
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:02:00",
            &[("GOLD".to_string(), 140)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        // Authoritative export at the same second supersedes the chat row and
        // refreshes the successor delta.
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:01:00",
                &[("GOLD".to_string(), 130)],
                SOURCE_SNAPSHOT_IMPORT,
            )
            .unwrap(),
            1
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
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 100, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:01:00", 130, 30, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:02:00", 140, 10, SOURCE_SNAPSHOT_IMPORT),
            ]
        );
        // Identical replay is still idempotent (no write, no successor churn).
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:01:00",
                &[("GOLD".to_string(), 130)],
                SOURCE_SNAPSHOT_IMPORT,
            )
            .unwrap(),
            0
        );
    }

    #[test]
    fn out_of_order_snapshot_import_rebases_later_non_snapshot_rows_and_anchored_chain() {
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
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00',10)",
            [],
        )
        .unwrap();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 10)
                .unwrap()
        );
        // Delayed/historical report export at 12:02 supersedes the anchor
        // baseline and shifts the later chat row by the level change.
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:02:00",
                &[("GOLD".to_string(), 1100)],
                SOURCE_SNAPSHOT_IMPORT,
            )
            .unwrap(),
            1
        );
        // Report import re-anchors currency_estimate to 1100 @ 12:02.
        conn.execute(
            "UPDATE currency_estimate SET anchor_amount = 1100,
                anchor_at = '2026-10-26 12:02:00', delta_since = 0
             WHERE character_name='Zen' AND server_name='Dreva' AND currency_name='GOLD'",
            [],
        )
        .unwrap();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:10:00", "GOLD", 5)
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
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 1000, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:02:00", 1100, 100, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:05:00", 1110, 10, SOURCE_CHAT_EVENT),
                ("2026-10-26 12:10:00", 1115, 5, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn snapshot_import_supersede_rebases_later_chat_rows() {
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
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:01:00", "GOLD", 5)
                .unwrap()
        );
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:02:00", "GOLD", 10)
                .unwrap()
        );
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:01:00",
                &[("GOLD".to_string(), 130)],
                SOURCE_SNAPSHOT_IMPORT,
            )
            .unwrap(),
            1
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
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 100, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:01:00", 130, 30, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:02:00", 140, 10, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn out_of_order_periodic_snapshot_rebases_later_non_snapshot_rows() {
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
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 10)
                .unwrap()
        );
        assert_eq!(
            record_currency_snapshot_slice(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:02:00",
                &[("GOLD".to_string(), 120)],
                SOURCE_PERIODIC,
            )
            .unwrap(),
            1
        );
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:05:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 100, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:02:00", 120, 20, SOURCE_PERIODIC),
                ("2026-10-26 12:05:00", 130, 10, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn manual_insert_out_of_order_rebases_later_non_snapshot_rows() {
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
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 10)
                .unwrap()
        );
        assert!(
            apply_series_write(
                &conn,
                "Zen",
                "Dreva",
                "GOLD",
                &SeriesWrite::Observation {
                    timestamp: "2026-10-26 12:02:00".to_string(),
                    amount: 120,
                    source: "manual",
                },
            )
            .unwrap()
        );
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:05:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 100, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:02:00", 120, 20, "manual"),
                ("2026-10-26 12:05:00", 130, 10, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn early_manual_insert_does_not_shift_later_absolute_rows() {
        let conn = setup();
        assert!(
            apply_series_write(
                &conn,
                "Zen",
                "Dreva",
                "GOLD",
                &SeriesWrite::Observation {
                    timestamp: "2026-10-26 12:00:00".to_string(),
                    amount: 100,
                    source: "manual",
                },
            )
            .unwrap()
        );
        assert!(
            apply_series_write(
                &conn,
                "Zen",
                "Dreva",
                "GOLD",
                &SeriesWrite::Observation {
                    timestamp: "2026-10-26 11:00:00".to_string(),
                    amount: 50,
                    source: "manual",
                },
            )
            .unwrap()
        );
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 11:00:00",
            "2026-10-26 12:00:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 11:00:00", 50, 0, "manual"),
                ("2026-10-26 12:00:00", 100, 50, "manual"),
            ]
        );
    }

    #[test]
    fn out_of_order_chat_delta_shifts_later_points() {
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
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00',10)",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO council_events
                (character_name, server_name, event_ts, delta, kind, source_line_id)
             VALUES ('Zen','Dreva','2026-10-26 17:30:00',10,'coins_looted','test:1');",
        )
        .unwrap();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 17:30:00", "GOLD", 10)
                .unwrap()
        );
        conn.execute_batch(
            "INSERT INTO council_events
                (character_name, server_name, event_ts, delta, kind, source_line_id)
             VALUES ('Zen','Dreva','2026-10-26 18:00:00',20,'coins_looted','test:2');",
        )
        .unwrap();
        conn.execute(
            "UPDATE currency_estimate SET delta_since = 30 WHERE character_name='Zen' AND server_name='Dreva'",
            [],
        )
        .unwrap();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 18:00:00", "GOLD", 20)
                .unwrap()
        );
        conn.execute_batch(
            "INSERT INTO council_events
                (character_name, server_name, event_ts, delta, kind, source_line_id)
             VALUES ('Zen','Dreva','2026-10-26 17:00:00',5,'coins_looted','test:3');",
        )
        .unwrap();
        conn.execute(
            "UPDATE currency_estimate SET delta_since = 35 WHERE character_name='Zen' AND server_name='Dreva'",
            [],
        )
        .unwrap();
        // Older timestamp arrives after two later chat points: insert at the
        // real timestamp from the previous point and shift every later
        // non-snapshot point by the event delta.
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 17:00:00", "GOLD", 5)
                .unwrap()
        );
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 18:00:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 1000, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 17:00:00", 1005, 5, SOURCE_CHAT_EVENT),
                ("2026-10-26 17:30:00", 1015, 10, SOURCE_CHAT_EVENT),
                ("2026-10-26 18:00:00", 1035, 20, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn out_of_order_chat_delta_without_anchor_inserts_real_timestamp_and_rebases() {
        let conn = setup();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 5)
                .unwrap()
        );
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:06:00", "GOLD", 3)
                .unwrap()
        );
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:30", "GOLD", 20)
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
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:05:00", 5, 0),
                ("2026-10-26 12:05:30", 25, 20),
                ("2026-10-26 12:06:00", 28, 3),
            ]
        );
    }

    #[test]
    fn same_second_chat_override_of_unanchored_snapshot_keeps_absolute_barrier() {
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
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:00:00", "GOLD", 50)
                .unwrap()
        );
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 11:00:00",
            &[("GOLD".to_string(), 900)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 11:00:00",
            "2026-10-26 12:00:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 11:00:00", 900, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:00:00", 1050, 150, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn same_second_chat_does_not_overwrite_manual_observation() {
        let conn = setup();
        conn.execute(
            "INSERT INTO currency_estimate
                (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00',0)",
            [],
        )
        .unwrap();
        assert!(
            apply_series_write(
                &conn,
                "Zen",
                "Dreva",
                "GOLD",
                &SeriesWrite::Observation {
                    timestamp: "2026-10-26 12:10:00".to_string(),
                    amount: 1500,
                    source: "manual",
                },
            )
            .unwrap()
        );
        assert!(
            !record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:10:00", "GOLD", 50)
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
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![("2026-10-26 12:10:00", 1500, 0, "manual")]
        );
    }

    #[test]
    fn out_of_order_chat_does_not_overwrite_absolute_observation() {
        let conn = setup();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[("GOLD".to_string(), 100)],
            SOURCE_PERIODIC,
        )
        .unwrap();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:10:00",
            &[("GOLD".to_string(), 120)],
            SOURCE_PERIODIC,
        )
        .unwrap();
        assert!(
            !record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:00:00", "GOLD", 5)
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
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 100, 0, SOURCE_PERIODIC),
                ("2026-10-26 12:10:00", 120, 20, SOURCE_PERIODIC),
            ]
        );
    }

    #[test]
    fn out_of_order_chat_shifts_derived_anchored_gold_overlay_rows() {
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
             VALUES ('Zen','Dreva','GOLD',1000,'2026-10-26 12:00:00',10)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES ('Zen','Dreva','GOLD',1010,'2026-10-26T12:10:00Z','snapshot')",
            [],
        )
        .unwrap();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:10:00", "GOLD", 10)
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
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:05:00", "GOLD", 20)
                .unwrap()
        );
        conn.execute(
            "UPDATE currency_estimate SET delta_since = 35
             WHERE character_name='Zen' AND server_name='Dreva' AND currency_name='GOLD'",
            [],
        )
        .unwrap();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:40:00", "GOLD", 5)
                .unwrap()
        );
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "GOLD",
            "2026-10-26 12:00:00",
            "2026-10-26 12:40:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 1000, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:05:00", 1020, 20, SOURCE_CHAT_EVENT),
                ("2026-10-26 12:10:00", 1030, 10, SOURCE_CHAT_EVENT),
                ("2026-10-26 12:30:00", 1030, 0, SOURCE_PERIODIC),
                ("2026-10-26 12:40:00", 1035, 5, SOURCE_CHAT_EVENT),
            ]
        );
    }

    #[test]
    fn anchored_gold_snapshot_before_anchor_is_dropped() {
        let conn = setup();
        assert!(
            record_chat_currency_delta(&conn, "Zen", "Dreva", "2026-10-26 12:07:00", "GOLD", 50)
                .unwrap()
        );
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:10:00",
            &[("GOLD".to_string(), 1100)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO currency_estimate
                (character_name, server_name, currency_name, anchor_amount, anchor_at, delta_since)
             VALUES ('Zen','Dreva','GOLD',1100,'2026-10-26 12:10:00',0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES ('Zen','Dreva','GOLD',1100,'2026-10-26T12:10:00Z','snapshot')",
            [],
        )
        .unwrap();
        assert_eq!(
            snapshot_game_state_currencies(
                &conn,
                "Zen",
                "Dreva",
                "2026-10-26 12:05:00",
                SOURCE_PERIODIC,
            )
            .unwrap(),
            0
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
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![("2026-10-26 12:10:00", 1100, 0, SOURCE_SNAPSHOT_IMPORT)]
        );
    }

    #[test]
    fn out_of_order_report_rebases_bounded_non_gold_snapshot() {
        let conn = setup();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:00:00",
            &[("FAEENERGY".to_string(), 5)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_state_currencies
                (character_name, server_name, currency_name, amount, last_confirmed_at, source)
             VALUES ('Zen','Dreva','FAEENERGY',5,'2026-10-26T12:00:00Z','snapshot')",
            [],
        )
        .unwrap();
        snapshot_game_state_currencies(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:05:00",
            SOURCE_PERIODIC,
        )
        .unwrap();
        record_currency_snapshot_slice(
            &conn,
            "Zen",
            "Dreva",
            "2026-10-26 12:02:00",
            &[("FAEENERGY".to_string(), 7)],
            SOURCE_SNAPSHOT_IMPORT,
        )
        .unwrap();
        let rows = get_currency_quantity_history_for(
            &conn,
            "Zen",
            "Dreva",
            "FAEENERGY",
            "2026-10-26 12:00:00",
            "2026-10-26 12:05:00",
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|p| (p.timestamp.as_str(), p.amount, p.delta, p.source.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("2026-10-26 12:00:00", 5, 0, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:02:00", 7, 2, SOURCE_SNAPSHOT_IMPORT),
                ("2026-10-26 12:05:00", 7, 0, SOURCE_PERIODIC),
            ]
        );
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
