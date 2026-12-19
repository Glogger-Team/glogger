use super::{DbRead, WriteConn};
/// Database commands for chat message operations
use crate::chat_parser::ChatMessage;
use crate::settings::{ConditionMatch, WatchCondition, WatchRule};
use crate::time_utils::format_db_timestamp;
use rusqlite::{OptionalExtension, Result, params};

/// Filter-relevant metadata for one row actually inserted into `chat_messages`.
/// The `chat-messages-inserted` event carries these so frontend chat views can
/// ignore inserts that cannot match their visible filter.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InsertedChatMessage {
    pub channel: Option<String>,
    pub sender: Option<String>,
    pub timestamp: String,
    pub message: String,
    pub item_names: Vec<String>,
}

/// Outcome of one batch insert: the inserted row count plus per-row metadata
/// for the rows that were actually inserted (excluded channels and duplicate
/// rows are omitted from both).
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatInsertOutcome {
    pub count: usize,
    pub messages: Vec<InsertedChatMessage>,
}

/// Insert a batch of chat messages into the database.
/// Messages on excluded channels are silently skipped — they must never be stored.
///
/// Runs in its own transaction (`unchecked_transaction`). Callers must NOT
/// invoke this while already inside a transaction on the same connection.
pub fn insert_chat_messages(
    conn: &rusqlite::Connection,
    messages: &[ChatMessage],
    log_file: &str,
    excluded_channels: &[String],
) -> Result<usize> {
    Ok(insert_chat_messages_with_meta(conn, messages, log_file, excluded_channels)?.count)
}

/// Same as [`insert_chat_messages`], also returning filter metadata for the
/// rows that actually inserted. The live coordinator emits this outcome as the
/// `chat-messages-inserted` payload.
pub fn insert_chat_messages_with_meta(
    conn: &rusqlite::Connection,
    messages: &[ChatMessage],
    log_file: &str,
    excluded_channels: &[String],
) -> Result<ChatInsertOutcome> {
    let tx = conn.unchecked_transaction()?;
    let mut outcome = ChatInsertOutcome::default();

    for msg in messages {
        // Never store messages from excluded channels
        if let Some(channel) = &msg.channel
            && excluded_channels.iter().any(|c| c == channel)
        {
            continue;
        }

        let timestamp = format_db_timestamp(msg.timestamp);

        // Insert the message - use INSERT OR IGNORE to handle duplicates gracefully
        let rows_affected = tx.execute(
            "INSERT OR IGNORE INTO chat_messages (timestamp, channel, sender, message, is_system, log_file, from_player)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                timestamp,
                msg.channel,
                msg.sender,
                msg.message,
                msg.is_system,
                log_file,
                msg.from_player
            ],
        )?;

        // Skip if this was a duplicate (no rows inserted)
        if rows_affected == 0 {
            continue;
        }

        // Get the ID of the inserted message
        let message_id = tx.last_insert_rowid();

        // Insert item links if any
        for link in &msg.item_links {
            // Look up the item in the game data by name
            let item_id: Option<i64> = tx
                .query_row(
                    "SELECT id FROM items WHERE name = ?1 COLLATE NOCASE",
                    params![&link.item_name],
                    |row| row.get(0),
                )
                .optional()?;

            tx.execute(
                "INSERT INTO chat_item_links (message_id, raw_text, item_name, item_id)
                 VALUES (?1, ?2, ?3, ?4)",
                params![message_id, &link.raw_text, &link.item_name, item_id],
            )?;
        }

        outcome.messages.push(InsertedChatMessage {
            channel: msg.channel.clone(),
            sender: msg.sender.clone(),
            timestamp,
            message: msg.message.clone(),
            item_names: msg.item_links.iter().map(|l| l.item_name.clone()).collect(),
        });
        outcome.count += 1;
    }

    tx.commit()?;
    Ok(outcome)
}

/// Scope of `JSON:<Type>` raw lines in a message query. `Search` never sets
/// this (raw lines stay searchable); every other chat view excludes them and
/// the JSON tab selects only them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonScope {
    Only,
    Exclude,
}

/// Get chat messages with optional filters
#[derive(Debug, Clone)]
pub struct ChatMessageFilter {
    pub channel: Option<String>,
    pub sender: Option<String>,
    pub search_text: Option<String>,
    pub start_time: Option<String>,
    pub end_time: Option<String>,
    pub has_item_links: Option<bool>,
    pub item_name: Option<String>,
    pub tell_partner: Option<String>,
    pub json_scope: Option<JsonScope>,
    pub limit: i64,
    pub offset: i64,
    /// "asc" for oldest-first, "desc" (default) for newest-first
    pub sort_order: String,
}

