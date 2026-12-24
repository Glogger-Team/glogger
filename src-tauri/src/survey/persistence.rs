//! DB I/O for the survey tracker.
//!
//! Pure CRUD — no business logic, no state machines. The aggregator owns
//! decisions about *when* to call these; this layer just translates between
//! [`crate::survey::types`] structs and SQLite rows.
//!
//! All inserts/updates take a `&Connection` rather than a pool so callers
//! can group writes into a single transaction when they need to.

use crate::db::DbRead;
use crate::survey::types::{
    SessionStartTrigger, SurveySession, SurveyUse, SurveyUseKind, SurveyUseStatus,
};
use rusqlite::{Connection, OptionalExtension, Result, params};

// ============================================================
// Sessions
// ============================================================

/// Create a new session row. Returns the allocated `id`.
///
/// `crafted_count` is only used when `start_trigger == Crafting` — for the
/// other triggers it should be `None`.
pub fn insert_session(
    conn: &Connection,
    character: &str,
    server: &str,
    started_at: &str,
    start_trigger: SessionStartTrigger,
    crafted_count: Option<u32>,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO survey_sessions (character_name, server_name, started_at, start_trigger, crafted_count)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![character, server, started_at, start_trigger.as_str(), crafted_count],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Mark a session as ended. Idempotent — calling on an already-ended session
/// is a no-op rather than overwriting `ended_at`.
pub fn end_session(conn: &Connection, session_id: i64, ended_at: &str) -> Result<()> {
    conn.execute(
        "UPDATE survey_sessions SET ended_at = ?2 WHERE id = ?1 AND ended_at IS NULL",
        params![session_id, ended_at],
    )?;
    Ok(())
}

/// Fetch the active session (no `ended_at`) for a character/server pair, if any.
/// Multiple active sessions for the same character should be impossible by
/// construction — callers should treat that as a bug if it happens.
/// Column list for all SurveySession SELECT queries. Keep in sync with
/// `row_to_session` below and `SurveySession` in types.rs.
pub const SESSION_COLS: &str = "id, character_name, server_name, started_at, ended_at, \
     start_trigger, crafted_count, consumed_count, notes, \
     name, user_started_at, user_ended_at, \
     first_craft_at, last_craft_at, first_loot_at, last_loot_at";

pub fn active_session<C: DbRead + ?Sized>(
    conn: &C,
    character: &str,
    server: &str,
) -> Result<Option<SurveySession>> {
    conn.query_row(
        &format!(
            "SELECT {SESSION_COLS} FROM survey_sessions \
             WHERE character_name = ?1 AND server_name = ?2 AND ended_at IS NULL \
             ORDER BY id DESC LIMIT 1"
        ),
        params![character, server],
        row_to_session,
    )
    .optional()
}

/// Fetch a specific session by ID.
pub fn get_session<C: DbRead + ?Sized>(conn: &C, session_id: i64) -> Result<Option<SurveySession>> {
    conn.query_row(
        &format!("SELECT {SESSION_COLS} FROM survey_sessions WHERE id = ?1"),
        params![session_id],
        row_to_session,
    )
    .optional()
}

/// Atomically increment `consumed_count` for a session. Called by the
/// aggregator when a survey map use is recorded.
pub fn increment_consumed_count(conn: &Connection, session_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE survey_sessions SET consumed_count = consumed_count + 1
         WHERE id = ?1",
        params![session_id],
    )?;
    Ok(())
}

/// Only fires on open sessions (`ended_at IS NULL`): the close-time
/// [`recompute_session_bounds_and_end`] owns finalized bounds, and a
/// delayed gain attributed to a closed session's use must not drift
/// them. Same precedent as [`tighten_started_at`].
pub fn update_first_loot_at(conn: &Connection, session_id: i64, ts: &str) -> Result<()> {
    conn.execute(
        "UPDATE survey_sessions SET first_loot_at = ?2
         WHERE id = ?1 AND ended_at IS NULL AND first_loot_at IS NULL",
        params![session_id, ts],
    )?;
    Ok(())
}

/// Only fires on open sessions (`ended_at IS NULL`) — see
/// [`update_first_loot_at`].
pub fn update_last_loot_at(conn: &Connection, session_id: i64, ts: &str) -> Result<()> {
    conn.execute(
        "UPDATE survey_sessions SET last_loot_at = ?2
         WHERE id = ?1 AND ended_at IS NULL AND (last_loot_at IS NULL OR last_loot_at < ?2)",
        params![session_id, ts],
    )?;
    Ok(())
}

/// Incrementally tighten `started_at` for an open session: if `ts` is
/// earlier than the current `started_at`, update it. This keeps the session
/// header accurate for live/open sessions without waiting for the full
/// `recompute_session_bounds_and_end` that runs at close time.
///
/// Only fires on open sessions (`ended_at IS NULL`) to avoid mutating
/// already-finalized bounds.
pub fn tighten_started_at(conn: &Connection, session_id: i64, ts: &str) -> Result<()> {
    conn.execute(
        "UPDATE survey_sessions SET started_at = ?2
         WHERE id = ?1 AND ended_at IS NULL AND started_at > ?2",
        params![session_id, ts],
    )?;
    Ok(())
}

/// Incrementally extend `ended_at` for an open session: sets `ended_at`
/// to `ts` if `ts` is later than the current latest timestamp. Unlike the
/// close-time recompute, this gives the frontend a rough "last activity"
/// timestamp for live sessions.
///
/// Only fires on open sessions (`ended_at IS NULL` is NOT checked here
/// because open sessions don't have an ended_at — instead we use a
/// separate column-free approach: the frontend already reads
/// `last_loot_at` / `last_craft_at` for the "last activity" display).
/// This is a no-op placeholder reserved for future use.
pub fn update_session_name(conn: &Connection, session_id: i64, name: &str) -> Result<()> {
    conn.execute(
        "UPDATE survey_sessions SET name = ?2 WHERE id = ?1",
        params![session_id, name],
    )?;
    Ok(())
}

pub fn update_session_user_times(
    conn: &Connection,
    session_id: i64,
    user_started_at: Option<&str>,
    user_ended_at: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE survey_sessions SET user_started_at = ?2, user_ended_at = ?3 WHERE id = ?1",
        params![session_id, user_started_at, user_ended_at],
    )?;
    Ok(())
}

// ============================================================
// Uses
// ============================================================

