//! Shared chat-loot twin-pairing helpers.
//!
//! A single pickup produces two log lines — an English `[Status] X added to
//! inventory.` line and a `[JSON:AddItem]` line. The English line always
//! physically precedes the JSON line (the game writes Status first), so twin
//! identity is: same file, English offset strictly before JSON offset, and no
//! same-key row offset strictly between them. This module is the single
//! source of truth for that predicate, for the offset set live dispatch
//! consults, and for the deterministic one-to-one pairing shared by the live
//! dispatch paths and the V112 repair migration (the migration builds its own
//! offset list and fails a key group closed on unreadable markers, like the
//! live collector).

use rusqlite::Connection;

/// A parsed `file:offset` source line id (the `source_line_id` family).
///
/// Parsing happens once, here: call sites must not re-split the string or
/// invent their own fallback for unparseable ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineId {
    pub file: String,
    pub offset: i64,
}

impl LineId {
    /// Parse `file:offset`. The file may itself contain colons (Windows drive
    /// letters, rotated names), so split at the last one; the offset must be a
    /// non-negative decimal integer. Surrounding whitespace (and whitespace
    /// around the colon/offset) is trimmed: no producer emits it, but a
    /// legacy/adversarial row must not fail closed and drop the whole
    /// same-key offset set over spacing alone.
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        let (file, offset) = raw.rsplit_once(':')?;
        let offset: i64 = offset.trim().parse().ok()?;
        let file = file.trim();
        if file.is_empty() || offset < 0 {
            return None;
        }
        Some(Self {
            file: file.to_string(),
            offset,
        })
    }
}

/// Canonical stored form of a raw line id: the parsed identity
/// reconstructed as `file:offset`, so every form `LineId::parse` accepts
/// (outer/inner whitespace, leading zeros) stores — and verbatim SQL
/// identity compares — as one string. Unparseable ids keep their trimmed
/// raw form (callers fail closed on them downstream; storing them trimmed
/// at least keeps identity compares consistent across spacing variants).
pub(crate) fn canonical_line_id(raw: &str) -> String {
    match LineId::parse(raw) {
        Some(line) => format!("{}:{}", line.file, line.offset),
        None => raw.trim().to_owned(),
    }
}

/// Returns `true` when `english` and `json` describe the same pickup: same
/// file, English strictly before JSON, and no same-key row offset strictly
/// between them. Order is a hard invariant, not a preference: the English
/// `[Status]` line is always written before its `[JSON:AddItem]` line, so a
/// JSON offset at or before the English one is a different pair. Paired rows
/// still physically sit between pickups in the log and must block
/// cross-pairing, which is why the offset set includes every same-key row.
pub fn are_loot_twins(english: &LineId, json: &LineId, same_key_offsets: &[LineId]) -> bool {
    if english.file != json.file || english.offset >= json.offset {
        return false;
    }
    !same_key_offsets
        .iter()
        .any(|id| id.file == english.file && id.offset > english.offset && id.offset < json.offset)
}

/// Marker/line-id columns may hold adversarial JSONB text or blobs: decode
/// text or blob as UTF-8, treating anything undecodable as absent.
pub(crate) fn utf8_marker(value: rusqlite::types::ValueRef<'_>) -> Option<String> {
    match value {
        rusqlite::types::ValueRef::Text(t) => String::from_utf8(t.to_vec()).ok(),
        rusqlite::types::ValueRef::Blob(b) => String::from_utf8(b.to_vec()).ok(),
        _ => None,
    }
}