impl Default for ChatMessageFilter {
    fn default() -> Self {
        Self {
            channel: None,
            sender: None,
            search_text: None,
            start_time: None,
            end_time: None,
            has_item_links: None,
            item_name: None,
            tell_partner: None,
            json_scope: None,
            limit: 100,
            offset: 0,
            sort_order: "desc".to_string(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct ChatMessageRow {
    #[specta(type = u32)]
    pub id: i64,
    pub timestamp: String,
    pub channel: Option<String>,
    pub sender: Option<String>,
    pub message: String,
    pub is_system: bool,
    pub from_player: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub item_links: Vec<ChatItemLinkRow>,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct ChatItemLinkRow {
    pub raw_text: String,
    pub item_name: String,
    #[specta(type = Option<u32>)]
    pub item_id: Option<i64>,
}

/// One snapshot-consistent page: rows and the total they were selected against.
/// The client stops inferring exhaustion from a stale, separately fetched count.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPage {
    pub rows: Vec<ChatMessageRow>,
    #[specta(type = u32)]
    pub total: i64,
    pub has_more: bool,
}

/// A day-log window centred on a target, derived from ONE read snapshot: the
/// day total, the count up to the target, its same-second group and the rows
/// are all read inside one transaction, so a non-event purge cannot shift the
/// centre between statements.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatSeekWindow {
    pub rows: Vec<ChatMessageRow>,
    #[specta(type = u32)]
    pub total: i64,
    #[specta(type = u32)]
    pub offset: i64,
    pub has_more: bool,
    /// False when a >limit same-second group pushed the target out of the page
    /// (or it was purged); the caller must not leave a jump highlight armed.
    pub found: bool,
}

pub fn get_chat_messages<C: DbRead + ?Sized>(
    conn: &C,
    filter: &ChatMessageFilter,
) -> Result<Vec<ChatMessageRow>> {
    let (conditions, params) = build_chat_where(filter);

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    };

    let order_dir = if filter.sort_order == "asc" {
        "ASC"
    } else {
        "DESC"
    };
    let query = format!(
        "SELECT cm.id, cm.timestamp, cm.channel, cm.sender, cm.message, cm.is_system, cm.from_player \
         FROM chat_messages cm {} ORDER BY cm.timestamp {}, cm.id {} LIMIT {} OFFSET {}",
        where_clause, order_dir, order_dir, filter.limit, filter.offset
    );

    let params_refs: Vec<&dyn rusqlite::ToSql> = params.iter().map(|p| p.as_ref()).collect();

    let mut stmt = conn.prepare(&query)?;
    let rows = stmt.query_map(params_refs.as_slice(), |row| {
        Ok(ChatMessageRow {
            id: row.get(0)?,
            timestamp: row.get(1)?,
            channel: row.get(2)?,
            sender: row.get(3)?,
            message: row.get(4)?,
            is_system: row.get(5)?,
            from_player: row.get(6)?,
            item_links: Vec::new(),
        })
    })?;

    let mut messages = Vec::new();
    for row in rows {
        let mut msg = row?;
        msg.item_links = get_item_links_for_message(conn, msg.id)?;
        messages.push(msg);
    }

    Ok(messages)
}

/// Count chat messages matching the same filter semantics as `get_chat_messages`
/// (shared WHERE builder, including the FTS MATCH path).
pub fn count_chat_messages<C: DbRead + ?Sized>(
    conn: &C,
    filter: &ChatMessageFilter,
) -> Result<i64> {
    let (conditions, params) = build_chat_where(filter);

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    };

    let query = format!("SELECT COUNT(*) FROM chat_messages cm{}", where_clause);

    let params_refs: Vec<&dyn rusqlite::ToSql> = params.iter().map(|p| p.as_ref()).collect();

    let mut stmt = conn.prepare(&query)?;
    let count: i64 = stmt.query_row(params_refs.as_slice(), |row| row.get(0))?;
    Ok(count)
}

/// Rows plus the total and exhaustion flag from ONE read snapshot: a deferred
/// read transaction spans COUNT and the page SELECT, so a WAL writer that does
/// not emit an insert event cannot land between the two statements.
pub fn get_chat_page<C: DbRead + ?Sized>(conn: &C, filter: &ChatMessageFilter) -> Result<ChatPage> {
    get_chat_page_snapshot(conn, filter, || {})
}

/// Same as `get_chat_page`, with a hook between COUNT and SELECT for the
/// snapshot test (a concurrent write there must not change either result).
fn get_chat_page_snapshot<C: DbRead + ?Sized>(
    conn: &C,
    filter: &ChatMessageFilter,
    between: impl FnOnce(),
) -> Result<ChatPage> {
    let tx = conn.transaction()?;
    let total = count_chat_messages(&*tx, filter)?;
    between();
    let rows = get_chat_messages(&*tx, filter)?;
    // Read-only: dropping the transaction rolls it back; there is nothing to
    // commit, and no write lock is ever taken.
    drop(tx);
    let has_more = filter.offset.saturating_add(rows.len() as i64) < total;
    Ok(ChatPage {
        rows,
        total,
        has_more,
    })
}

/// Centre a day-log window on `target_id` within `filter` using one snapshot.
pub fn get_chat_seek_window<C: DbRead + ?Sized>(
    conn: &C,
    filter: &ChatMessageFilter,
    timestamp: &str,
    target_id: i64,
) -> Result<ChatSeekWindow> {
    let tx = conn.transaction()?;
    let total = count_chat_messages(&*tx, filter)?;
    let up_to = count_chat_messages(
        &*tx,
        &ChatMessageFilter {
            end_time: Some(timestamp.to_string()),
            ..filter.clone()
        },
    )?;
    let group = count_chat_messages(
        &*tx,
        &ChatMessageFilter {
            start_time: Some(timestamp.to_string()),
            end_time: Some(timestamp.to_string()),
            ..filter.clone()
        },
    )?;

    // A run larger than the page cannot all fit; centre on the capped span and
    // report `found` so the caller can drop an unshowable highlight token.
    let limit = filter.limit.max(1);
    let run_span = group.clamp(1, limit);
    let run_start = if filter.sort_order == "asc" {
        up_to.saturating_sub(group)
    } else {
        total.saturating_sub(up_to)
    };
    let start = (run_start - (limit - run_span) / 2).clamp(0, (total - limit).max(0));
    let rows = get_chat_messages(
        &*tx,
        &ChatMessageFilter {
            offset: start,
            ..filter.clone()
        },
    )?;
    let found = rows.iter().any(|row| row.id == target_id);
    let has_more = start.saturating_add(rows.len() as i64) < total;
    Ok(ChatSeekWindow {
        rows,
        total,
        offset: start,
        has_more,
        found,
    })
}

/// Escape LIKE metacharacters so a token matches literally. Used with
/// `ESCAPE '\'` in the LIKE fallback path.
fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Shared WHERE builder for chat message queries: conditions + bound params,
/// with the FTS MATCH condition already slotted in. Used by the row query and
/// the count query so both always agree on filter semantics.
fn build_chat_where(filter: &ChatMessageFilter) -> (Vec<String>, Vec<Box<dyn rusqlite::ToSql>>) {
    let mut conditions: Vec<String> = Vec::new();
    let mut params: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    let mut param_idx = 1;

    // Tell partner filter: automatically sets channel to Tell and sender to partner
    if let Some(partner) = &filter.tell_partner {
        conditions.push(format!("cm.channel = ?{}", param_idx));
        params.push(Box::new("Tell".to_string()));
        param_idx += 1;

        conditions.push(format!("cm.sender = ?{}", param_idx));
        params.push(Box::new(partner.clone()));
        param_idx += 1;
    } else {
        if let Some(channel) = &filter.channel {
            conditions.push(format!("cm.channel = ?{} COLLATE NOCASE", param_idx));
            params.push(Box::new(channel.clone()));
            param_idx += 1;
        }

        if let Some(sender) = &filter.sender {
            conditions.push(format!("cm.sender = ?{} COLLATE NOCASE", param_idx));
            params.push(Box::new(sender.clone()));
            param_idx += 1;
        }
    }

    // Raw `JSON:<Type>` lines live in their own tab. `Search` sets no scope
    // and keeps them; every other view excludes them; the JSON tab takes
    // only them. Static patterns: no params, prepare-gate safe.
    match filter.json_scope {
        Some(JsonScope::Only) => conditions.push("cm.channel LIKE 'JSON:%'".to_string()),
        Some(JsonScope::Exclude) => {
            conditions.push("(cm.channel IS NULL OR cm.channel NOT LIKE 'JSON:%')".to_string())
        }
        None => {}
    }
    if let Some(start_time) = &filter.start_time {
        conditions.push(format!("cm.timestamp >= ?{}", param_idx));
        params.push(Box::new(start_time.clone()));
        param_idx += 1;
    }

    if let Some(end_time) = &filter.end_time {
        conditions.push(format!("cm.timestamp <= ?{}", param_idx));
        params.push(Box::new(end_time.clone()));
        param_idx += 1;
    }

    if let Some(has_links) = filter.has_item_links {
        if has_links {
            conditions.push(
                "EXISTS (SELECT 1 FROM chat_item_links cil WHERE cil.message_id = cm.id)"
                    .to_string(),
            );
        } else {
            conditions.push(
                "NOT EXISTS (SELECT 1 FROM chat_item_links cil WHERE cil.message_id = cm.id)"
                    .to_string(),
            );
        }
    }

    if let Some(item_name) = &filter.item_name {
        conditions.push(format!(
            "EXISTS (SELECT 1 FROM chat_item_links cil WHERE cil.message_id = cm.id AND cil.item_name LIKE ?{} ESCAPE '\\')",
            param_idx
        ));
        params.push(Box::new(format!("%{}%", escape_like(item_name))));
        param_idx += 1;
    }

    // Text search: FTS5 index when the query parses as plain words/phrases,
    // LIKE fallback when it contains FTS syntax the user is experimenting with.
    let mut fts_sql: Option<(String, String)> = None; // (sql, match_param)
    if let Some(search_text) = &filter.search_text {
        let text = search_text.trim();
        if !text.is_empty() {
            match build_fts_match_expr(text) {
                Some(match_expr) => {
                    fts_sql = Some((
                        "cm.id IN (SELECT rowid FROM chat_messages_fts WHERE chat_messages_fts MATCH ?{IDX})"
                            .to_string(),
                        match_expr,
                    ));
                }
                None => {
                    // LIKE-per-word fallback. `"` is dropped (a punctuation-only
                    // phrase like `"!!!"` must match the raw `!!!`); `%`/`_` are
                    // ESCAPED, not dropped, so a search of `%` matches a literal
                    // percent sign instead of silently pushing no condition at all.
                    let mut pushed = false;
                    for word in text.split_whitespace() {
                        let clean: String = word.chars().filter(|c| *c != '"').collect();
                        if clean.is_empty() {
                            continue;
                        }
                        conditions.push(format!("cm.message LIKE ?{} ESCAPE '\\'", param_idx));
                        params.push(Box::new(format!("%{}%", escape_like(&clean))));
                        param_idx += 1;
                        pushed = true;
                    }
                    if !pushed {
                        // Every token was quotes/whitespace only: match the raw
                        // text literally so the fallback can never degrade to
                        // "no filter".
                        conditions.push(format!("cm.message LIKE ?{} ESCAPE '\\'", param_idx));
                        params.push(Box::new(format!("%{}%", escape_like(text))));
                        param_idx += 1;
                    }
                }
            }
        }
    }

    // Slot the FTS MATCH condition into the AND chain at the next free parameter slot
    if let Some((sql, match_param)) = &fts_sql {
        let sql = sql.replace("{IDX}", &param_idx.to_string());
        params.push(Box::new(match_param.clone()));
        conditions.push(sql);
    }

    (conditions, params)
}

/// Get item links for a specific message
fn get_item_links_for_message<C: DbRead + ?Sized>(
    conn: &C,
    message_id: i64,
) -> Result<Vec<ChatItemLinkRow>> {
    let mut stmt = conn.prepare(
        "SELECT raw_text, item_name, item_id
         FROM chat_item_links
         WHERE message_id = ?1
         ORDER BY id",
    )?;

    let rows = stmt.query_map([message_id], |row| {
        Ok(ChatItemLinkRow {
            raw_text: row.get(0)?,
            item_name: row.get(1)?,
            item_id: row.get(2)?,
        })
    })?;

    let mut links = Vec::new();
    for row in rows {
        links.push(row?);
    }

    Ok(links)
}

/// Build an FTS5 MATCH expression from a user search string.
///
/// Plain words become quoted tokens joined implicitly with AND. Phrases in
/// double quotes become quoted FTS phrases. A trailing `*` becomes a prefix
/// query (`"gorg"*`). Tokens containing FTS syntax (parens, column filters,
/// `NEAR`, stray operators) are rejected with `None` so the caller can fall
/// back to LIKE substring matching instead of surfacing an FTS error.
pub fn build_fts_match_expr(search_text: &str) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut chars = search_text.chars().peekable();

    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        if c == '"' {
            // Quoted phrase: consume up to the closing quote
            chars.next();
            let mut phrase = String::new();
            let mut closed = false;
            for ch in chars.by_ref() {
                if ch == '"' {
                    closed = true;
                    break;
                }
                phrase.push(ch);
            }
            let phrase = phrase.trim();
            if !phrase.is_empty() {
                // unicode61 tokenizes punctuation-only content to ZERO terms,
                // so MATCH '"!!!"' is silently vacuous in an FTS5 ANDed chain
                // (matches nothing, even in rows containing `spam!!!`). Treat
                // such a phrase as malformed and let the caller fall back to
                // LIKE substring matching, which does find `spam!!!`.
                if !phrase.chars().any(|c| c.is_alphanumeric()) {
                    return None;
                }
                parts.push(format!("\"{}\"", phrase.replace('"', "")));
            }
            if !closed {
                // Unterminated quote: treat the whole query as FTS-malformed
                return None;
            }
        } else {
            // Bare word: consume until whitespace. Only a single trailing `*`
            // forms a prefix; a star anywhere else (leading, internal,
            // repeated) is unsupported syntax — bail out so the query takes
            // the LIKE fallback instead of silently matching something else
            // (e.g. `go*rg` must not become `"gorg"*`).
            let mut word = String::new();
            let mut saw_star = false;
            let mut star_ended_word = false;
            for ch in chars.by_ref() {
                if ch.is_whitespace() {
                    break;
                }
                if ch == '"' {
                    // Quote in the middle of a word: FTS syntax, bail out
                    return None;
                }
                if ch == '*' {
                    if saw_star {
                        // Repeated star (`gorg**`): unsupported
                        return None;
                    }
                    saw_star = true;
                    star_ended_word = true;
                    continue;
                }
                if saw_star {
                    // Star in the middle (`go*rg`): unsupported
                    return None;
                }
                star_ended_word = false;
                if "()^:,+-".contains(ch) {
                    // FTS operators / column filters: not plain words
                    return None;
                }
                word.push(ch);
            }
            let word = word.trim();
            if word.is_empty() {
                if saw_star {
                    return None; // bare `*` is an FTS syntax error
                }
                continue;
            }
            // Same zero-token hazard as the phrase branch: a word like `...`
            // (checked BEFORE the star classification, so `...*` also bails)
            // tokenizes to nothing and its MATCH clause is silently vacuous.
            if !word.chars().any(|c| c.is_alphanumeric()) {
                return None;
            }
            if saw_star && star_ended_word {
                parts.push(format!("\"{}\"*", word));
            } else {
                parts.push(format!("\"{}\"", word));
            }
        }
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

/// Days that contain chat messages, newest first.
///
/// Stored timestamps are UTC; `offset_seconds` is the viewer's display
/// timezone offset (seconds east of UTC) so the bucketing matches the clock
/// times the UI renders. Without it a non-UTC viewer's day list disagrees
/// with the displayed times near midnight (the day's window shows the
/// previous/next day's timestamps).
///
/// `json_scope` narrows the counts to the tab asking: the JSON tab counts
/// only raw `JSON:<Type>` lines, every other tab excludes them, and `None`
/// (Search) counts everything — so a day with no rows in the current tab
/// never appears in its picker. Same static patterns as `build_chat_where`:
/// no params, prepare-gate safe.
pub fn get_chat_days<C: DbRead + ?Sized>(
    conn: &C,
    offset_seconds: i64,
    json_scope: Option<JsonScope>,
) -> Result<Vec<ChatDayRow>> {
    let where_clause = match json_scope {
        Some(JsonScope::Only) => " WHERE channel LIKE 'JSON:%'",
        Some(JsonScope::Exclude) => " WHERE (channel IS NULL OR channel NOT LIKE 'JSON:%')",
        None => "",
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT date(timestamp, printf('%d seconds', ?1)) AS day, COUNT(*) AS count
         FROM chat_messages{where_clause}
         GROUP BY day
         ORDER BY day DESC",
    ))?;