/// Record a survey-map use. Returns the allocated `id`. The new row defaults
/// to `status = pending_loot` since loot may still arrive (motherlode mining
/// cycle, multihit window).
#[allow(clippy::too_many_arguments)]
pub fn insert_use(
    conn: &Connection,
    session_id: Option<i64>,
    character: &str,
    server: &str,
    used_at: &str,
    map_internal_name: &str,
    map_display_name: &str,
    kind: SurveyUseKind,
    area: Option<&str>,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO survey_uses
            (session_id, character_name, server_name, used_at,
             map_internal_name, map_display_name, kind, area)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            session_id,
            character,
            server,
            used_at,
            map_internal_name,
            map_display_name,
            kind.as_str(),
            area
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Update the status of a use. Used to move from `pending_loot` to
/// `completed` / `aborted` when the per-kind window closes.
pub fn set_use_status(conn: &Connection, use_id: i64, status: SurveyUseStatus) -> Result<()> {
    conn.execute(
        "UPDATE survey_uses SET status = ?2 WHERE id = ?1",
        params![use_id, status.as_str()],
    )?;
    Ok(())
}

/// Add to a use's denormalized `loot_qty` total. Called by the aggregator
/// each time it attributes a gain to this use.
pub fn add_loot_qty(conn: &Connection, use_id: i64, delta: u32) -> Result<()> {
    conn.execute(
        "UPDATE survey_uses SET loot_qty = loot_qty + ?2 WHERE id = ?1",
        params![use_id, delta],
    )?;
    Ok(())
}

/// Fetch a use by ID.
pub fn get_use(conn: &Connection, use_id: i64) -> Result<Option<SurveyUse>> {
    conn.query_row(
        "SELECT id, session_id, character_name, server_name, used_at,
                map_internal_name, map_display_name, kind, area, status, loot_qty
         FROM survey_uses WHERE id = ?1",
        params![use_id],
        row_to_use,
    )
    .optional()
}

/// The most-recently-used survey use belonging to a session, at or before a
/// gain timestamp, if any: `(use id, kind, used_at)`.
///
/// Used by the chat-loot identity fallback: a gain identifiable as survey
/// yield (Ore/MetalSlab keywords, …) attributes to the most recent survey
/// map consumed in the active session. The `used_at <= gain` bound matters:
/// without it a delayed (older-stamped) gain arriving after a newer use
/// would attribute to that newer use. Ordered by `used_at` then `id` so
/// the latest map at-or-before the gain wins even when two uses share a
/// second-resolution timestamp. The caller enforces the Basic window —
/// a Basic use only attracts same-tick gains; other kinds have no window.
pub fn latest_use_for_session(
    conn: &Connection,
    session_id: i64,
    gain_timestamp_iso: &str,
) -> Result<Option<(i64, SurveyUseKind, String)>> {
    conn.query_row(
        "SELECT id, kind, used_at FROM survey_uses
         WHERE session_id = ?1 AND used_at <= ?2
         ORDER BY used_at DESC, id DESC LIMIT 1",
        params![session_id, gain_timestamp_iso],
        |row| {
            let kind_str: String = row.get(1)?;
            let kind = SurveyUseKind::from_str(&kind_str).ok_or_else(|| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    format!("unknown kind value: {kind_str}").into(),
                )
            })?;
            Ok((row.get(0)?, kind, row.get(2)?))
        },
    )
    .optional()
}

/// True when a Basic use is part of a back-to-back chain: another Basic use
/// for the same character/server has `used_at` within `window_secs` before
/// this use's `used_at` (same-second duplicates count — manual recordings
/// share second resolution; the use itself is excluded by id).
///
/// Speed bonus is an emergent timing property (issue #211): the game appends
/// bonus rewards when a Basic survey is collected within X seconds of the
/// prior use. Chat carries no per-item bonus marker since the Player.log
/// `ProcessScreenText "(speed bonus!)"` signal went away, so the claim-time
/// stamp flags every row of a chained use — NEVER infer bonus from quantity
/// patterns. Motherlode/Multihit have no speed bonus (see
/// `docs/architecture/survey-mechanics.md`): only Basic rows chain, and
/// callers only invoke this for Basic uses.
pub fn basic_use_is_chained(
    conn: &Connection,
    character: &str,
    server: &str,
    survey_use_id: i64,
    used_at_iso: &str,
    window_secs: u32,
) -> Result<bool> {
    let chained: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM survey_uses
         WHERE character_name = ?2 AND server_name = ?3
           AND kind = 'basic'
           AND id != ?1
           AND used_at <= ?4
           AND used_at >= datetime(?4, '-' || ?5 || ' seconds'))",
        params![survey_use_id, character, server, used_at_iso, window_secs],
        |row| row.get(0),
    )?;
    Ok(chained)
}

/// Stamp `$.is_speed_bonus` on the untagged chat-status ledger row the live
/// attribution just resolved. Same newest-row match predicate the
/// aggregator's tag UPDATE (`attribute_and_tag_chat_gain`) uses
/// (timestamp/identity/item/quantity, `source_kind IS NULL`,
/// `ORDER BY rowid DESC LIMIT 1`), so both hit the same row when run
/// back-to-back in one transaction. Runs BEFORE the tag: its
/// `json_set(..., '$.survey_use_id', …)` merge preserves the flag, and its
/// `source_kind IS NULL` guard still matches because this only touches
/// `source_details`.
///
/// Best-effort: returns rows stamped (0 when the row vanished between
/// checkouts — the tag's zero-match arm then rolls back and a later pass
/// reclaims the gain). Callers log failures, never propagate.
pub fn mark_live_chat_gain_as_speed_bonus(
    conn: &Connection,
    character: &str,
    server: &str,
    timestamp_iso: &str,
    item_name: &str,
    quantity: u32,
) -> Result<usize> {
    let updated = conn.execute(
        "UPDATE item_transactions
            SET source_details = json_set(
                    CASE WHEN json_valid(source_details, 10)
                         THEN CASE WHEN json_type(source_details) = 'object'
                                   THEN source_details ELSE '{}' END
                         ELSE '{}' END,
                    '$.is_speed_bonus', json('true'))
          WHERE rowid = (SELECT rowid FROM item_transactions
                         WHERE timestamp = ?1
                           AND character_name = ?2
                           AND server_name = ?3
                           AND source = 'chat_status'
                           AND source_kind IS NULL
                           AND context = 'loot'
                           AND item_name = ?4
                           AND quantity = ?5
                         ORDER BY rowid DESC LIMIT 1)",
        params![timestamp_iso, character, server, item_name, quantity],
    )?;
    Ok(updated)
}

/// Mirrors `aggregator::SPEED_BONUS_CHAIN_WINDOW_SECS` (private there):
/// the pre-pass recomputes each nearer use's bonus with the same window
/// the aggregator used at its record time.
const SPEED_BONUS_CHAIN_WINDOW_SECS: u32 = 5;

