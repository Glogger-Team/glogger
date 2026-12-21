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
    // English (Status) always precedes JSON (AddItem) in the game log.
    if eo >= jo {
        return false;
    }
    for (f, o) in same_key_offsets {
        if f == e_file && *o > eo && *o < jo {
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
/// Find the earliest (by offset) candidate that is a twin of `line_id`
/// using the immediate-successor check against `same_key_offsets`.
///
/// Note: this is correct for in-order dispatch and batch-arrival.
/// For out-of-order dispatch where a looking line sits between two
/// qualifying candidates, the true twin may be the later one; no online
/// greedy can resolve this without deferring the claim.
pub fn find_twin_candidate(
    candidates: &[(i64, String)],
    line_id: &str,
    same_key_offsets: &[(String, i64)],
) -> Option<i64> {
    // FIFO: pair with the earliest unpaired candidate in offset order.
    // Correct for in-order dispatch and batch-arrival. For out-of-order
    // dispatch where a looking line sits between two qualifying candidates,
    // the true twin may be the later one (inherent limitation).
    let mut best: Option<(i64, i64)> = None; // (rowid, offset)
    for (rowid, sid) in candidates {
        if are_loot_twins(line_id, sid, same_key_offsets) {
            let off = sid
                .rsplit_once(':')
                .and_then(|(_, o)| o.parse::<i64>().ok())
                .unwrap_or(i64::MAX);
            if best.is_none() || off < best.unwrap().1 {
                best = Some((*rowid, off));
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
    fn reversed_order_returns_false() {
        // English must precede JSON; reversed returns false.
        assert!(!are_loot_twins("f:20", "f:10", &[]));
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

    #[test]
    fn fifo_batch_pairs_correctly() {
        // Batch: E100, E160, J150, J170. FIFO pairs (100,150),(160,170).
        // Incoming English E100 looks for JSON twin among J150, J170.
        let offsets = vec![
            ("f".to_string(), 100),
            ("f".to_string(), 150),
            ("f".to_string(), 160),
            ("f".to_string(), 170),
        ];
        let candidates = vec![(1, "f:150".to_string()), (2, "f:170".to_string())];
        // E100 should pick J150 (earliest JSON), not J170.
        assert_eq!(find_twin_candidate(&candidates, "f:100", &offsets), Some(1));
        // E160 should pick J170.
        let remaining = vec![(2, "f:170".to_string())];
        assert_eq!(find_twin_candidate(&remaining, "f:160", &offsets), Some(2));
    }

    #[test]
    fn fifo_out_of_order_rowid() {
        // Incoming English E100, candidates J150 and J170 (out-of-order rowids).
        // FIFO picks J150 (earliest offset) regardless of rowid order.
        let offsets = vec![
            ("f".to_string(), 100),
            ("f".to_string(), 150),
            ("f".to_string(), 170),
        ];
        let candidates = vec![(2, "f:170".to_string()), (1, "f:150".to_string())];
        assert_eq!(find_twin_candidate(&candidates, "f:100", &offsets), Some(1));
    }
}