    let rows = stmt.query_map(rusqlite::params![offset_seconds], |row| {
        Ok(ChatDayRow {
            day: row.get(0)?,
            count: row.get(1)?,
        })
    })?;

    let mut days = Vec::new();
    for row in rows {
        days.push(row?);
    }

    Ok(days)
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct ChatDayRow {
    /// Day (`YYYY-MM-DD`) in the viewer's display timezone
    pub day: String,
    #[specta(type = u32)]
    pub count: i64,
}

/// Force a full rebuild of the chat FTS index (call after bulk backfills so
/// the index is guaranteed consistent even if a historical trigger was missed).
pub fn rebuild_chat_fts(conn: &WriteConn) -> Result<()> {
    conn.execute(
        "INSERT INTO chat_messages_fts(chat_messages_fts) VALUES('rebuild')",
        [],
    )?;
    Ok(())
}

/// Get unique channels
pub fn get_channels<C: DbRead + ?Sized>(conn: &C) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT channel FROM chat_messages
         WHERE channel IS NOT NULL
         ORDER BY channel",
    )?;

    let rows = stmt.query_map([], |row| row.get(0))?;

    let mut channels = Vec::new();
    for row in rows {
        channels.push(row?);
    }

    Ok(channels)
}

/// Get message count by channel
pub fn get_channel_stats<C: DbRead + ?Sized>(conn: &C) -> Result<Vec<(String, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT channel, COUNT(*) as count
         FROM chat_messages
         WHERE channel IS NOT NULL AND channel NOT LIKE 'JSON:%'
         GROUP BY channel
         ORDER BY count DESC",
    )?;

    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;

    let mut stats = Vec::new();
    for row in rows {
        stats.push(row?);
    }

    Ok(stats)
}