/// `cdn_available` mirrors the live gate in
/// [`crate::survey::aggregator::SurveySessionAggregator::attribute_chat_gain`]:
/// with CDN data the prefix exclusion above is sufficient (a crafted map
/// would have resolved to a `GeologySurvey*`/`MiningSurvey*` internal
/// name); without it, crafted-map rows carry NULL `internal_name` and must
/// ALSO fail the display name's verified "survey" signal, or a map crafted
/// within seconds of a use is vacuumed in as loot.
#[allow(clippy::too_many_arguments)]
pub fn claim_unlinked_chat_loot_near(
    conn: &Connection,
    survey_use_id: i64,
    character: &str,
    server: &str,
    used_at_iso: &str,
    window_secs: u32,
    is_speed_bonus: bool,
    cdn_available: bool,
) -> Result<u32> {
    // Nearer-use re-claim pre-pass (TODO 248 follow-up): rows inserted
    // by a later scan can sit nearer an already-claimed recorded use
    // than this one. Without re-running that use's claim first they
    // would strand untagged forever (this claim's NOT EXISTS skips
    // them, and no later claim re-runs the nearer use). Only uses
    // within 2*window can win rows inside this window. Each re-claim
    // bumps loot_qty for rows it newly tags (the caller's bump covers
    // only this use's returned total).
    let mut stmt = conn.prepare(
        "SELECT id, used_at, kind FROM survey_uses
         WHERE character_name = ?2 AND server_name = ?3 AND id <> ?1
           AND ABS(strftime('%s', used_at) - strftime('%s', ?4)) <= (2 * ?5)
         ORDER BY used_at, id",
    )?;
    let nearers: Vec<(i64, String, String)> = stmt
        .query_map(
            params![survey_use_id, character, server, used_at_iso, window_secs],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    for (other_id, other_used_at, other_kind) in nearers {
        let other_bonus = other_kind == "basic"
            && basic_use_is_chained(
                conn,
                character,
                server,
                other_id,
                &other_used_at,
                SPEED_BONUS_CHAIN_WINDOW_SECS,
            )?;
        let claimed_other = claim_rows_for_use(
            conn,
            other_id,
            character,
            server,
            &other_used_at,
            window_secs,
            other_bonus,
            cdn_available,
        )?;
        if claimed_other > 0 {
            add_loot_qty(conn, other_id, claimed_other)?;
            // Same completion tail record_manual_use applies to its own
            // use: Basic completes on claimed loot, and the session gets
            // first/last-loot stamps — otherwise a nearer Basic use that
            // only gains rows via this pre-pass stays pending_loot with
            // loot_qty > 0 (blocking the crafting auto-end check).
            if other_kind == "basic" {
                set_use_status(conn, other_id, SurveyUseStatus::Completed)?;
            }
            if let Some(su) = get_use(conn, other_id)? {
                if let Some(sid) = su.session_id {
                    update_first_loot_at(conn, sid, &other_used_at)?;
                    update_last_loot_at(conn, sid, &other_used_at)?;
                    tighten_started_at(conn, sid, &other_used_at)?;
                }
            }
        }
    }
    claim_rows_for_use(
        conn,
        survey_use_id,
        character,
        server,
        used_at_iso,
        window_secs,
        is_speed_bonus,
        cdn_available,
    )
}

#[allow(clippy::too_many_arguments)]
fn claim_rows_for_use(
    conn: &Connection,
    survey_use_id: i64,
    character: &str,
    server: &str,
    used_at_iso: &str,
    window_secs: u32,
    is_speed_bonus: bool,
    cdn_available: bool,
) -> Result<u32> {
    // Nearest-use assignment (TODO 248): a row inside several recorded
    // uses' windows tags to its NEAREST recorded use (ties to the lower
    // use id), so two recorded uses inside one window cannot
    // cross-attribute regardless of claim order among them. Uses not
    // yet recorded at claim time are invisible to the NOT EXISTS (the
    // retained limit): live chronological processing is unaffected
    // (future rows do not exist yet); backfill after uses land gets
    // exact splits, and the public pre-pass above re-runs nearer
    // recorded uses so late scan rows inside this claim's window tag
    // instead of stranding. Rows nearer a not-yet-recorded use still
    // tag to this use today and are not moved later.
    const BASE_PREDICATE: &str = "character_name = ?2
           AND server_name = ?3
           AND source = 'chat_status'
           AND context = 'loot'
           AND source_kind IS NULL
           AND quantity > 0
           AND (internal_name IS NULL
                OR (internal_name NOT LIKE 'GeologySurvey%'
                    AND internal_name NOT LIKE 'MiningSurvey%'))
           AND timestamp BETWEEN datetime(?4, '-' || ?5 || ' seconds')
                             AND datetime(?4, '+' || ?5 || ' seconds')
           AND NOT EXISTS (
               SELECT 1 FROM survey_uses other
               WHERE other.id <> ?1
                 AND other.character_name = ?2
                 AND other.server_name = ?3
                 AND (ABS(strftime('%s', item_transactions.timestamp) - strftime('%s', other.used_at))
                      < ABS(strftime('%s', item_transactions.timestamp) - strftime('%s', ?4))
                   OR (ABS(strftime('%s', item_transactions.timestamp) - strftime('%s', other.used_at))
                       = ABS(strftime('%s', item_transactions.timestamp) - strftime('%s', ?4))
                       AND other.id < ?1)))";
    // CDN-down arm of the live gate: NULL-internal rows whose display
    // name carries "survey" are crafted maps, not loot.
    let predicate;
    let predicate_ref: &str = if cdn_available {
        BASE_PREDICATE
    } else {
        predicate = format!(
            "{BASE_PREDICATE} AND (item_name IS NULL OR lower(item_name) NOT LIKE '%survey%')"
        );
        &predicate
    };

    let total: u32 = conn.query_row(
        &format!("SELECT COALESCE(SUM(quantity), 0) FROM item_transactions WHERE {predicate_ref}"),
        params![survey_use_id, character, server, used_at_iso, window_secs],
        |row| row.get(0),
    )?;
    if total == 0 {
        return Ok(0);
    }
    if is_speed_bonus {
        conn.execute(
            &format!(
                "UPDATE item_transactions
                    SET source_kind = 'survey_chat',
                        source_details = json_set(
                                                  CASE WHEN json_valid(source_details, 10)
                                                       THEN CASE WHEN json_type(source_details) = 'object'
                                                                 THEN source_details ELSE '{{}}' END
                                                       ELSE '{{}}' END,
                                                  '$.survey_use_id', ?1,
                                                  '$.is_speed_bonus', json('true'))
                  WHERE {predicate_ref}"
            ),
            params![survey_use_id, character, server, used_at_iso, window_secs],
        )?;
    } else {
        conn.execute(
            &format!(
                "UPDATE item_transactions
                    SET source_kind = 'survey_chat',
                        source_details = json_set(
                                                  CASE WHEN json_valid(source_details, 10)
                                                       THEN CASE WHEN json_type(source_details) = 'object'
                                                                 THEN source_details ELSE '{{}}' END
                                                       ELSE '{{}}' END,
                                                  '$.survey_use_id', ?1)
                  WHERE {predicate_ref}"
            ),
            params![survey_use_id, character, server, used_at_iso, window_secs],
        )?;
    }
    Ok(total)
}

/// True when the Player.log pipeline already counted this exact gain against
/// `use_id` — i.e. a `player_log` row with the same use, quantity, item and
/// a timestamp within `window_secs` exists. The chat pipeline calls this
/// before bumping `loot_qty` so a gain seen by both logs bumps once.
///
/// Item matching is deliberately loose (`internal_name` OR `item_name`):
/// the two pipelines spell names differently (log-internal vs chat-display)
/// and either column may be NULL when CDN resolution failed. Quantity +
/// same-second timestamp + same use already narrows to one game gain; the
/// name check only breaks ties. Pass `item_name = None` to match on
/// use/quantity/time alone.
pub fn player_gain_already_counted(
    conn: &Connection,
    use_id: i64,
    qty: u32,
    timestamp_iso: &str,
    item_name: Option<&str>,
    window_secs: u32,
) -> Result<bool> {
    // Fail-dangerous if downgraded: a query error must NEVER read as "not
    // counted" — that double-bumps loot_qty with no error and no log.
    // Callers skip attribution on Err (a later rescan or retro-claim
    // heals cleanly).
    let counted: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM item_transactions
          WHERE survey_use_id = ?1
            AND source = 'player_log'
            AND quantity = ?2
            AND timestamp BETWEEN datetime(?3, '-' || ?4 || ' seconds')
                            AND datetime(?3, '+' || ?4 || ' seconds')
            AND (?5 IS NULL OR internal_name = ?5 OR item_name = ?5))",
        params![use_id, qty, timestamp_iso, window_secs, item_name],
        |r| r.get(0),
    )?;
    Ok(counted)
}