/// Collect **all** same-key line offsets (any row kind, any pairing status):
/// the row's own `source_line_id` plus the peer line ids recorded in the
/// `claimed_by` / `english_claimed_by` markers. Canonicalized rows keep the
/// peer's offset only in a marker, and a completed pair must still block
/// cross-pairing, so both sources are unioned here.
///
/// Returns `None` on any DB error or unreadable offset marker (fail closed:
/// a caller that cannot see the offsets must not pair).
pub fn collect_same_key_offsets(
    conn: &Connection,
    timestamp: &str,
    character: &str,
    server: &str,
    item_name: &str,
    quantity: i32,
    context: &str,
) -> Option<Vec<LineId>> {
    // Present-but-null markers read as the '' sentinel via COALESCE
    // (TODO 237): json_type distinguishes erased-present from absent,
    // and '' fails LineId::parse below, failing the collect closed —
    // never treat '' as absent evidence (SQL NULL) or copy it anywhere.
    let mut stmt = conn
        .prepare(
            "SELECT source_line_id,
                    CASE WHEN json_valid(source_details, 10) THEN
                        CASE WHEN json_type(source_details, '$.claimed_by') IS NULL THEN NULL
                             ELSE COALESCE(json_extract(source_details, '$.claimed_by'), '') END
                    END,
                    CASE WHEN json_valid(source_details, 10) THEN
                        CASE WHEN json_type(source_details, '$.english_claimed_by') IS NULL THEN NULL
                             ELSE COALESCE(json_extract(source_details, '$.english_claimed_by'), '') END
                    END
             FROM item_transactions
             WHERE timestamp = ?1 AND character_name = ?2 AND server_name = ?3
               AND item_name = ?4 AND quantity = ?5 AND context = ?6
               AND source = 'chat_status'",
        )
        .ok()?;
    let rows = stmt.query_map(
        rusqlite::params![timestamp, character, server, item_name, quantity, context],
        |r| {
            Ok((
                r.get::<_, rusqlite::types::Value>(0)?,
                r.get::<_, rusqlite::types::Value>(1)?,
                r.get::<_, rusqlite::types::Value>(2)?,
            ))
        },
    );
    let collected: Vec<(
        rusqlite::types::Value,
        rusqlite::types::Value,
        rusqlite::types::Value,
    )> = match rows.ok()?.collect::<Result<Vec<_>, _>>() {
        Ok(v) => v,
        Err(_) => return None,
    };
    let mut offsets = Vec::new();
    for (own, claimed, english_claimed) in collected {
        for value in [own, claimed, english_claimed] {
            let raw = match value {
                rusqlite::types::Value::Null => continue,
                rusqlite::types::Value::Text(s) => s,
                rusqlite::types::Value::Blob(b) => String::from_utf8(b).ok()?,
                // Integer/real markers carry no line-id evidence: fail
                // closed like every other unreadable marker.
                _ => return None,
            };
            // A present marker that does not parse is invisible evidence:
            // pairing without it could cross-pair, so fail closed.
            offsets.push(LineId::parse(&raw)?);
        }
    }
    Some(offsets)
}

/// Deterministic one-to-one pairing: each JSON row is matched with the
/// earliest unpaired English row that is its twin (FIFO by offset, rowid
/// breaking ties). Returns `(english_rowid, json_rowid)` pairs.
///
/// Both sides are sorted by `(file, offset, rowid)` first, so the result does
/// not depend on caller or rowid order. Correct for in-order dispatch and
/// batch arrival; for out-of-order dispatch where a looking line sits between
/// two qualifying candidates the true twin may be the later one, which no
/// online greedy can resolve without deferring the claim.
pub fn pair_twins(
    english: &[(i64, LineId)],
    json: &[(i64, LineId)],
    same_key_offsets: &[LineId],
) -> Vec<(i64, i64)> {
    fn sorted(rows: &[(i64, LineId)]) -> Vec<&(i64, LineId)> {
        let mut v: Vec<&(i64, LineId)> = rows.iter().collect();
        v.sort_by(|a, b| {
            a.1.file
                .cmp(&b.1.file)
                .then(a.1.offset.cmp(&b.1.offset))
                .then(a.0.cmp(&b.0))
        });
        v
    }
    let eng = sorted(english);
    let js = sorted(json);
    let mut used = vec![false; eng.len()];
    let mut pairs = Vec::new();
    for (j_rowid, j_line) in js {
        let hit = eng.iter().enumerate().find(|(idx, (_, e_line))| {
            !used[*idx] && are_loot_twins(e_line, j_line, same_key_offsets)
        });
        if let Some((idx, (e_rowid, _))) = hit {
            used[idx] = true;
            pairs.push((*e_rowid, *j_rowid));
        }
    }
    pairs
}

pub(crate) type ClassifiedCandidates = (Vec<(i64, String)>, Vec<i64>);