/// Get overall chat statistics
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct ChatStats {
    #[specta(type = u32)]
    pub total_messages: i64,
    #[specta(type = u32)]
    pub channel_count: i64,
    pub oldest_message: String,
    pub newest_message: String,
    #[specta(type = u32)]
    pub database_size_bytes: i64,
    #[specta(type = u32)]
    pub messages_size_bytes: i64,
    #[specta(type = u32)]
    pub item_links_count: i64,
}

pub fn get_chat_stats<C: DbRead + ?Sized>(conn: &C) -> Result<ChatStats> {
    let total_messages: i64 = conn
        .query_row("SELECT COUNT(*) FROM chat_messages", [], |row| row.get(0))
        .unwrap_or(0);

    let channel_count: i64 = conn
        .query_row(
            "SELECT COUNT(DISTINCT channel) FROM chat_messages WHERE channel IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);

    let oldest_message: String = conn
        .query_row(
            "SELECT timestamp FROM chat_messages ORDER BY timestamp ASC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| "N/A".to_string());

    let newest_message: String = conn
        .query_row(
            "SELECT timestamp FROM chat_messages ORDER BY timestamp DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| "N/A".to_string());

    let item_links_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM chat_item_links", [], |row| row.get(0))
        .unwrap_or(0);

    // Sum the size of chat-related tables and indexes only
    let messages_size_bytes: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(pgsize), 0) FROM dbstat WHERE name LIKE 'chat_%'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);

    let database_size_bytes: i64 = conn
        .query_row(
            "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);

    Ok(ChatStats {
        total_messages,
        channel_count,
        oldest_message,
        newest_message,
        database_size_bytes,
        messages_size_bytes,
        item_links_count,
    })
}

/// Get list of unique conversation partners from Tell messages
pub fn get_tell_conversations<C: DbRead + ?Sized>(conn: &C) -> Result<Vec<(String, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT sender, COUNT(*) as count
         FROM chat_messages
         WHERE channel = 'Tell' AND sender IS NOT NULL
         GROUP BY sender
         ORDER BY MAX(timestamp) DESC",
    )?;

    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;

    let mut conversations = Vec::new();
    for row in rows {
        conversations.push(row?);
    }

    Ok(conversations)
}

/// Query chat messages that match a watch rule's conditions.
///
/// Builds a SQL query from the rule's conditions:
/// - ContainsText: matches message body OR item link names (case-insensitive)
/// - ContainsItemLink: matches item link names only
/// - FromSender: exact sender match (case-insensitive)
/// - Channel filter: restricts to specified channels
pub fn get_watch_rule_messages<C: DbRead + ?Sized>(
    conn: &C,
    rule: &WatchRule,
    limit: i64,
    offset: i64,
    excluded_channels: &[String],
) -> Result<Vec<ChatMessageRow>> {
    let mut conditions: Vec<String> = Vec::new();
    let mut param_values: Vec<String> = Vec::new();
    let mut param_idx = 1;

    // Exclude messages from excluded channels (they shouldn't be in the DB,
    // but may exist from before the channel was excluded)
    if !excluded_channels.is_empty() {
        let placeholders: Vec<String> = excluded_channels
            .iter()
            .map(|_| {
                let p = format!("?{}", param_idx);
                param_idx += 1;
                p
            })
            .collect();
        conditions.push(format!(
            "(cm.channel IS NULL OR cm.channel NOT IN ({}))",
            placeholders.join(", ")
        ));
        for ch in excluded_channels {
            param_values.push(ch.clone());
        }
    }

    // Channel filter
    if let Some(ref channels) = rule.channels
        && !channels.is_empty()
    {
        let placeholders: Vec<String> = channels
            .iter()
            .map(|_| {
                let p = format!("?{}", param_idx);
                param_idx += 1;
                p
            })
            .collect();
        conditions.push(format!("cm.channel IN ({})", placeholders.join(", ")));
        for ch in channels {
            param_values.push(ch.clone());
        }
    }

    // Build watch conditions
    let mut watch_conditions: Vec<String> = Vec::new();
    for condition in &rule.conditions {
        match condition {
            WatchCondition::ContainsText(text) => {
                let like_param = format!("%{}%", escape_like(text));
                // Match in message body OR in item link names
                watch_conditions.push(format!(
                    "(cm.message LIKE ?{} COLLATE NOCASE ESCAPE '\\' OR EXISTS (\
                        SELECT 1 FROM chat_item_links cil \
                        WHERE cil.message_id = cm.id AND cil.item_name LIKE ?{} COLLATE NOCASE ESCAPE '\\'\
                    ))",
                    param_idx,
                    param_idx + 1
                ));
                param_values.push(like_param.clone());
                param_values.push(like_param);
                param_idx += 2;
            }
            WatchCondition::ContainsItemLink(item_name) => {
                let like_param = format!("%{}%", escape_like(item_name));
                watch_conditions.push(format!(
                    "EXISTS (\
                        SELECT 1 FROM chat_item_links cil \
                        WHERE cil.message_id = cm.id AND cil.item_name LIKE ?{} COLLATE NOCASE ESCAPE '\\'\
                    )",
                    param_idx
                ));
                param_values.push(like_param);
                param_idx += 1;
            }
            WatchCondition::FromSender(sender) => {
                watch_conditions.push(format!("cm.sender = ?{} COLLATE NOCASE", param_idx));
                param_values.push(sender.clone());
                param_idx += 1;
            }
        }
    }

    // Watchwords is a chat view, not Search: raw JSON lines never match.
    conditions.push("(cm.channel IS NULL OR cm.channel NOT LIKE 'JSON:%')".to_string());
    // Join watch conditions with AND or OR based on match_mode
    if !watch_conditions.is_empty() {
        let joiner = match rule.match_mode {
            ConditionMatch::All => " AND ",
            ConditionMatch::Any => " OR ",
        };
        conditions.push(format!("({})", watch_conditions.join(joiner)));
    }

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    };

    let query = format!(
        "SELECT cm.id, cm.timestamp, cm.channel, cm.sender, cm.message, cm.is_system, cm.from_player \
         FROM chat_messages cm{} ORDER BY cm.timestamp DESC LIMIT {} OFFSET {}",
        where_clause, limit, offset
    );

    let mut stmt = conn.prepare(&query)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(param_values.iter()), |row| {
        Ok(ChatMessageRow {
            id: row.get(0)?,
            timestamp: row.get(1)?,
            channel: row.get(2)?,
            sender: row.get(3)?,
            message: row.get(4)?,
            is_system: row.get(5)?,
            from_player: row.get(6)?,
            item_links: Vec::new(),
        })
    })?;

    let mut messages = Vec::new();
    for row in rows {
        let mut msg = row?;
        msg.item_links = get_item_links_for_message(conn, msg.id)?;
        messages.push(msg);
    }

    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::run_migrations;
    use r2d2::Pool;
    use r2d2_sqlite::SqliteConnectionManager;

    fn setup() -> WriteConn {
        let manager = SqliteConnectionManager::memory();
        let pool = Pool::builder().build(manager).unwrap();
        let conn = pool.get().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        run_migrations(&conn, None).unwrap();
        conn
    }

    fn msg_with(
        conn: &rusqlite::Connection,
        timestamp: &str,
        channel: &str,
        sender: &str,
        message: &str,
    ) {
        conn.execute(
            "INSERT INTO chat_messages (timestamp, channel, sender, message, is_system, log_file, from_player)
             VALUES (?1, ?2, ?3, ?4, 0, 'Chat-test.log', 0)",
            rusqlite::params![timestamp, channel, sender, message],
        )
        .unwrap();
    }

    fn filter_with(search_text: Option<&str>) -> ChatMessageFilter {
        ChatMessageFilter {
            search_text: search_text.map(|s| s.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn test_get_chat_page_bounded_window() {
        let conn = setup();
        for i in 0..5 {
            msg_with(
                &conn,
                &format!("2026-01-01 00:00:0{i}"),
                "Global",
                "Alice",
                &format!("msg {i}"),
            );
        }
        let page = get_chat_page(
            &*conn,
            &ChatMessageFilter {
                limit: 2,
                offset: 1,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.total, 5);
        assert!(page.has_more);
    }

    #[test]
    fn test_get_chat_page_identity_filter_includes_legacy_null_rows() {
        let conn = setup();
        msg_with(&conn, "2026-01-01 00:00:01", "Global", "Alice", "alice");
        msg_with(&conn, "2026-01-01 00:00:02", "Global", "Bob", "bob");
        // Legacy rows predate the sender column and carry NULL.
        conn.execute(
            "INSERT INTO chat_messages (timestamp, channel, sender, message, is_system, log_file, from_player)
             VALUES ('2026-01-01 00:00:03', 'Global', NULL, 'legacy', 0, 'Chat-test.log', NULL)",
            [],
        )
        .unwrap();
        let all = get_chat_page(&*conn, &ChatMessageFilter::default()).unwrap();
        assert_eq!(all.total, 3);
        assert_eq!(all.rows.len(), 3);
        let alice = get_chat_page(
            &*conn,
            &ChatMessageFilter {
                sender: Some("Alice".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(alice.total, 1);
        assert_eq!(alice.rows[0].message, "alice");
        assert!(!alice.has_more);
    }

    #[test]
    fn test_get_chat_page_inverted_window() {
        let conn = setup();
        msg_with(&conn, "2026-01-01 00:00:01", "Global", "Alice", "one");
        msg_with(&conn, "2026-01-01 00:00:02", "Global", "Alice", "two");
        let page = get_chat_page(
            &*conn,
            &ChatMessageFilter {
                offset: 10,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(page.rows.is_empty());
        assert_eq!(page.total, 2);
        assert!(!page.has_more);
    }

    #[test]
    fn test_get_chat_page_empty_result() {
        let conn = setup();
        let page = get_chat_page(&*conn, &ChatMessageFilter::default()).unwrap();
        assert!(page.rows.is_empty());
        assert_eq!(page.total, 0);
        assert!(!page.has_more);
    }

    #[test]
    fn test_get_chat_page_has_more_false_at_exact_boundary() {
        let conn = setup();
        for i in 0..4 {
            msg_with(
                &conn,
                &format!("2026-01-01 00:00:0{i}"),
                "Global",
                "Alice",
                &format!("msg {i}"),
            );
        }
        let page = get_chat_page(
            &*conn,
            &ChatMessageFilter {
                limit: 4,
                offset: 0,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(page.rows.len(), 4);
        assert_eq!(page.total, 4);
        assert!(!page.has_more);
    }

    #[test]
    fn test_get_chat_page_serializes_camel_case_field_names() {
        // The TS mirror reads page.hasMore; a snake_case wire field would be
        // undefined at runtime while both the direct-struct tests and the
        // hand-written type still pass. Pin the actual serialized JSON keys.
        let conn = setup();
        msg_with(&conn, "2026-01-01 00:00:01", "Global", "Alice", "one");
        let page = get_chat_page(&*conn, &ChatMessageFilter::default()).unwrap();
        let json = serde_json::to_value(&page).unwrap();
        assert!(json.get("rows").is_some());
        assert_eq!(json.get("total").and_then(|v| v.as_i64()), Some(1));
        assert_eq!(json.get("hasMore").and_then(|v| v.as_bool()), Some(false));
        assert!(json.get("has_more").is_none());
    }

    #[test]
    fn test_get_chat_page_snapshot_ignores_concurrent_write() {
        // A WAL writer (scan/purge emits no insert event) commits between COUNT
        // and SELECT. The transaction must keep both statements on one snapshot.
        let path = std::env::temp_dir().join(format!(
            "glogger-chat-page-snapshot-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let reader = rusqlite::Connection::open(&path).unwrap();
        reader.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        run_migrations(&reader, None).unwrap();
        reader.execute(
            "INSERT INTO chat_messages (timestamp, channel, sender, message, is_system, log_file, from_player)
             VALUES ('2026-01-01 00:00:01', 'Global', 'Alice', 'before', 0, 'Chat-test.log', 0)",
            [],
        )
        .unwrap();
        let writer = rusqlite::Connection::open(&path).unwrap();
        let page = get_chat_page_snapshot(&reader, &ChatMessageFilter::default(), || {
            writer
                .execute(
                    "INSERT INTO chat_messages (timestamp, channel, sender, message, is_system, log_file, from_player)
                     VALUES ('2026-01-01 00:00:02', 'Global', 'Alice', 'after', 0, 'Chat-test.log', 0)",
                    [],
                )
                .unwrap();
        })
        .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0].message, "before");
        assert!(!page.has_more);
        drop(writer);
        drop(reader);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn test_get_chat_seek_window_centres_on_target() {
        let conn = setup();
        for i in 0..7 {
            msg_with(
                &conn,
                &format!("2026-01-01 00:00:0{i}"),
                "Global",
                "Alice",
                &format!("msg {i}"),
            );
        }
        let target = get_chat_messages(
            &*conn,
            &ChatMessageFilter {
                offset: 3,
                limit: 1,
                ..Default::default()
            },
        )
        .unwrap()[0]
            .id;
        let window = get_chat_seek_window(
            &*conn,
            &ChatMessageFilter {
                limit: 5,
                ..Default::default()
            },
            "2026-01-01 00:00:03",
            target,
        )
        .unwrap();
        assert!(window.found);
        assert_eq!(window.total, 7);
        assert!(window.offset <= 3);
        assert!(window.rows.iter().any(|row| row.id == target));
    }

    #[test]
    fn test_get_chat_seek_window_reports_unshowable_target() {
        let conn = setup();
        let mut ids = Vec::new();
        for i in 0..5 {
            msg_with(
                &conn,
                "2026-01-01 00:00:01",
                "Global",
                "Alice",
                &format!("same-second {i}"),
            );
            ids.push(conn.last_insert_rowid());
        }
        let window = get_chat_seek_window(
            &*conn,
            &ChatMessageFilter {
                limit: 2,
                ..Default::default()
            },
            "2026-01-01 00:00:01",
            ids[0],
        )
        .unwrap();
        assert!(!window.found);
        assert!(window.rows.len() <= 2);
    }

    #[test]
    fn test_get_chat_seek_window_serializes_camel_case_field_names() {
        // The TS mirror reads hasMore; a snake_case wire field would be
        // undefined while the direct-struct tests and specta types pass.
        let conn = setup();
        msg_with(&conn, "2026-01-01 00:00:01", "Global", "Alice", "one");
        let id = conn.last_insert_rowid();
        let window = get_chat_seek_window(
            &*conn,
            &ChatMessageFilter::default(),
            "2026-01-01 00:00:01",
            id,
        )
        .unwrap();
        let json = serde_json::to_value(&window).unwrap();
        assert!(json.get("rows").is_some());
        assert!(json.get("total").is_some());
        assert!(json.get("offset").is_some());
        assert!(json.get("hasMore").is_some());
        assert_eq!(json.get("found").and_then(|v| v.as_bool()), Some(true));
        assert!(json.get("has_more").is_none());
    }

    #[test]
    fn test_build_fts_match_expr_plain_words() {
        let expr = build_fts_match_expr("hello world").unwrap();
        assert_eq!(expr, r#""hello" "world""#);
    }

    #[test]
    fn test_build_fts_match_expr_phrase() {
        let expr = build_fts_match_expr("say \"exact phrase\" now").unwrap();
        assert_eq!(expr, r#""say" "exact phrase" "now""#);
    }

    #[test]
    fn test_build_fts_match_expr_prefix() {
        let expr = build_fts_match_expr("gorg*").unwrap();
        assert_eq!(expr, r#""gorg"*"#);
        // Multi-word with a trailing prefix on the last word
        let expr = build_fts_match_expr("gorgon ore*").unwrap();
        assert_eq!(expr, r#""gorgon" "ore"*"#);
    }

    #[test]
    fn test_build_fts_match_expr_rejects_misplaced_wildcards() {
        // Only a single TRAILING `*` is a prefix. Leading/internal/repeated
        // stars are unsupported syntax — None ⇒ LIKE fallback, so `go*rg`
        // never silently becomes `"gorg"*`.
        assert!(build_fts_match_expr("go*rg").is_none());
        assert!(build_fts_match_expr("*gorg").is_none());
        assert!(build_fts_match_expr("gorg**").is_none());
        assert!(build_fts_match_expr("g*o*r*g").is_none());
        // A valid prefix next to a bad token rejects the whole query too.
        assert!(build_fts_match_expr("gorg* go*rg").is_none());
    }

    #[test]
    fn test_build_fts_match_expr_rejects_punctuation_only_terms() {
        // unicode61 tokenizes punctuation-only content to ZERO terms, so
        // MATCH '"!!!"' would be silently vacuous in an FTS5 ANDed chain
        // (matches nothing even in rows containing `spam!!!`). Any term with
        // no alphanumeric character marks the WHOLE query malformed → None
        // ⇒ LIKE fallback, which does find `spam!!!`.
        assert!(build_fts_match_expr("!!!").is_none());
        assert!(build_fts_match_expr("...").is_none());
        assert!(build_fts_match_expr("...*").is_none()); // punctuation stem + prefix star
        assert!(build_fts_match_expr("\"???\"").is_none());
        // Whole-query bail: a valid word next to a punctuation-only one.
        assert!(build_fts_match_expr("hello !!!").is_none());
        // Terms CONTAINING alphanumerics stay valid despite punctuation.
        let expr = build_fts_match_expr("\"spam!!!\"").unwrap();
        assert_eq!(expr, r#""spam!!!""#);
        let expr = build_fts_match_expr("100%").unwrap();
        assert_eq!(expr, r#""100%""#);
    }

    #[test]
    fn test_build_fts_match_expr_rejects_fts_syntax() {
        assert!(build_fts_match_expr("NEAR(a b, 5)").is_none());
        assert!(build_fts_match_expr("message:hello").is_none());
        assert!(build_fts_match_expr("(a OR b)").is_none());
        assert!(build_fts_match_expr("a \"unclosed").is_none());
        assert!(build_fts_match_expr("*").is_none());
    }

    #[test]
    fn test_build_fts_match_expr_edge_cases() {
        assert!(build_fts_match_expr("").is_none());
        assert!(build_fts_match_expr("   ").is_none());
        // Unclosed quote: FTS-malformed → None → LIKE fallback
        assert!(build_fts_match_expr("hello \"unclosed").is_none());
    }

    #[test]
    fn test_fts_search_finds_words_case_insensitively() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "Hello Gorgon fans",
        );
        msg_with(
            &conn,
            "2026-07-01 10:01:00",
            "General",
            "Bob",
            "nothing to see here",
        );
        msg_with(
            &conn,
            "2026-07-02 10:00:00",
            "Trade",
            "Cara",
            "GORGON rises again",
        );

        let messages = get_chat_messages(&*conn, &filter_with(Some("gorgon"))).unwrap();
        assert_eq!(messages.len(), 2);
    }

    #[test]
    fn test_fts_search_multiple_words_are_anded() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "hello world",
        );
        msg_with(
            &conn,
            "2026-07-01 10:01:00",
            "General",
            "Bob",
            "hello there",
        );

        let messages = get_chat_messages(&*conn, &filter_with(Some("hello world"))).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].message, "hello world");
    }

    #[test]
    fn test_fts_search_phrase_requires_adjacency() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "world hello",
        );
        msg_with(
            &conn,
            "2026-07-01 10:01:00",
            "General",
            "Bob",
            "hello world",
        );

        let messages = get_chat_messages(&*conn, &filter_with(Some("\"hello world\""))).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender.as_deref().unwrap(), "Bob");
    }

    #[test]
    fn test_fts_prefix_query() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "gorgonite says hi",
        );
        msg_with(
            &conn,
            "2026-07-01 10:01:00",
            "General",
            "Bob",
            "no match here",
        );

        let messages = get_chat_messages(&*conn, &filter_with(Some("gorg*"))).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender.as_deref().unwrap(), "Alice");
    }

    #[test]
    fn test_like_fallback_on_fts_syntax() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "message:hello friends",
        );
        msg_with(
            &conn,
            "2026-07-01 10:01:00",
            "General",
            "Bob",
            "hello again",
        );

        // `message:hello` would be a column filter in FTS; falls back to LIKE substring
        let messages = get_chat_messages(&*conn, &filter_with(Some("message:hello"))).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender.as_deref().unwrap(), "Alice");
    }

    #[test]
    fn test_fts_combined_with_channel_filter() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "gorgon for sale",
        );
        msg_with(
            &conn,
            "2026-07-01 10:01:00",
            "Trade",
            "Bob",
            "gorgon for sale",
        );

        let filter = ChatMessageFilter {
            channel: Some("Trade".to_string()),
            ..filter_with(Some("gorgon"))
        };
        let messages = get_chat_messages(&*conn, &filter).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].channel.as_deref().unwrap(), "Trade");
    }

    #[test]
    fn json_scope_only_and_exclude() {
        let conn = setup();
        msg_with(&conn, "2026-11-19 21:48:19", "JSON:Tip", "", "raw tip body");
        msg_with(&conn, "2026-11-19 21:48:20", "Guild", "Truffle", "hello");
        msg_with(&conn, "2026-11-19 21:48:21", "", "Pip", "no channel");
        conn.execute(
            "INSERT INTO chat_messages (timestamp, channel, sender, message, is_system, log_file, from_player)
             VALUES ('2026-11-19 21:48:22', NULL, 'Sys', 'null channel', 0, 'Chat-test.log', 0)",
            [],
        )
        .unwrap();

        let only = ChatMessageFilter {
            json_scope: Some(JsonScope::Only),
            ..Default::default()
        };
        let rows = get_chat_messages(&*conn, &only).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].channel.as_deref(), Some("JSON:Tip"));

        let exclude = ChatMessageFilter {
            json_scope: Some(JsonScope::Exclude),
            ..Default::default()
        };
        let rows = get_chat_messages(&*conn, &exclude).unwrap();
        // NULL and empty channels survive the exclusion: only JSON: goes.
        assert_eq!(rows.len(), 3);
        assert!(
            rows.iter()
                .all(|r| r.channel.as_deref() != Some("JSON:Tip"))
        );

        let rows = get_chat_messages(&*conn, &ChatMessageFilter::default()).unwrap();
        assert_eq!(rows.len(), 4);
    }

    #[test]
    fn channel_stats_skip_json_channels() {
        let conn = setup();
        msg_with(&conn, "2026-11-19 21:48:19", "JSON:Tip", "", "raw tip body");
        msg_with(&conn, "2026-11-19 21:48:20", "Guild", "Truffle", "hello");

        let stats = get_channel_stats(&*conn).unwrap();
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].0, "Guild");
    }

    #[test]
    fn test_fts_combined_with_time_range() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "gorgon early",
        );
        msg_with(
            &conn,
            "2026-07-05 10:00:00",
            "General",
            "Bob",
            "gorgon late",
        );

        let filter = ChatMessageFilter {
            start_time: Some("2026-07-03".to_string()),
            ..filter_with(Some("gorgon"))
        };
        let messages = get_chat_messages(&*conn, &filter).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender.as_deref().unwrap(), "Bob");
    }

    #[test]
    fn test_fts_searches_sender_column_via_query() {
        // FTS indexes message+sender; a plain word may match the sender only
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Zaxxas",
            "selling ores",
        );

        let messages = get_chat_messages(&*conn, &filter_with(Some("zaxxas"))).unwrap();
        assert_eq!(messages.len(), 1);
    }

    #[test]
    fn test_fts_syntax_like_fallback_matches_nothing_safely() {
        // Hyphen-prefixed token is FTS column-op shape → LIKE fallback; no SQL error
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "plain message",
        );
        msg_with(
            &conn,
            "2026-07-01 10:01:00",
            "General",
            "Bob",
            "plain message",
        );

        let filter = ChatMessageFilter {
            search_text: Some("-message".to_string()),
            ..Default::default()
        };
        let messages = get_chat_messages(&*conn, &filter).unwrap();
        assert_eq!(messages.len(), 0);
    }

    #[test]
    fn test_fts_parens_like_fallback_matches_raw_text() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "counting (one) two",
        );
        msg_with(
            &conn,
            "2026-07-01 10:01:00",
            "General",
            "Bob",
            "counting three four",
        );

        // Parens are FTS syntax → LIKE fallback over the raw text
        let messages = get_chat_messages(&*conn, &filter_with(Some("(one)"))).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender.as_deref().unwrap(), "Alice");
    }

    #[test]
    fn test_fts_punct_only_phrase_like_fallback_finds_raw_text() {
        // unicode61 tokenizes punctuation-only content to ZERO terms, so
        // MATCH '"!!!"' is silently vacuous in an ANDed chain. The whole
        // query is rejected → LIKE fallback. The fallback strips quotes so
        // the raw substring `!!!` is what matches the row's `spam!!!`.
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "great spam!!! truly",
        );
        msg_with(
            &conn,
            "2026-07-01 10:01:00",
            "General",
            "Bob",
            "nothing here",
        );

        let messages = get_chat_messages(&*conn, &filter_with(Some("\"!!!\""))).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender.as_deref().unwrap(), "Alice");

        // Bare punctuation word takes the same path.
        let messages = get_chat_messages(&*conn, &filter_with(Some("!!!"))).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender.as_deref().unwrap(), "Alice");
    }

    #[test]
    fn test_like_fallback_punctuation_only_never_returns_everything() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "50% off ore",
        );
        msg_with(
            &conn,
            "2026-07-01 10:01:00",
            "General",
            "Bob",
            "no discount",
        );

        let messages = get_chat_messages(&*conn, &filter_with(Some("%"))).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender.as_deref().unwrap(), "Alice");
    }

    #[test]
    fn test_fts_search_sort_order_respected() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 10:00:00",
            "General",
            "Alice",
            "gorgon one",
        );
        msg_with(&conn, "2026-07-01 10:01:00", "General", "Bob", "gorgon two");
        msg_with(
            &conn,
            "2026-07-01 10:02:00",
            "General",
            "Cara",
            "gorgon three",
        );

        let filter = ChatMessageFilter {
            sort_order: "asc".to_string(),
            ..filter_with(Some("gorgon"))
        };
        let messages = get_chat_messages(&*conn, &filter).unwrap();
        assert_eq!(messages[0].message, "gorgon one");
        assert_eq!(messages[2].message, "gorgon three");
    }

    #[test]
    fn test_fts_search_respects_limit_offset() {
        let conn = setup();
        for i in 0..5 {
            msg_with(
                &conn,
                &format!("2026-07-01 10:0{}:00", i),
                "General",
                "A",
                "gorgon spam",
            );
        }
        let filter = ChatMessageFilter {
            limit: 2,
            offset: 1,
            ..filter_with(Some("gorgon"))
        };
        let messages = get_chat_messages(&*conn, &filter).unwrap();
        assert_eq!(messages.len(), 2);
        // desc order: newest first; offset skips the newest
        assert_eq!(messages[0].timestamp, "2026-07-01 10:03:00");
    }

    #[test]
    fn test_get_chat_days() {
        let conn = setup();
        msg_with(&conn, "2026-07-01 10:00:00", "General", "A", "one");
        msg_with(&conn, "2026-07-01 15:30:00", "General", "B", "two");
        msg_with(&conn, "2026-07-03 09:00:00", "General", "C", "three");

        let days = get_chat_days(&*conn, 0, None).unwrap();
        assert_eq!(days.len(), 2);
        assert_eq!(days[0].day, "2026-07-03");
        assert_eq!(days[0].count, 1);
        assert_eq!(days[1].day, "2026-07-01");
        assert_eq!(days[1].count, 2);
    }

    #[test]
    fn test_get_chat_days_buckets_in_display_timezone() {
        let conn = setup();
        msg_with(&conn, "2026-07-01 00:30:00", "General", "A", "late night");
        msg_with(&conn, "2026-07-01 12:00:00", "General", "B", "midday");

        let utc = get_chat_days(&*conn, 0, None).unwrap();
        assert_eq!(utc.len(), 1);
        assert_eq!(utc[0].day, "2026-07-01");
        assert_eq!(utc[0].count, 2);

        // UTC-7 viewer: 00:30Z renders as 2026-06-30 17:30, a day of its own
        let west = get_chat_days(&*conn, -7 * 3600, None).unwrap();
        assert_eq!(west.len(), 2);
        assert_eq!(west[0].day, "2026-07-01");
        assert_eq!(west[0].count, 1);
        assert_eq!(west[1].day, "2026-06-30");
        assert_eq!(west[1].count, 1);

        // UTC+2 viewer: 00:30Z is 02:30 the same day — bucketing matches UTC
        let east = get_chat_days(&*conn, 2 * 3600, None).unwrap();
        assert_eq!(east.len(), 1);
        assert_eq!(east[0].day, "2026-07-01");
        assert_eq!(east[0].count, 2);
    }

    #[test]
    fn test_get_chat_days_respects_json_scope() {
        let conn = setup();
        msg_with(&conn, "2026-07-01 10:00:00", "General", "A", "one");
        msg_with(&conn, "2026-07-01 11:00:00", "JSON:Book", "B", "raw");
        msg_with(&conn, "2026-07-02 10:00:00", "JSON:Book", "C", "raw two");

        let only = get_chat_days(&*conn, 0, Some(JsonScope::Only)).unwrap();
        assert_eq!(only.len(), 2);
        assert_eq!(only[0].day, "2026-07-02");
        assert_eq!(only[0].count, 1);
        assert_eq!(only[1].day, "2026-07-01");
        assert_eq!(only[1].count, 1);

        let excluded = get_chat_days(&*conn, 0, Some(JsonScope::Exclude)).unwrap();
        assert_eq!(excluded.len(), 1);
        assert_eq!(excluded[0].day, "2026-07-01");
        assert_eq!(excluded[0].count, 1);

        let all = get_chat_days(&*conn, 0, None).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].count, 1);
        assert_eq!(all[1].count, 2);
    }

    #[test]
    fn test_get_chat_messages_day_window_excludes_adjacent_days() {
        let conn = setup();
        // Day before, day of, day after (same channel throughout)
        msg_with(&conn, "2026-06-30 22:00:00", "General", "A", "before day");
        msg_with(&conn, "2026-07-01 09:00:00", "General", "B", "morning");
        msg_with(&conn, "2026-07-01 18:00:00", "General", "C", "evening");
        msg_with(&conn, "2026-07-02 09:00:00", "General", "D", "next day");

        // The window a chat day pick opens: that day's bounds only.
        let day_bounds = |sort: &str| ChatMessageFilter {
            start_time: Some("2026-07-01 00:00:00".to_string()),
            end_time: Some("2026-07-01 23:59:59".to_string()),
            sort_order: sort.to_string(),
            ..Default::default()
        };

        let desc = get_chat_messages(&*conn, &day_bounds("desc")).unwrap();
        assert_eq!(desc.len(), 2, "adjacent days never leak into the window");
        assert_eq!(desc[0].sender.as_deref().unwrap(), "C");
        assert_eq!(desc[1].sender.as_deref().unwrap(), "B");

        let asc = get_chat_messages(&*conn, &day_bounds("asc")).unwrap();
        assert_eq!(asc[0].sender.as_deref().unwrap(), "B");
        assert_eq!(asc[1].sender.as_deref().unwrap(), "C");

        // Pagination continues inside the window (the seek the search jump does)
        let page = ChatMessageFilter {
            limit: 1,
            offset: 1,
            ..day_bounds("desc")
        };
        let rows = get_chat_messages(&*conn, &page).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].sender.as_deref().unwrap(), "B");
    }

    #[test]
    fn test_get_chat_messages_day_window_keeps_search_and_channel_filters() {
        let conn = setup();
        msg_with(
            &conn,
            "2026-07-01 09:00:00",
            "General",
            "A",
            "gorgon sighting",
        );
        msg_with(
            &conn,
            "2026-07-01 11:00:00",
            "General",
            "B",
            "unrelated chat",
        );
        msg_with(&conn, "2026-07-01 15:00:00", "Trade", "C", "trade gorgon");
        msg_with(
            &conn,
            "2026-07-02 09:00:00",
            "General",
            "D",
            "gorgon another day",
        );

        let filter = ChatMessageFilter {
            search_text: Some("gorgon".to_string()),
            channel: Some("General".to_string()),
            start_time: Some("2026-07-01 00:00:00".to_string()),
            end_time: Some("2026-07-01 23:59:59".to_string()),
            ..Default::default()
        };
        let messages = get_chat_messages(&*conn, &filter).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender.as_deref().unwrap(), "A");
    }

    #[test]
    fn test_get_chat_messages_empty_day_window_is_empty() {
        let conn = setup();
        msg_with(&conn, "2026-07-01 10:00:00", "General", "A", "only day");

        // A day with no messages never fabricates rows from other days
        let filter = ChatMessageFilter {
            start_time: Some("2026-06-15 00:00:00".to_string()),
            end_time: Some("2026-06-15 23:59:59".to_string()),
            ..Default::default()
        };
        assert!(get_chat_messages(&*conn, &filter).unwrap().is_empty());
    }

    #[test]
    fn test_rebuild_chat_fts_and_search_after_bulk_insert() {
        let conn = setup();
        msg_with(&conn, "2026-07-01 10:00:00", "General", "A", "rebuild me");
        // Simulate a missed trigger: manually gut the index, then rebuild
        conn.execute("DELETE FROM chat_messages_fts", []).unwrap();
        rebuild_chat_fts(&conn).unwrap();

        let messages = get_chat_messages(&*conn, &filter_with(Some("rebuild"))).unwrap();
        assert_eq!(messages.len(), 1);
    }
    #[test]
    fn test_rescan_does_not_duplicate_sender_less_lines() {
        // Live bug: the UNIQUE key never fired on NULL sender, so every
        // file rescan re-inserted every JSON event / Status / sender-less
        // system line. Feed the real parser output through the real insert
        // path twice (a re-read of the same file) — the second pass must be
        // a complete no-op.
        let conn = setup();
        let lines = [
            "26-11-22 15:23:16\t[JSON:Tip] {\"Tipster\":\"Eveline\"}",
            "26-11-22 15:23:16\t[Status] You gain 10 XP.",
            "26-11-22 15:23:16\tYou enter the Casino.",
            "26-11-22 15:23:16\t[NPC Chatter] Kuzavek: Corrrak wins!",
        ];
        let msgs: Vec<crate::chat_parser::ChatMessage> = lines
            .iter()
            .map(|l| crate::chat_parser::parse_chat_line(l).unwrap())
            .collect();
        assert_eq!(
            insert_chat_messages(&conn, &msgs, "Chat-26-11-22.log", &[]).unwrap(),
            4
        );
        assert_eq!(
            insert_chat_messages(&conn, &msgs, "Chat-26-11-22.log", &[]).unwrap(),
            0,
            "re-reading the same file must import nothing"
        );
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM chat_messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 4);
    }

    #[test]
    fn test_insert_chat_messages_with_meta_tracks_only_inserted_rows() {
        let conn = setup();
        let lines = [
            "26-11-22 15:23:16\t[Trade] Alice: hello",
            "26-11-22 15:23:17\t[Global] Bob: excluded channel",
            "26-11-22 15:23:18\t[Trade] Carol: second",
        ];
        let msgs: Vec<crate::chat_parser::ChatMessage> = lines
            .iter()
            .map(|l| crate::chat_parser::parse_chat_line(l).unwrap())
            .collect();

        let first = insert_chat_messages_with_meta(
            &conn,
            &msgs,
            "Chat-26-11-22.log",
            &["Global".to_string()],
        )
        .unwrap();
        assert_eq!(first.count, 2);
        assert_eq!(first.messages.len(), 2);
        assert_eq!(first.messages[0].channel.as_deref(), Some("Trade"));
        assert_eq!(first.messages[0].sender.as_deref(), Some("Alice"));
        assert_eq!(first.messages[0].message, "hello");
        assert_eq!(first.messages[0].timestamp, "2026-11-22 15:23:16");
        assert_eq!(first.messages[1].sender.as_deref(), Some("Carol"));

        let replay = insert_chat_messages_with_meta(
            &conn,
            &msgs,
            "Chat-26-11-22.log",
            &["Global".to_string()],
        )
        .unwrap();
        assert_eq!(replay.count, 0);
        assert!(replay.messages.is_empty());
    }
}

// ── Specta schema export (TODO.md:113 shared schema contract) ───────────────
// `chat_db` IPC payload shapes derive `specta::Type` so
// `src/types/chatDb.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test chat_db_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<ChatMessageRow>()
        .register::<ChatItemLinkRow>()
        .register::<ChatDayRow>()
        .register::<ChatStats>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/chatDb.specta.ts` must equal
    /// what `export_bindings` derives from the `chat_db` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test chat_db_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_chat_db_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/types/chatDb.specta.ts",);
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