/// True when an untagged legacy Player.log loot row that looks like this
/// gain's twin already exists. Pre-cutoff gains were written to the ledger
/// *without* a `survey_use_id` (their provenance never carried one), so the
/// tagged check above misses them. Matching them here lets a rescan skip its
/// bump for a gain the retired pipeline already counted.
pub fn untagged_player_gain_exists(
    conn: &Connection,
    character: &str,
    server: &str,
    qty: u32,
    timestamp_iso: &str,
    item_name: Option<&str>,
    window_secs: u32,
) -> Result<bool> {
    // Same fail-dangerous contract as player_gain_already_counted: Err
    // means "unknown", never "absent". Callers skip attribution on Err.
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM item_transactions
          WHERE character_name = ?1
            AND server_name = ?2
            AND source = 'player_log'
            AND context = 'loot'
            AND survey_use_id IS NULL
            AND quantity = ?3
            AND timestamp BETWEEN datetime(?4, '-' || ?5 || ' seconds')
                            AND datetime(?4, '+' || ?5 || ' seconds')
            AND (?6 IS NULL OR internal_name = ?6 OR item_name = ?6))",
        params![
            character,
            server,
            qty,
            timestamp_iso,
            window_secs,
            item_name
        ],
        |r| r.get(0),
    )?;
    Ok(exists)
}

/// All uses belonging to a session, ordered by `used_at` ascending.
pub fn uses_for_session<C: DbRead + ?Sized>(conn: &C, session_id: i64) -> Result<Vec<SurveyUse>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, character_name, server_name, used_at,
                map_internal_name, map_display_name, kind, area, status, loot_qty
         FROM survey_uses WHERE session_id = ?1 ORDER BY used_at ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![session_id], row_to_use)?;
    rows.collect()
}

/// Computed bounds for a session's activity, derived from the actual
/// event timestamps rather than wall-clock at session-start/end time.
/// Both fields are `None` when the session has no uses yet.
#[derive(Debug, Clone)]
pub struct SessionTimeBounds {
    pub earliest: Option<String>,
    pub latest: Option<String>,
}

/// Compute the earliest/latest event timestamps associated with a session
/// by combining `survey_uses.used_at` and `item_transactions.timestamp`
/// for any transaction attributed via the generated `survey_use_id` column.
///
/// Used by [`recompute_session_bounds_and_end`] to correct the session
/// header so start/end reflect when activity actually happened — important
/// for replayed / old-log data where wall-clock `Utc::now()` is wrong.
pub fn session_time_bounds(conn: &Connection, session_id: i64) -> Result<SessionTimeBounds> {
    // Earliest: MIN across crafting start, survey-use consumption, and
    // attributed item_transactions. Including first_craft_at ensures the
    // session start reflects when the user began crafting maps, not just
    // when the first map was consumed (which can be minutes later).
    let earliest: Option<String> = conn
        .query_row(
            "SELECT MIN(t) FROM (
                SELECT first_craft_at AS t FROM survey_sessions WHERE id = ?1 AND first_craft_at IS NOT NULL
                UNION ALL
                SELECT used_at AS t FROM survey_uses WHERE session_id = ?1
                UNION ALL
                SELECT it.timestamp AS t
                FROM item_transactions it
                JOIN survey_uses u ON u.id = it.survey_use_id
                WHERE u.session_id = ?1
             )",
            params![session_id],
            |row| row.get::<_, Option<String>>(0),
        )
        ?;

    let latest: Option<String> = conn
        .query_row(
            "SELECT MAX(t) FROM (
                SELECT last_loot_at AS t FROM survey_sessions WHERE id = ?1 AND last_loot_at IS NOT NULL
                UNION ALL
                SELECT used_at AS t FROM survey_uses WHERE session_id = ?1
                UNION ALL
                SELECT it.timestamp AS t
                FROM item_transactions it
                JOIN survey_uses u ON u.id = it.survey_use_id
                WHERE u.session_id = ?1
             )",
            params![session_id],
            |row| row.get::<_, Option<String>>(0),
        )
        ?;

    Ok(SessionTimeBounds { earliest, latest })
}

/// Correct a session's `started_at` and `ended_at` to match the earliest and
/// latest event timestamps actually attributed to it. Called when a session
/// closes so both live and replayed sessions store bounds that reflect the
/// real activity window instead of the wall-clock moment the end button (or
/// auto-end) fired.
///
/// `fallback_ended_at` is used when the session has no events at all
/// (nothing to derive an end from).
pub fn recompute_session_bounds_and_end(
    conn: &Connection,
    session_id: i64,
    fallback_ended_at: &str,
) -> Result<()> {
    let bounds = session_time_bounds(conn, session_id)?;
    let new_started = bounds.earliest.as_deref();
    let new_ended = bounds.latest.as_deref().unwrap_or(fallback_ended_at);

    if let Some(started) = new_started {
        conn.execute(
            "UPDATE survey_sessions SET started_at = ?2, ended_at = ?3 WHERE id = ?1",
            params![session_id, started, new_ended],
        )?;
    } else {
        // No events at all — just set ended_at, leave started_at alone.
        conn.execute(
            "UPDATE survey_sessions SET ended_at = ?2 WHERE id = ?1 AND ended_at IS NULL",
            params![session_id, new_ended],
        )?;
    }
    Ok(())
}