/// Classify candidate line ids already read from same-key rows, shared by
/// the claim and consume arms. Input is `(rowid, sid)` where `sid` is
/// `Ok(Some(_))` for a decoded id, `Ok(None)` for a SQL NULL
/// (pre-identity row), or `Err(())` for a present-but-undecodable value.
///
/// Returns `(ids, null_rowids)`: decoded ids in canonical stored form
/// (`canonical_line_id`), and the SQL-NULL rowids pooled for the
/// caller's legacy fallback. Returns `None` on any undecodable
/// candidate — fail closed, never silently drop offset evidence.
/// Callers write these ids verbatim into `claimed_by`; `source_line_id`
/// is written only by the consume/INSERT paths from their own incoming
/// ids (the claim arm never rewrites an English candidate's
/// `source_line_id`), each canonicalized at its dispatch entry.
pub(crate) fn classify_candidates(
    collected: Vec<(i64, Result<Option<String>, ()>)>,
) -> Option<ClassifiedCandidates> {
    let mut ids = Vec::new();
    let mut null_rowids = Vec::new();
    for (rowid, sid) in collected {
        match sid {
            Ok(Some(sid)) => ids.push((rowid, canonical_line_id(&sid))),
            Ok(None) => null_rowids.push(rowid),
            Err(()) => return None,
        }
    }
    Some((ids, null_rowids))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lid(raw: &str) -> LineId {
        LineId::parse(raw).expect("valid fixture line id")
    }

    #[test]
    fn collects_offsets_for_the_requested_context_only() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                timestamp TEXT, character_name TEXT, server_name TEXT, item_name TEXT,
                quantity INTEGER, context TEXT, source TEXT, source_line_id TEXT,
                source_details TEXT
            );
            INSERT INTO item_transactions VALUES
                ('t','Ch','Srv','Item',1,'loot','chat_status','Chat.log:100',NULL),
                ('t','Ch','Srv','Item',1,'summoned','chat_status','Chat.log:200',NULL);",
        )
        .unwrap();
        let loot = collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "loot").unwrap();
        let summoned =
            collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "summoned").unwrap();
        assert_eq!(loot, vec![lid("Chat.log:100")]);
        assert_eq!(summoned, vec![lid("Chat.log:200")]);
    }

    #[test]
    fn undecodable_offset_marker_fails_closed() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                timestamp TEXT, character_name TEXT, server_name TEXT, item_name TEXT,
                quantity INTEGER, context TEXT, source TEXT, source_line_id TEXT,
                source_details TEXT
            );
            -- Lone-surrogate escape: valid JSON, but json_extract returns
            -- invalid UTF-8 (CESU-8) bytes for the marker.
            INSERT INTO item_transactions VALUES
                ('t','Ch','Srv','Item',1,'loot','chat_status','Chat.log:100',
                 '{\"claimed_by\":\"\\ud800\"}');",
        )
        .unwrap();
        assert_eq!(
            collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "loot"),
            None
        );
    }

    #[test]
    fn unparseable_offset_marker_fails_closed() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                timestamp TEXT, character_name TEXT, server_name TEXT, item_name TEXT,
                quantity INTEGER, context TEXT, source TEXT, source_line_id TEXT,
                source_details TEXT
            );
            INSERT INTO item_transactions VALUES
                ('t','Ch','Srv','Item',1,'loot','chat_status','Chat.log:100',
                 '{\"claimed_by\":\"garbage\"}');",
        )
        .unwrap();
        assert_eq!(
            collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "loot"),
            None
        );
    }

    /// Erased-null markers (TODO 237): `{"claimed_by":null}` extracts to
    /// SQL NULL exactly like an absent key, but the marker was written
    /// and erased — present-but-null must fail closed like every other
    /// unreadable marker, not read as absent evidence. One row per
    /// marker so both CASEs are exercised.
    #[test]
    fn erased_null_marker_fails_closed() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                timestamp TEXT, character_name TEXT, server_name TEXT, item_name TEXT,
                quantity INTEGER, context TEXT, source TEXT, source_line_id TEXT,
                source_details TEXT
            );
            INSERT INTO item_transactions VALUES
                ('t','Ch','Srv','Item',1,'loot','chat_status','Chat.log:100',
                 '{\"claimed_by\":null}'),
                ('t','Ch','Srv','Item',1,'loot','chat_status','Chat.log:200',
                 '{\"english_claimed_by\":null}');",
        )
        .unwrap();
        assert_eq!(
            collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "loot"),
            None
        );
    }

    #[test]
    fn blob_line_id_still_decodes() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                timestamp TEXT, character_name TEXT, server_name TEXT, item_name TEXT,
                quantity INTEGER, context TEXT, source TEXT, source_line_id TEXT,
                source_details TEXT
            );
            INSERT INTO item_transactions VALUES
                ('t','Ch','Srv','Item',1,'loot','chat_status',
                 X'436861742e6c6f673a313030',NULL);",
        )
        .unwrap();
        assert_eq!(
            collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "loot"),
            Some(vec![lid("Chat.log:100")])
        );
    }

    #[test]
    fn parses_last_colon_and_rejects_malformed() {
        let id = lid("Chat.log:123");
        assert_eq!(id.file, "Chat.log");
        assert_eq!(id.offset, 123);
        // Windows drive letters / dots in the file part survive.
        let id = lid(r"C:\Games\Project Gorgon\Chat.log:45");
        assert_eq!(id.file, r"C:\Games\Project Gorgon\Chat.log");
        assert_eq!(id.offset, 45);
        assert_eq!(LineId::parse("no-colon"), None);
        assert_eq!(LineId::parse("Chat.log:abc"), None);
        assert_eq!(LineId::parse("Chat.log:-5"), None);
        assert_eq!(LineId::parse(":12"), None);
    }

    #[test]
    fn parse_trims_whitespace_variants() {
        // TODO 231: a legacy/adversarial row with spacing around the id or
        // the offset must parse to the same LineId, not fail closed and
        // drop the whole same-key set in the collector.
        for raw in [
            " Chat.log:100",
            "Chat.log: 100",
            "Chat.log:100 ",
            "  Chat.log: 100  ",
            "Chat.log :100",
        ] {
            assert_eq!(
                LineId::parse(raw),
                Some(LineId {
                    file: "Chat.log".to_string(),
                    offset: 100,
                }),
                "raw={raw:?}"
            );
        }
    }

    #[test]
    fn whitespace_variant_offset_marker_still_collects() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                timestamp TEXT, character_name TEXT, server_name TEXT, item_name TEXT,
                quantity INTEGER, context TEXT, source TEXT, source_line_id TEXT,
                source_details TEXT
            );
            INSERT INTO item_transactions VALUES
                ('t','Ch','Srv','Item',1,'loot','chat_status',' Chat.log: 100',NULL);",
        )
        .unwrap();
        assert_eq!(
            collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "loot"),
            Some(vec![lid("Chat.log:100")])
        );
    }

    #[test]
    fn integer_offset_marker_fails_closed() {
        // TODO 230: pin the collector's Integer marker arm directly; the
        // dispatch-level undecodable test only reaches the Blob path.
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                timestamp TEXT, character_name TEXT, server_name TEXT, item_name TEXT,
                quantity INTEGER, context TEXT, source TEXT, source_line_id TEXT,
                source_details TEXT
            );
            INSERT INTO item_transactions VALUES
                ('t','Ch','Srv','Item',1,'loot','chat_status','Chat.log:100',
                 '{\"claimed_by\":100}');",
        )
        .unwrap();
        assert_eq!(
            collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "loot"),
            None
        );
    }

    #[test]
    fn real_offset_marker_fails_closed() {
        // TODO 230: pin the collector's Real marker arm directly.
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                timestamp TEXT, character_name TEXT, server_name TEXT, item_name TEXT,
                quantity INTEGER, context TEXT, source TEXT, source_line_id TEXT,
                source_details TEXT
            );
            INSERT INTO item_transactions VALUES
                ('t','Ch','Srv','Item',1,'loot','chat_status','Chat.log:100',
                 '{\"claimed_by\":1.5}');",
        )
        .unwrap();
        assert_eq!(
            collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "loot"),
            None
        );
    }

    #[test]
    fn same_offset_returns_false() {
        assert!(!are_loot_twins(&lid("f:10"), &lid("f:10"), &[]));
    }

    #[test]
    fn reversed_order_returns_false() {
        // English must precede JSON; reversed returns false.
        assert!(!are_loot_twins(&lid("f:20"), &lid("f:10"), &[]));
    }

    #[test]
    fn different_files_not_blocked() {
        // Same numeric offsets but different file prefixes: not blocked.
        let offsets = vec![lid("other.log:15")];
        assert!(are_loot_twins(&lid("f:10"), &lid("f:20"), &offsets));
    }

    #[test]
    fn intervening_offset_blocks() {
        let offsets = vec![lid("f:15")];
        assert!(!are_loot_twins(&lid("f:10"), &lid("f:20"), &offsets));
    }

    #[test]
    fn adjacent_pair_passes() {
        let offsets = vec![lid("f:10"), lid("f:20")];
        assert!(are_loot_twins(&lid("f:10"), &lid("f:20"), &offsets));
    }

    #[test]
    fn fifo_picks_earliest_offset_not_first_rowid() {
        // Sparse offset set (only the looking line): both JSON candidates
        // qualify, so the tie-break must be offset FIFO, not rowid order.
        // Candidate rowids are deliberately reversed (2 is the later offset).
        let offsets = vec![lid("f:100")];
        let json = vec![(2, lid("f:170")), (3, lid("f:150"))];
        assert_eq!(
            pair_twins(&[(1, lid("f:100"))], &json, &offsets),
            vec![(1, 3)]
        );
    }

    #[test]
    fn crossed_pairing_is_impossible_with_complete_offsets() {
        let offsets = vec![lid("f:100"), lid("f:101"), lid("f:200"), lid("f:201")];
        let english = vec![(1, lid("f:100")), (2, lid("f:200"))];
        let json = vec![(3, lid("f:101")), (4, lid("f:201"))];
        assert_eq!(pair_twins(&english, &json, &offsets), vec![(1, 3), (2, 4)]);
    }

    #[test]
    fn pairing_never_crosses_files() {
        let offsets = vec![lid("a.log:100"), lid("b.log:120")];
        let english = vec![(1, lid("a.log:100"))];
        let json = vec![(2, lid("b.log:120"))];
        assert!(pair_twins(&english, &json, &offsets).is_empty());
    }

    #[test]
    fn pairing_is_deterministic_under_input_order() {
        let offsets = vec![lid("f:100"), lid("f:150"), lid("f:160"), lid("f:170")];
        let english = vec![(1, lid("f:100")), (2, lid("f:160"))];
        let json_fwd = vec![(3, lid("f:150")), (4, lid("f:170"))];
        let mut json_rev = json_fwd.clone();
        json_rev.reverse();
        assert_eq!(
            pair_twins(&english, &json_fwd, &offsets),
            pair_twins(&english, &json_rev, &offsets)
        );
    }

    /// Every malformed `source_details` shape the marker guards must absorb:
    /// unparseable text, valid JSON that is not an object, a shallow JSONB
    /// fragment, and a superficially-valid JSONB object (valid prefix,
    /// malformed tail) that flag 6 accepts but flag 10 rejects.
    fn malformed_details() -> Vec<rusqlite::types::Value> {
        use rusqlite::types::Value;
        vec![
            Value::Text("not-json".into()),
            Value::Text("[]".into()),
            Value::Blob(vec![0x03]),
            Value::Blob(vec![0x4c, 0x17, 0x61, 0xd0, 0x31]),
        ]
    }

    /// Kills a revert of either `json_valid(source_details, 10)` guard in
    /// `collect_same_key_offsets` to a plain `json_extract(source_details, …)`:
    /// 'not-json' and the superficial JSONB blob make json_extract raise, so
    /// the collector fails closed (None) instead of returning the row's own
    /// offset. Also kills the flag-10 -> flag-6 mutant: flag 6 accepts the
    /// superficial JSONB blob and json_extract aborts on it. '[]' and X'03'
    /// pin the default read (a valid non-object and a shallow JSONB read as
    /// absent markers, never an error).
    #[test]
    fn malformed_source_details_markers_read_as_absent() {
        for details in malformed_details() {
            let c = rusqlite::Connection::open_in_memory().unwrap();
            c.execute(
                "CREATE TABLE item_transactions (
                    timestamp TEXT, character_name TEXT, server_name TEXT, item_name TEXT,
                    quantity INTEGER, context TEXT, source TEXT, source_line_id TEXT,
                    source_details TEXT
                )",
                [],
            )
            .unwrap();
            c.execute(
                "INSERT INTO item_transactions
                    (timestamp, character_name, server_name, item_name, quantity,
                     context, source, source_line_id, source_details)
                 VALUES ('t','Ch','Srv','Item',1,'loot','chat_status','Chat.log:100',?1)",
                rusqlite::params![details],
            )
            .unwrap();
            assert_eq!(
                collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "loot"),
                Some(vec![lid("Chat.log:100")]),
                "source_details={details:?}"
            );
        }
    }

    /// Kills a flag-10 -> flag-1 revert on both marker reads: a strict JSONB
    /// object is valid under flag 10 but rejected by plain `json_valid`, so
    /// the reader must still see both offsets.
    #[test]
    fn strict_jsonb_markers_are_read() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE item_transactions (
                timestamp TEXT, character_name TEXT, server_name TEXT, item_name TEXT,
                quantity INTEGER, context TEXT, source TEXT, source_line_id TEXT,
                source_details TEXT
            );",
        )
        .unwrap();
        c.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, source_line_id, source_details)
             VALUES ('t','Ch','Srv','Item',1,'loot','chat_status','Chat.log:100',
                     jsonb('{\"claimed_by\":\"Chat.log:110\",\"english_claimed_by\":\"Chat.log:120\"}'))",
            [],
        )
        .unwrap();
        assert_eq!(
            collect_same_key_offsets(&c, "t", "Ch", "Srv", "Item", 1, "loot"),
            Some(vec![
                lid("Chat.log:100"),
                lid("Chat.log:110"),
                lid("Chat.log:120")
            ])
        );
    }

    /// Pins every `utf8_marker` match path: NULL/INTEGER/REAL are absent,
    /// TEXT and BLOB decode as UTF-8, and undecodable bytes are absent rather
    /// than lossily replaced. Kills a removed Blob arm, `_ => None` widened to
    /// `Some(...)`, and `String::from_utf8` -> `String::from_utf8_lossy`
    /// (which would return Some for the invalid-byte cases).
    #[test]
    fn utf8_marker_decodes_text_and_blob_only() {
        use rusqlite::types::ValueRef;
        assert_eq!(utf8_marker(ValueRef::Null), None);
        assert_eq!(utf8_marker(ValueRef::Integer(7)), None);
        assert_eq!(utf8_marker(ValueRef::Real(1.5)), None);
        assert_eq!(
            utf8_marker(ValueRef::Text(b"Chat.log:100")),
            Some("Chat.log:100".to_string())
        );
        assert_eq!(utf8_marker(ValueRef::Text(&[0xff, 0xfe])), None);
        assert_eq!(
            utf8_marker(ValueRef::Blob(b"Chat.log:100")),
            Some("Chat.log:100".to_string())
        );
        assert_eq!(utf8_marker(ValueRef::Blob(&[0xff, 0xfe])), None);
    }

    /// Pins `classify_candidates` (TODO 249): a SQL-NULL candidate is
    /// pooled, not fatal — mutant `Ok(None) => return None` (fail the
    /// whole classification) dies here. Decoded ids come back in
    /// canonical stored form (TODO 252: outer/inner spacing and leading
    /// zeros normalized to the parsed `file:offset`).
    #[test]
    fn classify_candidates_pools_sql_null_and_canonicalizes_ids() {
        let classified = classify_candidates(vec![
            (1, Ok(Some("Chat.log:110".to_string()))),
            (2, Ok(None)),
            (3, Ok(Some(" Chat.log:150 ".to_string()))),
            (4, Ok(Some("Chat.log : 0160".to_string()))),
        ]);
        assert_eq!(
            classified,
            Some((
                vec![
                    (1, "Chat.log:110".to_string()),
                    (3, "Chat.log:150".to_string()),
                    (4, "Chat.log:160".to_string()),
                ],
                vec![2],
            ))
        );
    }

    /// Pins `classify_candidates` fail-closed branch (TODO 249): any
    /// present-but-undecodable candidate fails the whole classification,
    /// even beside valid ids — mutant `Err(()) => continue` dies here.
    #[test]
    fn classify_candidates_fails_closed_on_undecodable() {
        assert_eq!(classify_candidates(vec![(1, Err(()))]), None);
        assert_eq!(
            classify_candidates(vec![
                (1, Ok(Some("Chat.log:110".to_string()))),
                (2, Err(())),
            ]),
            None
        );
    }

    #[test]
    fn classify_candidates_empty_input_is_empty() {
        assert_eq!(classify_candidates(vec![]), Some((vec![], vec![])));
    }
}
