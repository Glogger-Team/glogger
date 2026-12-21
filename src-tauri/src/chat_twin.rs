#![allow(dead_code)]
//! Shared chat-loot twin-pairing helpers.
//!
//! A single pickup produces two log lines — an English `[Status] X added to
//! inventory.` line and a `[JSON:AddItem]` line — that must collapse into one
//! `item_transactions` row regardless of arrival order.  This module is the
//! single source of truth for "are these two rows twins?" and for collecting
//! the offset set used by the immediate-successor check.

use rusqlite::Connection;

/// Returns `true` when `english_line_id` and `json_line_id` refer to the same
/// pickup: same file prefix, distinct numeric offsets, and no same-key row
/// (of *any* kind or pairing status) with an offset strictly between them.
/// Order-agnostic: English may precede or follow JSON in the log.
pub fn are_loot_twins(english_line_id: &str, json_line_id: &str, same_key_offsets: &[i64]) -> bool {
    let (e_file, e_off) = match english_line_id.split_once(':') {
        Some((f, o)) => (f, o.parse::<i64>().ok()),
        None => return false,
    };
    let (j_file, j_off) = match json_line_id.split_once(':') {
        Some((f, o)) => (f, o.parse::<i64>().ok()),
        None => return false,
    };
    let (Some(eo), Some(jo)) = (e_off, j_off) else {
        return false;
    };
    if e_file != j_file {
        return false;
    }
    if eo == jo {
        return false;
    }
    let (lo, hi) = if eo < jo { (eo, jo) } else { (jo, eo) };
    for &o in same_key_offsets {
        if o > lo && o < hi {
            return false;
        }
    }
    true
}

/// Collect **all** same-key `source_line_id` offsets (any row kind, any
/// pairing status).  Paired rows still physically sit between pickups in the
/// log and must block cross-pairing.
pub fn collect_same_key_offsets(
    conn: &Connection,
    timestamp: &str,
    character: &str,
    server: &str,
    item_name: &str,
    quantity: i32,
) -> Vec<i64> {
    let mut stmt = match conn.prepare(
        "SELECT source_line_id FROM item_transactions
         WHERE timestamp = ?1 AND character_name = ?2 AND server_name = ?3
           AND item_name = ?4 AND quantity = ?5 AND context = 'loot'
           AND source = 'chat_status'",
    ) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let rows = stmt.query_map(
        rusqlite::params![timestamp, character, server, item_name, quantity],
        |r| r.get::<_, Option<String>>(0),
    );
    match rows {
        Ok(rs) => rs
            .collect::<Result<Vec<_>, _>>()
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .filter_map(|lid| {
                let (_, o) = lid.split_once(':')?;
                o.parse().ok()
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Returns `true` if a row's `source_details` JSON contains a `json_twin`
/// key and no `english_claimed_by` key (i.e. an unpaired JSON twin).
pub fn is_unpaired_json(details: Option<&str>) -> bool {
    let Some(d) = details else {
        return false;
    };
    // Use json_extract semantics via simple key presence (the stored form is
    // compact JSON).  A row is an unpaired JSON twin iff it carries the
    // json_twin marker and has not been consumed.
    d.contains("\"json_twin\"") && !d.contains("\"english_claimed_by\"")
}

/// Returns `true` if a row is an unpaired English (Status) row: no
/// `from_name`, no `from_entity_id`, no `json_twin` marker, no `claimed_by`.
pub fn is_unpaired_english(
    details: Option<&str>,
    from_name: Option<&str>,
    from_entity_id: Option<i64>,
) -> bool {
    if from_name.is_some() || from_entity_id.is_some() {
        return false;
    }
    let Some(d) = details else {
        return true; // NULL details → unpaired English
    };
    !d.contains("\"json_twin\"") && !d.contains("\"claimed_by\"")
}

/// Find the first candidate (by rowid order) that is a twin of `line_id`
/// using the immediate-successor check against `same_key_offsets`.
pub fn find_twin_candidate(
    candidates: &[(i64, String)],
    line_id: &str,
    same_key_offsets: &[i64],
) -> Option<i64> {
    candidates
        .iter()
        .find(|(_, sid)| are_loot_twins(line_id, sid, same_key_offsets))
        .map(|(rowid, _)| *rowid)
}