// ============================================================
// Row mappers
// ============================================================

fn row_to_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<SurveySession> {
    row_to_session_offset(row, 0)
}

/// Parse a `SurveySession` from a row where session columns start at the
/// given column offset. Shared by both the persistence layer (offset 0)
/// and the commands layer (offset varies in joined queries).
pub fn row_to_session_offset(row: &rusqlite::Row<'_>, o: usize) -> rusqlite::Result<SurveySession> {
    let trigger_str: String = row.get(o + 5)?;
    let start_trigger = SessionStartTrigger::from_str(&trigger_str).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            o + 5,
            rusqlite::types::Type::Text,
            format!("unknown start_trigger value: {trigger_str}").into(),
        )
    })?;
    Ok(SurveySession {
        id: row.get(o)?,
        character_name: row.get(o + 1)?,
        server_name: row.get(o + 2)?,
        started_at: row.get(o + 3)?,
        ended_at: row.get(o + 4)?,
        start_trigger,
        crafted_count: row.get::<_, Option<i64>>(o + 6)?.map(|n| n as u32),
        consumed_count: row.get::<_, i64>(o + 7)? as u32,
        notes: row.get(o + 8)?,
        name: row.get(o + 9)?,
        user_started_at: row.get(o + 10)?,
        user_ended_at: row.get(o + 11)?,
        first_craft_at: row.get(o + 12)?,
        last_craft_at: row.get(o + 13)?,
        first_loot_at: row.get(o + 14)?,
        last_loot_at: row.get(o + 15)?,
    })
}

fn row_to_use(row: &rusqlite::Row<'_>) -> rusqlite::Result<SurveyUse> {
    let kind_str: String = row.get(7)?;
    let kind = SurveyUseKind::from_str(&kind_str).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            7,
            rusqlite::types::Type::Text,
            format!("unknown kind value: {kind_str}").into(),
        )
    })?;
    let status_str: String = row.get(9)?;
    let status = SurveyUseStatus::from_str(&status_str).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            9,
            rusqlite::types::Type::Text,
            format!("unknown status value: {status_str}").into(),
        )
    })?;
    Ok(SurveyUse {
        id: row.get(0)?,
        session_id: row.get(1)?,
        character_name: row.get(2)?,
        server_name: row.get(3)?,
        used_at: row.get(4)?,
        map_internal_name: row.get(5)?,
        map_display_name: row.get(6)?,
        kind,
        area: row.get(8)?,
        status,
        loot_qty: row.get::<_, i64>(10)? as u32,
    })
}

