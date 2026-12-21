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
pub fn are_loot_twins(
    english_line_id: &str,
    json_line_id: &str,
    same_key_offsets: &[(String, i64)],
) -> bool {
    let (e_file, e_off) = match english_line_id.rsplit_once(':') {
        Some((f, o)) => (f, o.parse::<i64>().ok()),
        None => return false,
    };
    let (j_file, j_off) = match json_line_id.rsplit_once(':') {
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
    for (f, o) in same_key_offsets {
        if f == e_file && *o > lo && *o < hi {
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
) -> Option<Vec<(String, i64)>> {
    let mut stmt = match conn.prepare(
        "SELECT source_line_id FROM item_transactions
         WHERE timestamp = ?1 AND character_name = ?2 AND server_name = ?3
           AND item_name = ?4 AND quantity = ?5 AND context = 'loot'
           AND source = 'chat_status'",
    ) {
        Ok(s) => s,
        Err(_) => return None,
    };
    let rows = stmt.query_map(
        rusqlite::params![timestamp, character, server, item_name, quantity],
        |r| r.get::<_, Option<String>>(0),
    );
    match rows {
        Ok(rs) => {
            let collected: Vec<Option<String>> = match rs.collect::<Result<Vec<_>, _>>() {
                Ok(v) => v,
                Err(_) => return None,
            };
            Some(
                collected
                    .into_iter()
                    .flatten()
                    .filter_map(|lid| {
                        let (f, o) = lid.rsplit_once(':')?;
                        let off: i64 = o.parse().ok()?;
                        Some((f.to_string(), off))
                    })
                    .collect(),
            )
        }
        Err(_) => None,
    }
}
/// Find the first candidate (by rowid order) that is a twin of `line_id`
/// using the immediate-successor check against `same_key_offsets`.
pub fn find_twin_candidate(
    candidates: &[(i64, String)],
    line_id: &str,
    same_key_offsets: &[(String, i64)],
) -> Option<i64> {
    // Pick the nearest twin by absolute offset distance (consistent with
    // the migration's greedy selection).
    let e_off = line_id
        .rsplit_once(":")
        .and_then(|(_, o)| o.parse::<i64>().ok())
        .unwrap_or(0);
    let mut best: Option<(i64, i64)> = None; // (rowid, distance)
    for (rowid, sid) in candidates {
        if are_loot_twins(line_id, sid, same_key_offsets) {
            let j_off = sid
                .rsplit_once(":")
                .and_then(|(_, o)| o.parse::<i64>().ok())
                .unwrap_or(0);
            let dist = (e_off - j_off).abs();
            if best.is_none() || dist < best.unwrap().1 {
                best = Some((*rowid, dist));
            }
        }
    }
    best.map(|(rowid, _)| rowid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_offset_returns_false() {
        assert!(!are_loot_twins("f:10", "f:10", &[]));
    }

    #[test]
    fn non_numeric_offset_returns_false() {
        assert!(!are_loot_twins("f:abc", "f:20", &[]));
        assert!(!are_loot_twins("f:10", "f:xyz", &[]));
    }

    #[test]
    fn different_files_not_blocked() {
        // Same numeric offsets but different file prefixes: not blocked.
        let offsets = vec![("other.log".to_string(), 15)];
        assert!(are_loot_twins("f:10", "f:20", &offsets));
    }

    #[test]
    fn intervening_offset_blocks() {
        let offsets = vec![("f".to_string(), 15)];
        assert!(!are_loot_twins("f:10", "f:20", &offsets));
    }

    #[test]
    fn adjacent_pair_passes() {
        let offsets = vec![("f".to_string(), 10), ("f".to_string(), 20)];
        assert!(are_loot_twins("f:10", "f:20", &offsets));
    }
}