// ============================================================
// Tests
// ============================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::run_migrations;
    use rusqlite::Connection;

    /// Spin up an in-memory SQLite DB with the full migration history applied.
    /// Verifies v26 actually creates the tables this layer queries.
    fn fresh_db() -> Connection {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        run_migrations(&conn, None).expect("run migrations");
        conn
    }

    #[test]
    fn test_insert_session_and_fetch_back() {
        let conn = fresh_db();
        let id = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();

        let s = get_session(&conn, id).unwrap().expect("session present");
        assert_eq!(s.id, id);
        assert_eq!(s.character_name, "Zenith");
        assert_eq!(s.start_trigger, SessionStartTrigger::Manual);
        assert!(s.ended_at.is_none());
        assert_eq!(s.consumed_count, 0);
    }

    #[test]
    fn test_active_session_returns_only_unended() {
        let conn = fresh_db();
        let s1 = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        end_session(&conn, s1, "2026-04-15 12:30:00").unwrap();

        // No active session now
        assert!(active_session(&conn, "Zenith", "Dreva").unwrap().is_none());

        // Start a new one
        let s2 = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 13:00:00",
            SessionStartTrigger::FirstUse,
            None,
        )
        .unwrap();

        let active = active_session(&conn, "Zenith", "Dreva")
            .unwrap()
            .expect("should be active");
        assert_eq!(active.id, s2);
    }

    #[test]
    fn test_end_session_is_idempotent() {
        let conn = fresh_db();
        let id = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        end_session(&conn, id, "2026-04-15 12:30:00").unwrap();
        // Calling end_session again should not overwrite the original timestamp
        end_session(&conn, id, "2026-04-15 99:99:99").unwrap();

        let s = get_session(&conn, id).unwrap().unwrap();
        assert_eq!(s.ended_at.as_deref(), Some("2026-04-15 12:30:00"));
    }

    #[test]
    fn test_insert_use_and_loot_accumulation() {
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();

        let use_id = insert_use(
            &conn,
            Some(session),
            "Zenith",
            "Dreva",
            "2026-04-15 12:05:00",
            "GeologySurveySerbule1",
            "Serbule Blue Mineral Survey",
            SurveyUseKind::Basic,
            Some("Serbule"),
        )
        .unwrap();

        let u = get_use(&conn, use_id).unwrap().unwrap();
        assert_eq!(u.kind, SurveyUseKind::Basic);
        assert_eq!(u.status, SurveyUseStatus::PendingLoot);
        assert_eq!(u.loot_qty, 0);
        assert_eq!(u.area.as_deref(), Some("Serbule"));

        add_loot_qty(&conn, use_id, 3).unwrap();
        add_loot_qty(&conn, use_id, 5).unwrap();
        set_use_status(&conn, use_id, SurveyUseStatus::Completed).unwrap();

        let u = get_use(&conn, use_id).unwrap().unwrap();
        assert_eq!(u.loot_qty, 8);
        assert_eq!(u.status, SurveyUseStatus::Completed);
    }

    #[test]
    fn test_uses_for_session_orders_by_used_at() {
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();

        // Insert in non-chronological order
        let u_late = insert_use(
            &conn,
            Some(session),
            "Zenith",
            "Dreva",
            "2026-04-15 12:30:00",
            "GeologySurveySerbule1",
            "Serbule Blue Mineral Survey",
            SurveyUseKind::Basic,
            None,
        )
        .unwrap();
        let u_early = insert_use(
            &conn,
            Some(session),
            "Zenith",
            "Dreva",
            "2026-04-15 12:10:00",
            "GeologySurveySerbule2",
            "Serbule Green Mineral Survey",
            SurveyUseKind::Basic,
            None,
        )
        .unwrap();

        let uses = uses_for_session(&conn, session).unwrap();
        assert_eq!(uses.len(), 2);
        assert_eq!(uses[0].id, u_early);
        assert_eq!(uses[1].id, u_late);
    }

    #[test]
    fn test_latest_use_prefers_nearest_use_at_or_before_gain() {
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        let mk_use = |used_at: &str| {
            insert_use(
                &conn,
                Some(session),
                "Zenith",
                "Dreva",
                used_at,
                "MiningSurveySerbule1",
                "Serbule Copper Survey",
                SurveyUseKind::Basic,
                None,
            )
            .unwrap()
        };
        let u1 = mk_use("2026-04-15 12:03:00");
        let u2 = mk_use("2026-04-15 12:05:00");
        // Delayed gain stamped before U2 resolves to U1, not the latest use.
        assert_eq!(
            latest_use_for_session(&conn, session, "2026-04-15 12:04:00").unwrap(),
            Some((u1, SurveyUseKind::Basic, "2026-04-15 12:03:00".to_string()))
        );
        // Gain after both resolves to the newest.
        assert_eq!(
            latest_use_for_session(&conn, session, "2026-04-15 12:06:00").unwrap(),
            Some((u2, SurveyUseKind::Basic, "2026-04-15 12:05:00".to_string()))
        );
        // Gain older than every use matches nothing.
        assert_eq!(
            latest_use_for_session(&conn, session, "2026-04-15 12:02:00").unwrap(),
            None
        );
    }

    fn insert_basic_use(
        conn: &Connection,
        session: i64,
        character: &str,
        server: &str,
        used_at: &str,
    ) -> i64 {
        insert_use(
            conn,
            Some(session),
            character,
            server,
            used_at,
            "MiningSurveySerbule1",
            "Serbule Copper Survey",
            SurveyUseKind::Basic,
            None,
        )
        .unwrap()
    }

    fn insert_chat_loot(conn: &Connection, ts: &str, item: &str, qty: u32) {
        conn.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity, context, source)
             VALUES (?1, 'Zenith', 'Dreva', ?2, ?3, 'loot', 'chat_status')",
            params![ts, item, qty],
        )
        .unwrap();
    }

    fn speed_bonus_flag(conn: &Connection, item: &str) -> Option<i64> {
        conn.query_row(
            "SELECT json_extract(source_details, '$.is_speed_bonus')
             FROM item_transactions WHERE item_name = ?1",
            params![item],
            |row| row.get(0),
        )
        .unwrap()
    }

    fn insert_chat_loot_with_details(
        conn: &Connection,
        ts: &str,
        item: &str,
        qty: u32,
        details: &str,
    ) {
        conn.execute(
            "INSERT INTO item_transactions
                (timestamp, character_name, server_name, item_name, quantity,
                 context, source, source_details)
             VALUES (?1, 'Zenith', 'Dreva', ?2, ?3, 'loot', 'chat_status', ?4)",
            params![ts, item, qty, details],
        )
        .unwrap();
    }

    #[test]
    fn chained_use_detects_back_to_back_chain() {
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        let a = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:00");
        let b = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:04");
        let c = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:10");
        // B chains off A (4s inside the 5s window); A has no prior; C lands
        // 6s past B (outside the window).
        assert!(
            basic_use_is_chained(&conn, "Zenith", "Dreva", b, "2026-04-15 12:00:04", 5).unwrap()
        );
        assert!(
            !basic_use_is_chained(&conn, "Zenith", "Dreva", a, "2026-04-15 12:00:00", 5).unwrap()
        );
        assert!(
            !basic_use_is_chained(&conn, "Zenith", "Dreva", c, "2026-04-15 12:00:10", 5).unwrap()
        );
        // Same-second duplicates chain (manual recordings share second
        // resolution, and the use itself is excluded by id, not by time).
        let d = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:10");
        assert!(
            basic_use_is_chained(&conn, "Zenith", "Dreva", d, "2026-04-15 12:00:10", 5).unwrap()
        );
        // Other identities never chain each other.
        let alt_session = insert_session(
            &conn,
            "AltB",
            "Legacy",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        let alt = insert_basic_use(&conn, alt_session, "AltB", "Legacy", "2026-04-15 12:00:04");
        assert!(
            !basic_use_is_chained(&conn, "AltB", "Legacy", alt, "2026-04-15 12:00:04", 5).unwrap()
        );
    }

    #[test]
    fn chained_use_ignores_non_basic_priors() {
        // Motherlode/Multihit have no speed bonus: a Basic recorded
        // back-to-back after one is NOT chained.
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        for (map, kind) in [
            ("SimpleMetalMotherlodeKur1", SurveyUseKind::Motherlode),
            ("MiningSurveyPovus7Y", SurveyUseKind::Multihit),
        ] {
            insert_use(
                &conn,
                Some(session),
                "Zenith",
                "Dreva",
                "2026-04-15 12:00:03",
                map,
                "Survey",
                kind,
                None,
            )
            .unwrap();
        }
        let basic = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:04");
        assert!(
            !basic_use_is_chained(&conn, "Zenith", "Dreva", basic, "2026-04-15 12:00:04", 5)
                .unwrap()
        );
    }

    #[test]
    fn chained_claim_stamps_bonus_flag() {
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        let _a = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:00");
        let b = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:04");
        insert_chat_loot(&conn, "2026-04-15 12:00:04", "Iron Ore", 2);
        insert_chat_loot(&conn, "2026-04-15 12:00:05", "Copper Ore", 1);
        insert_chat_loot(&conn, "2026-04-15 12:01:00", "Iron Ore Far", 9);

        let chained =
            basic_use_is_chained(&conn, "Zenith", "Dreva", b, "2026-04-15 12:00:04", 5).unwrap();
        assert!(chained);
        let claimed = claim_unlinked_chat_loot_near(
            &conn,
            b,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:04",
            5,
            chained,
            true,
        )
        .unwrap();
        assert_eq!(claimed, 3);
        // Claimed rows carry the flag (the `= 1` shape readers check) and
        // the generated survey_use_id the loot summary joins on.
        assert_eq!(speed_bonus_flag(&conn, "Iron Ore"), Some(1));
        assert_eq!(speed_bonus_flag(&conn, "Copper Ore"), Some(1));
        let use_id: Option<i64> = conn
            .query_row(
                "SELECT survey_use_id FROM item_transactions WHERE item_name = 'Iron Ore'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(use_id, Some(b));
        // The far row stays untagged.
        let far: (Option<String>, Option<i64>) = conn
            .query_row(
                "SELECT source_kind, json_extract(source_details, '$.is_speed_bonus')
                 FROM item_transactions WHERE item_name = 'Iron Ore Far'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(far, (None, None));
    }

    #[test]
    fn unchained_claim_leaves_flag_null() {
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        let a = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:00");
        insert_chat_loot(&conn, "2026-04-15 12:00:00", "Iron Ore", 3);

        let chained =
            basic_use_is_chained(&conn, "Zenith", "Dreva", a, "2026-04-15 12:00:00", 5).unwrap();
        assert!(!chained);
        let claimed = claim_unlinked_chat_loot_near(
            &conn,
            a,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            5,
            chained,
            true,
        )
        .unwrap();
        assert_eq!(claimed, 3);
        assert_eq!(speed_bonus_flag(&conn, "Iron Ore"), None);
    }

    /// Nearest-use assignment (TODO 248): two uses inside one window must
    /// not cross-attribute — each row tags to its nearest use (ties to the
    /// lower use id), regardless of claim order. Pre-fix the first claim
    /// vacuumed every row in its ±window (claimed=10 here, second use 0).
    #[test]
    fn claim_assigns_rows_to_nearest_use() {
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        let a = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:00");
        let b = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:04");
        insert_chat_loot(&conn, "2026-04-15 12:00:01", "Iron Ore", 2); // nearer a (1s vs 3s)
        insert_chat_loot(&conn, "2026-04-15 12:00:02", "Copper Ore", 3); // tie 2s/2s -> a (lower id)
        insert_chat_loot(&conn, "2026-04-15 12:00:03", "Gem", 5); // nearer b (1s vs 3s)

        let claimed_a = claim_unlinked_chat_loot_near(
            &conn,
            a,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            5,
            false,
            true,
        )
        .unwrap();
        assert_eq!(claimed_a, 5, "a claims nearer rows + the tie");
        // a's claim already re-ran b's claim in its pre-pass (nearer
        // recorded use), tagging Gem to b and bumping b's loot_qty;
        // b's own claim call now finds nothing new.
        let claimed_b = claim_unlinked_chat_loot_near(
            &conn,
            b,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:04",
            5,
            false,
            true,
        )
        .unwrap();
        assert_eq!(claimed_b, 0, "b rows already tagged by a's pre-pass");
        let tagged = |item: &str| -> Option<i64> {
            conn.query_row(
                "SELECT survey_use_id FROM item_transactions WHERE item_name = ?1",
                [item],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(tagged("Iron Ore"), Some(a));
        assert_eq!(tagged("Copper Ore"), Some(a));
        assert_eq!(tagged("Gem"), Some(b));
    }

    /// Late scan rows (TODO 248 follow-up): rows inserted AFTER nearer
    /// uses already claimed must not strand — a later use's claim
    /// re-runs nearer recorded uses first (bumping their loot_qty), so
    /// late rows tag to their nearest use instead of being skipped by
    /// every later claim's NOT EXISTS forever.
    #[test]
    fn claim_reruns_nearer_uses_for_late_scan_rows() {
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        let a = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:00");
        let b = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:04");
        let cu = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:08");
        // Record-time claims: no rows exist yet.
        for (use_id, ts) in [(a, "2026-04-15 12:00:00"), (b, "2026-04-15 12:00:04")] {
            let claimed =
                claim_unlinked_chat_loot_near(&conn, use_id, "Zenith", "Dreva", ts, 5, false, true)
                    .unwrap();
            assert_eq!(claimed, 0);
        }
        // Late scan rows land afterwards.
        insert_chat_loot(&conn, "2026-04-15 12:00:01", "Iron Ore", 2);
        insert_chat_loot(&conn, "2026-04-15 12:00:03", "Gem", 5);
        // C's claim re-runs nearer uses first; both rows are nearer
        // a/b than c, so c itself claims 0.
        let claimed_c = claim_unlinked_chat_loot_near(
            &conn,
            cu,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:08",
            5,
            false,
            true,
        )
        .unwrap();
        assert_eq!(claimed_c, 0);
        let tagged = |item: &str| -> Option<i64> {
            conn.query_row(
                "SELECT survey_use_id FROM item_transactions WHERE item_name = ?1",
                [item],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(tagged("Iron Ore"), Some(a), "late row tags to nearer a");
        assert_eq!(tagged("Gem"), Some(b), "late row tags to nearer b");
        let loot_qty = |use_id: i64| -> i64 {
            conn.query_row(
                "SELECT loot_qty FROM survey_uses WHERE id = ?1",
                [use_id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(loot_qty(a), 2, "pre-pass bumps a loot_qty");
        assert_eq!(loot_qty(b), 5, "pre-pass bumps b loot_qty");
        assert_eq!(loot_qty(cu), 0);
        // Completion tail: nearer Basic uses gaining late rows complete
        // and stamp their session, like record_manual_use does for its
        // own use — otherwise they sit pending_loot with loot_qty > 0.
        let status = |use_id: i64| -> String {
            conn.query_row(
                "SELECT status FROM survey_uses WHERE id = ?1",
                [use_id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(status(a), "completed");
        assert_eq!(status(b), "completed");
        assert_eq!(status(cu), "pending_loot");
        let first_loot: Option<String> = conn
            .query_row(
                "SELECT first_loot_at FROM survey_sessions WHERE id = ?1",
                [session],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(first_loot.as_deref(), Some("2026-04-15 12:00:00"));
    }

    /// Boundary (TODO 248): uses exactly 2*window apart and a row midway
    /// (inside both inclusive windows, tied) — the later claim's pre-pass
    /// must include the earlier use (`<=`), or the tie row strands.
    #[test]
    fn claim_reruns_use_exactly_two_windows_away() {
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        let a = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:00");
        let c = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:10");
        let claimed_a = claim_unlinked_chat_loot_near(
            &conn,
            a,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            5,
            false,
            true,
        )
        .unwrap();
        assert_eq!(claimed_a, 0);
        insert_chat_loot(&conn, "2026-04-15 12:00:05", "Iron Ore", 3);
        let claimed_c = claim_unlinked_chat_loot_near(
            &conn,
            c,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:10",
            5,
            false,
            true,
        )
        .unwrap();
        assert_eq!(claimed_c, 0, "tie row belongs to a, claimed via pre-pass");
        let tagged: Option<i64> = conn
            .query_row(
                "SELECT survey_use_id FROM item_transactions WHERE item_name = 'Iron Ore'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tagged, Some(a));
    }

    #[test]
    fn speed_bonus_stamp_keeps_malformed_source_details_a_json_object() {
        // Kills a revert of mark_live_chat_gain_as_speed_bonus's guarded CASE
        // (json_valid(source_details, 10) + json_type = 'object') to a plain
        // json_set(source_details, ...) or COALESCE(source_details, '{}'):
        // 'not-json' makes json_set raise and '[]' silently drops the key.
        for details in ["not-json", "[]"] {
            let conn = fresh_db();
            insert_chat_loot_with_details(&conn, "2026-04-15 12:00:00", "Iron Ore", 2, details);
            let stamped = mark_live_chat_gain_as_speed_bonus(
                &conn,
                "Zenith",
                "Dreva",
                "2026-04-15 12:00:00",
                "Iron Ore",
                2,
            )
            .unwrap_or_else(|e| panic!("speed-bonus stamp failed for {details:?}: {e}"));
            assert_eq!(stamped, 1, "source_details={details}");
            let (valid, ty, flag): (i64, String, Option<i64>) = conn
                .query_row(
                    "SELECT json_valid(source_details), json_type(source_details),
                            json_extract(source_details, '$.is_speed_bonus')
                     FROM item_transactions WHERE item_name = 'Iron Ore'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .unwrap();
            assert_eq!(
                (valid, ty.as_str(), flag),
                (1, "object", Some(1)),
                "source_details={details}"
            );
        }
    }

    #[test]
    fn claim_keeps_malformed_source_details_a_json_object() {
        // Kills a revert of claim_unlinked_chat_loot_near's non-bonus UPDATE
        // guard (json_valid(source_details, 10) + json_type = 'object') to a
        // plain json_set(source_details, ...) or COALESCE(source_details, '{}'):
        // 'not-json' makes json_set raise and '[]' silently drops the key.
        for details in ["not-json", "[]"] {
            let conn = fresh_db();
            let session = insert_session(
                &conn,
                "Zenith",
                "Dreva",
                "2026-04-15 12:00:00",
                SessionStartTrigger::Manual,
                None,
            )
            .unwrap();
            let use_id = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:00");
            insert_chat_loot_with_details(&conn, "2026-04-15 12:00:00", "Iron Ore", 3, details);
            let claimed = claim_unlinked_chat_loot_near(
                &conn,
                use_id,
                "Zenith",
                "Dreva",
                "2026-04-15 12:00:00",
                5,
                false,
                true,
            )
            .unwrap_or_else(|e| panic!("claim failed for {details:?}: {e}"));
            assert_eq!(claimed, 3, "source_details={details}");
            let (valid, ty, linked, flag): (i64, String, Option<i64>, Option<i64>) = conn
                .query_row(
                    "SELECT json_valid(source_details), json_type(source_details),
                            survey_use_id, json_extract(source_details, '$.is_speed_bonus')
                     FROM item_transactions WHERE item_name = 'Iron Ore'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .unwrap();
            assert_eq!(
                (valid, ty.as_str()),
                (1, "object"),
                "source_details={details}"
            );
            assert_eq!(linked, Some(use_id), "source_details={details}");
            assert_eq!(flag, None, "non-bonus claim must not set the flag");
        }
    }

    #[test]
    fn bonus_claim_keeps_malformed_source_details_a_json_object() {
        // Same guard on the is_speed_bonus arm of claim_unlinked_chat_loot_near:
        // kills a revert to plain json_set / COALESCE, which errors on
        // 'not-json' and drops both keys on '[]'.
        for details in ["not-json", "[]"] {
            let conn = fresh_db();
            let session = insert_session(
                &conn,
                "Zenith",
                "Dreva",
                "2026-04-15 12:00:00",
                SessionStartTrigger::Manual,
                None,
            )
            .unwrap();
            let use_id = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:00");
            insert_chat_loot_with_details(&conn, "2026-04-15 12:00:00", "Iron Ore", 3, details);
            let claimed = claim_unlinked_chat_loot_near(
                &conn,
                use_id,
                "Zenith",
                "Dreva",
                "2026-04-15 12:00:00",
                5,
                true,
                true,
            )
            .unwrap_or_else(|e| panic!("bonus claim failed for {details:?}: {e}"));
            assert_eq!(claimed, 3, "source_details={details}");
            let (valid, ty, linked, flag): (i64, String, Option<i64>, Option<i64>) = conn
                .query_row(
                    "SELECT json_valid(source_details), json_type(source_details),
                            survey_use_id, json_extract(source_details, '$.is_speed_bonus')
                     FROM item_transactions WHERE item_name = 'Iron Ore'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .unwrap();
            assert_eq!(
                (valid, ty.as_str()),
                (1, "object"),
                "source_details={details}"
            );
            assert_eq!(linked, Some(use_id), "source_details={details}");
            assert_eq!(flag, Some(1), "bonus claim stamps the flag");
        }
    }

    #[test]
    fn retro_claim_excludes_crafted_map_only_when_cdn_down() {
        // CDN-down crafted maps carry NULL internal_name (resolution
        // failed): without the display-name arm they read as loot and a
        // map crafted within seconds of a use is vacuumed in. CDN-up
        // keeps admitting NULL-internal rows — with resolution working,
        // NULL means "unresolvable item", not "map" (mirrors the live
        // gate in `attribute_chat_gain`).
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        let a = insert_basic_use(&conn, session, "Zenith", "Dreva", "2026-04-15 12:00:00");
        insert_chat_loot(&conn, "2026-04-15 12:00:00", "Iron Ore", 3);
        insert_chat_loot(
            &conn,
            "2026-04-15 12:00:02",
            "Serbule Blue Mineral Survey",
            1,
        );

        let claimed_down = claim_unlinked_chat_loot_near(
            &conn,
            a,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            5,
            false,
            false,
        )
        .unwrap();
        assert_eq!(claimed_down, 3, "crafted map excluded when CDN is down");
        let map_tag: Option<String> = conn
            .query_row(
                "SELECT source_kind FROM item_transactions WHERE item_name = 'Serbule Blue Mineral Survey'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(map_tag, None);

        let claimed_up = claim_unlinked_chat_loot_near(
            &conn,
            a,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            5,
            false,
            true,
        )
        .unwrap();
        assert_eq!(claimed_up, 1, "NULL-internal row admitted when CDN is up");
    }

    #[test]
    fn closed_session_loot_bounds_stay_final() {
        // Close-time `recompute_session_bounds_and_end` owns finalized
        // bounds: loot attributed afterwards (delayed gains, heals) must
        // still bump `loot_qty` on the use but never drift the session
        // header. Same precedent as `tighten_started_at`.
        let conn = fresh_db();
        let session = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        end_session(&conn, session, "2026-04-15 12:30:00").unwrap();

        update_first_loot_at(&conn, session, "2026-04-15 12:05:00").unwrap();
        update_last_loot_at(&conn, session, "2026-04-15 12:05:00").unwrap();
        let s = get_session(&conn, session).unwrap().unwrap();
        assert_eq!(s.first_loot_at, None);
        assert_eq!(s.last_loot_at, None);

        // A session closed WITH bounds keeps them too.
        let session2 = insert_session(
            &conn,
            "Zenith",
            "Dreva",
            "2026-04-15 12:00:00",
            SessionStartTrigger::Manual,
            None,
        )
        .unwrap();
        update_first_loot_at(&conn, session2, "2026-04-15 12:05:00").unwrap();
        update_last_loot_at(&conn, session2, "2026-04-15 12:10:00").unwrap();
        end_session(&conn, session2, "2026-04-15 12:30:00").unwrap();
        update_first_loot_at(&conn, session2, "2026-04-15 12:01:00").unwrap();
        update_last_loot_at(&conn, session2, "2026-04-15 12:40:00").unwrap();
        let s2 = get_session(&conn, session2).unwrap().unwrap();
        assert_eq!(s2.first_loot_at.as_deref(), Some("2026-04-15 12:05:00"));
        assert_eq!(s2.last_loot_at.as_deref(), Some("2026-04-15 12:10:00"));
    }
}
