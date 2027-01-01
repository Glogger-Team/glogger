/// Tauri commands for chat functionality
use crate::cdn_commands::GameDataState;
use crate::chat_combat_parser;
use crate::chat_parser;
use crate::chat_status_dispatch::{self, DispatchIdentity, DispatchState};
use crate::coordinator::{SessionServerLookup, session_server_for};
use crate::db::game_state_commands::{record_milking_event, record_poop};
use crate::db::queries::log_positions;
use crate::db::{DbPool, chat_commands};
use crate::parsers::chat_local_to_utc;
use crate::settings::SettingsManager;
use crate::time_utils::{format_db_timestamp, format_utc_rfc3339_seconds};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Clone, serde::Serialize, specta::Type)]
struct ScanProgress {
    /// `specta-typescript` BigInt guard (words-of-power pilot precedent):
    /// progress counts export as `number` via `u32` overrides.
    #[specta(type = u32)]
    current: usize,
    #[specta(type = u32)]
    total: usize,
    file_name: String,
}

#[tauri::command]
pub async fn scan_chat_logs(
    path: String,
    db_pool: State<'_, DbPool>,
    settings: State<'_, Arc<SettingsManager>>,
    game_data: State<'_, GameDataState>,
    app: AppHandle,
) -> Result<ScanResult, String> {
    let chat_logs_path = PathBuf::from(&path);
    let app_settings = settings.get();
    let excluded_channels = app_settings.excluded_chat_channels.clone();
    let tz_offset = app_settings
        .manual_timezone_override
        .or(app_settings.timezone_offset_seconds)
        .unwrap_or(0);

    let log_files = chat_parser::get_chat_log_files(&chat_logs_path)
        .map_err(|e| format!("Failed to scan chat logs directory: {e}"))?;

    let total_files = log_files.len();
    let mut total_messages = 0;
    let mut total_lines = 0;
    let mut files_processed = 0;

    for (index, log_file) in log_files.iter().enumerate() {
        let _ = app.emit(
            "chat-scan-progress",
            ScanProgress {
                current: index + 1,
                total: total_files,
                file_name: log_file.file_name.clone(),
            },
        );

        // Probe the stored position with a READ connection and do the disk
        // I/O + parsing BEFORE checking out the single writer, so a large
        // backfill can't monopolize the write queue and block live ingest.
        let file_path_str = log_file.file_path.to_string_lossy().to_string();
        let start_position;
        {
            let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;
            start_position = log_positions::get_position(&conn, &file_path_str)
                .map_err(|e| format!("Failed to get log position: {e}"))?;
        }

        let player_name = if start_position == 0 {
            chat_parser::extract_player_name(&log_file.file_path)
                .map_err(|e| format!("Failed to extract player name: {e}"))?
        } else {
            None
        };

        let (local_messages, new_position) =
            chat_parser::read_chat_log(&log_file.file_path, start_position)
                .map_err(|e| format!("Failed to read chat log: {e}"))?;
        // Raw slice for per-line login identity (same byte window).
        let (raw_text, _) = chat_parser::read_chat_log_raw(&log_file.file_path, start_position)
            .map_err(|e| format!("Failed to read chat log: {e}"))?;
        let lines_read = raw_text.lines().count();
        // Identity + the file's own tz offset come from one walk of the raw
        // slice. Prefer the file offset for UTC conversion (backfill uses the
        // same source); fall back to settings only when the slice carries no
        // login line. A settings-only conversion stamps different UTC
        // instants for the same lines and defeats the idempotency guards.
        let (session_at_line, fallback, file_tz_offset) =
            scan_session_identity(&raw_text, local_messages.len());
        let convert_offset = file_tz_offset.unwrap_or(tz_offset);

        // Convert chat timestamps from local time to UTC (keep the local
        // copy for the dispatch's local-time dedup keys).
        let messages: Vec<_> = local_messages
            .iter()
            .map(|msg| {
                let mut converted = msg.clone();
                converted.timestamp = chat_local_to_utc(msg.timestamp, convert_offset);
                converted
            })
            .collect();
        // insert_chat_messages runs its own transaction internally, so no
        // outer transaction here — single-file and tail paths already call
        // it directly on the write connection. Position updates run on the
        // same single-writer checkout, so no concurrent tail can interleave.
        let inserted = if messages.is_empty() {
            // No rows: still record the position (empty read at EOF).
            let conn = db_pool
                .get_write()
                .map_err(|e| format!("Database error: {e}"))?;
            log_positions::update_position(
                &conn,
                &file_path_str,
                "chat",
                new_position,
                player_name.as_deref(),
                Some(&{
                    serde_json::json!({
                        "file_name": log_file.file_name,
                        "file_date": log_file.file_date.strftime("%Y-%m-%d").to_string()
                    })
                    .to_string()
                }),
            )
            .map_err(|e| format!("Failed to update log position: {e}"))?;
            0
        } else {
            let conn = db_pool
                .get_write()
                .map_err(|e| format!("Database error: {e}"))?;
            let inserted = chat_commands::insert_chat_messages(
                &conn,
                &messages,
                &log_file.file_name,
                &excluded_channels,
            )
            .map_err(|e| format!("Failed to insert messages: {e}"))?;
            log_positions::update_position(
                &conn,
                &file_path_str,
                "chat",
                new_position,
                player_name.as_deref(),
                Some(&{
                    serde_json::json!({
                        "file_name": log_file.file_name,
                        "file_date": log_file.file_date.strftime("%Y-%m-%d").to_string()
                    })
                    .to_string()
                }),
            )
            .map_err(|e| format!("Failed to update log position: {e}"))?;
            inserted
        };
        // Per-occurrence line identity from the same byte window the raw
        // insert above stored (`"file:offset"`): rescans recompute the
        // same ids, so replays collapse and genuine duplicates insert.
        let source_line_ids = scan_source_line_ids(
            &raw_text,
            start_position,
            &log_file.file_name,
            local_messages.len(),
        );
        // Structured dispatch with per-file identity (same rows the live
        // drain would persist). Replay-safe: re-scan inserts nothing new.
        // Identity comes from the same walk that supplied the tz offset.
        if !messages.is_empty() {
            let current_server = app_settings.active_server_name.clone();
            run_scan_dispatch(
                &db_pool,
                &settings,
                &game_data,
                Some(&app),
                &messages,
                &local_messages,
                &session_at_line,
                &source_line_ids,
                fallback.as_deref(),
                current_server.as_deref(),
                &app_settings.watch_rules,
            );
        }
        total_messages += inserted;
        total_lines += lines_read;
        files_processed += 1;
    }

    // Bulk backfill done: rebuild the FTS index so it's guaranteed consistent
    // even if any historical insert missed the sync trigger.
    if total_messages > 0 {
        let conn = db_pool
            .get_write()
            .map_err(|e| format!("Database error: {e}"))?;
        chat_commands::rebuild_chat_fts(&conn)
            .map_err(|e| format!("Failed to rebuild chat search index: {e}"))?;
    }

    Ok(ScanResult {
        files_processed,
        messages_imported: total_messages,
        lines_read: total_lines,
    })
}

#[derive(serde::Serialize, specta::Type)]
pub struct ScanResult {
    #[specta(type = u32)]
    pub files_processed: usize,
    #[specta(type = u32)]
    pub messages_imported: usize,
    #[specta(type = u32)]
    pub lines_read: usize,
}

#[derive(Clone, serde::Serialize, specta::Type)]
pub struct AbilityHistoryBackfillResult {
    #[specta(type = u32)]
    pub files_scanned: usize,
    /// Files the sweep couldn't read (locked, rotating, deleted mid-sweep). They
    /// are logged and skipped rather than aborting the rest of the archive.
    #[specta(type = u32)]
    pub files_skipped: usize,
    #[specta(type = u32)]
    pub poops_recorded: usize,
    #[specta(type = u32)]
    pub self_milks_recorded: usize,
    #[specta(type = u32)]
    pub milked_by_recorded: usize,
}

/// Result of scanning one Chat log for ability lines: the parsed candidate
/// messages plus the timezone offset recorded in that file's own login line
/// (seconds east of UTC), when it has one.
type ChatLogAbilityScan = (Vec<chat_parser::ChatMessage>, Option<i32>);

/// Backfill the per-ability history tables from every archived `Chat-*.log`:
/// `player_pooping_log` (Dungcrafting), `player_milking_log` self-milks, and
/// `player_milking_log` incoming milkings (`milked_by`).
///
/// Poop and self-milk lines only ever appear as Combat-channel lines, and
/// Combat is excluded from `chat_messages` by default — so nothing was stored
/// anywhere and position-based chat scans had already reached EOF before
/// either feature existed. Incoming-milking (`"X has milked you."`) is a
/// Status line with the same problem: excluded from storage, and a manual
/// scan that consumed it never fired the live structured hook. Read each file
/// from byte 0 instead. Poop timestamps keep the log's LOCAL wall clock (the
/// dedup key the live hook writes); self-milk and incoming-milk timestamps
/// are UTC-converted RFC3339 (the shape `player_milking_log` has always
/// used), converted with **the log file's own login-line offset** rather than
/// today's setting, so re-running after a DST flip or a changed
/// `manual_timezone_override` re-derives the identical instant instead of
/// inserting a twin row.
///
/// All inserts only skip their own dedup key (`ON CONFLICT … DO NOTHING`), so
/// re-running records nothing new and a real write error still surfaces.
#[tauri::command]
pub async fn backfill_ability_history(
    db_pool: State<'_, DbPool>,
    settings: State<'_, Arc<SettingsManager>>,
    app: AppHandle,
    character_name: String,
    server_name: String,
    path: Option<String>,
) -> Result<AbilityHistoryBackfillResult, String> {
    let chat_logs_dir = match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => settings
            .get_chat_logs_dir()
            .ok_or_else(|| "Chat logs directory is not configured".to_string())?,
    };

    // Fallback only: files that carry a login line convert with their own offset.
    let app_settings = settings.get();
    let fallback_tz_offset = app_settings
        .manual_timezone_override
        .or(app_settings.timezone_offset_seconds)
        .unwrap_or(0);

    let log_files = chat_parser::get_chat_log_files(&chat_logs_dir)
        .map_err(|e| format!("Failed to scan chat logs directory: {e}"))?;

    let mut files_scanned = 0;
    let mut files_skipped = 0;
    let mut poops_recorded = 0;
    let mut self_milks_recorded = 0;
    let mut milked_by_recorded = 0;

    for log_file in &log_files {
        // Disk I/O + parsing before checking out the writer, so a long backfill
        // can't monopolize the write queue and block live ingest (same split as
        // `scan_chat_logs`). One unreadable file (locked, rotating, deleted
        // mid-sweep) must not abort the rest of the archive: the caller gets at
        // most two attempts per remembered character/server identity (one retry
        // after a failure), and revisiting an identity evicted from the bounded
        // LRU rescans, so a hard failure would silently strand every later file
        // for that identity until then.
        let (messages, file_offset) = match ability_lines_in_file(
            &log_file.file_path,
            &[
                POOP_LINE_MARKER,
                SELF_MILK_LINE_MARKER,
                MILKED_BY_LINE_MARKER,
            ],
        ) {
            Ok(scan) => scan,
            Err(e) => {
                eprintln!(
                    "[backfill] Skipping unreadable chat log {}: {e}",
                    log_file.file_name
                );
                files_skipped += 1;
                continue;
            }
        };
        files_scanned += 1;

        let tz_offset = file_offset.unwrap_or(fallback_tz_offset);
        let poops = poop_events_in_messages(&messages, &character_name);
        let self_milks = self_milk_events_in_messages(&messages, &character_name, tz_offset);
        let milked_bys = milked_by_events_in_messages(&messages, tz_offset);
        if poops.is_empty() && self_milks.is_empty() && milked_bys.is_empty() {
            continue;
        }

        let conn = db_pool
            .get_write()
            .map_err(|e| format!("Database error: {e}"))?;
        for (target, pooped_at) in poops {
            if record_poop(&conn, &character_name, &server_name, &target, &pooped_at)
                .map_err(|e| format!("Failed to record poop: {e}"))?
            {
                poops_recorded += 1;
            }
        }
        for (target, milked_at) in self_milks {
            if record_milking_event(
                &conn,
                &character_name,
                &server_name,
                &target,
                "self_milked",
                &milked_at,
            )
            .map_err(|e| format!("Failed to record self-milking: {e}"))?
            {
                self_milks_recorded += 1;
            }
        }
        for (milker, milked_at) in milked_bys {
            if record_milking_event(
                &conn,
                &character_name,
                &server_name,
                &milker,
                "milked_by",
                &milked_at,
            )
            .map_err(|e| format!("Failed to record milking: {e}"))?
            {
                milked_by_recorded += 1;
            }
        }
    }

    if poops_recorded > 0 || self_milks_recorded > 0 || milked_by_recorded > 0 {
        app.emit("game-state-updated", vec!["report_stats", "milking"])
            .ok();
    }

    Ok(AbilityHistoryBackfillResult {
        files_scanned,
        files_skipped,
        poops_recorded,
        self_milks_recorded,
        milked_by_recorded,
    })
}

/// Cheap pre-filters for `ability_lines_in_file`: the chat parser is only asked
/// about lines containing one of these.
const POOP_LINE_MARKER: &str = "Poop on ";
const SELF_MILK_LINE_MARKER: &str = "Collect Milk on ";
/// Substring of the Status line "X has milked you." — the incoming-milking
/// signal. Same normalizer as the live path (`strip_milked_by_suffix`,
/// fail-closed on empty/dotted names).
const MILKED_BY_LINE_MARKER: &str = " has milked you.";

/// Parse only the lines of one Chat log that contain one of `needles`, plus the
/// offset from the file's login line.
///
/// The backfill sweeps every archived log (~100 files, hundreds of MB) for a
/// handful of ability lines, so scan the raw text first and hand the chat parser
/// only candidate lines: full parsing (a Jiff parse per line) is ~10x the
/// cost and these lines are far rarer than one per file.
///
/// The login line is picked up in the same pass because it carries the file's own
/// `Timezone Offset` — the offset a line must be converted with is a property of
/// the log, not of whatever the settings say today (see the command's doc).
fn ability_lines_in_file(
    path: &std::path::Path,
    needles: &[&str],
) -> std::io::Result<ChatLogAbilityScan> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut messages = Vec::new();
    let mut login_offset = None;
    for line in text.lines() {
        // Same cheap text test as the needles: only a login line is parsed for
        // its offset, and only until one is found.
        if login_offset.is_none()
            && line.contains("Logged In As")
            && let Some(info) = chat_parser::parse_chat_login_line(line)
        {
            login_offset = info.timezone_offset_seconds;
        }
        if !needles.iter().any(|needle| line.contains(needle)) {
            continue;
        }
        if let Some(msg) = chat_parser::parse_chat_line(line) {
            messages.push(msg);
        }
    }
    Ok((messages, login_offset))
}

/// Poop events in one parsed Chat log: `(target, local wall-clock timestamp)`.
///
/// Split out from the command so the matching rules are testable without disk
/// or Tauri state.
fn poop_events_in_messages(
    messages: &[chat_parser::ChatMessage],
    character_name: &str,
) -> Vec<(String, String)> {
    messages
        .iter()
        .filter_map(|msg| {
            if msg.channel.as_deref() != Some("Combat") {
                return None;
            }
            let target = chat_combat_parser::parse_self_poop_line(
                msg.sender.as_deref(),
                &msg.message,
                character_name,
            )?;
            Some((target, format_db_timestamp(msg.timestamp)))
        })
        .collect()
}

/// Self-milk events in one parsed Chat log:
/// `(target, RFC3339 UTC timestamp)`.
///
/// The chat log is local time, so convert with `tz_offset_seconds` first —
/// `player_milking_log.milked_at` is UTC, matching the live hook. Callers pass the
/// offset from that log file's own login line (falling back to the settings
/// offset), so the instant is stable no matter what the timezone setting says
/// later.
fn self_milk_events_in_messages(
    messages: &[chat_parser::ChatMessage],
    character_name: &str,
    tz_offset_seconds: i32,
) -> Vec<(String, String)> {
    messages
        .iter()
        .filter_map(|msg| {
            if msg.channel.as_deref() != Some("Combat") {
                return None;
            }
            let target = chat_combat_parser::parse_self_ability_line(
                msg.sender.as_deref(),
                &msg.message,
                character_name,
                "Collect Milk",
            )?;
            if target != character_name {
                return None;
            }
            let utc = crate::parsers::chat_local_to_utc(msg.timestamp, tz_offset_seconds);
            let milked_at = format_utc_rfc3339_seconds(utc);
            Some((target, milked_at))
        })
        .collect()
}

/// Incoming-milking events in one parsed Chat log:
/// `(milker, RFC3339 UTC timestamp)`.
///
/// `"X has milked you."` is a Status line, and Status is excluded from
/// `chat_messages` by default — so a manual scan that consumed the line
/// stored nothing and the live drain never saw it. Same UTC treatment as
/// the self-milk helper (file's own login-line offset): the live hook
/// writes UTC RFC3339 via `utc_naive_to_rfc3339`, and the shared unique
/// index keeps a re-run from double-counting.
/// Split out so the matching rules are testable without disk or Tauri state.
fn milked_by_events_in_messages(
    messages: &[chat_parser::ChatMessage],
    tz_offset_seconds: i32,
) -> Vec<(String, String)> {
    messages
        .iter()
        .filter_map(|msg| {
            if msg.channel.as_deref() != Some("Status") {
                return None;
            }
            let milker = crate::chat_status_parser::strip_milked_by_suffix(&msg.message)?;
            let utc = crate::parsers::chat_local_to_utc(msg.timestamp, tz_offset_seconds);
            let milked_at = format_utc_rfc3339_seconds(utc);
            Some((milker, milked_at))
        })
        .collect()
}

/// Run the shared structured dispatch over freshly scanned messages with
/// per-file session identity, then emit one `game-state-updated` for the
/// union of touched domains. Shared by `scan_chat_logs`,
/// `scan_chat_log_file`, and `tail_chat_log` (command signatures unchanged).
///
/// Identity: the file's own login lines name the producing session; callers
/// pass them line-indexed (`session_at_line`). Lines before the first login
/// line in a resumed file fall back to `session_server_for`
/// (`user_characters`); lines with no resolvable session skip structured
/// dispatch (never misattributed to whoever is active). `local_messages`
/// carry local timestamps for the dispatch's dedup keys; `utc_messages` are
/// the converted rows already stored.
#[allow(clippy::too_many_arguments)]
fn run_scan_dispatch(
    db_pool: &DbPool,
    _settings: &crate::settings::SettingsManager,
    game_data: &GameDataState,
    app: Option<&AppHandle>,
    utc_messages: &[chat_parser::ChatMessage],
    local_messages: &[chat_parser::ChatMessage],
    session_at_line: &[Option<DispatchIdentity>],
    source_line_ids: &[Option<String>],
    fallback_character: Option<&str>,
    current_server: Option<&str>,
    watch_rules: &[crate::settings::WatchRule],
) -> Vec<String> {
    let mut arena = crate::arena_parser::ArenaTracker::new();
    let mut recent_damage: Vec<crate::chat_combat_parser::ChatCombatEvent> = Vec::new();
    let mut domains: Vec<String> = Vec::new();
    // Batch-local twin-collapse slot for unresolvable-skill sightings.
    let mut last_unknown_skill: Option<String> = None;
    for (idx, (utc_msg, local_msg)) in utc_messages.iter().zip(local_messages.iter()).enumerate() {
        let identity: Option<DispatchIdentity> =
            match session_at_line.get(idx).and_then(|s| s.clone()) {
                Some(id) => Some(id),
                None => match fallback_character {
                    // Resumed mid-session: the user_characters row for the file's
                    // character, else skip the line.
                    Some(character) => match session_server_for(db_pool, character, current_server)
                    {
                        SessionServerLookup::Row(server) => Some(DispatchIdentity {
                            character: character.to_string(),
                            server,
                        }),
                        SessionServerLookup::NoRow | SessionServerLookup::Failed => None,
                    },
                    None => None,
                },
            };
        let local_ts = format_db_timestamp(local_msg.timestamp);
        // Per-occurrence identity built by the caller from the same byte
        // window (`scan_source_line_ids`): a rescan computes the same id
        // for the same line, so replays collapse; genuine same-second
        // duplicates carry different offsets and insert. Missing entries
        // degrade to `None` (legacy collapse), never a fresh id.
        let source_line_id: Option<String> = source_line_ids.get(idx).cloned().flatten();
        let mut dstate = DispatchState {
            arena_tracker: &mut arena,
            recent_damage: &mut recent_damage,
            current_area: None,
            // Scan paths never accrue: the accumulator has no per-line
            // memory, so re-scanning lines the live drain already counted
            // would double-count (see flag docs on `DispatchState`).
            count_currency: false,
        };
        // Ephemeral session set: scans evaluate it too (same merge as live).
        // `app` is `None` in unit tests, which degrades to an empty set.
        let auto_watch_snapshot: std::sync::Arc<Vec<crate::settings::WatchRule>> = app
            .and_then(|a| a.try_state::<crate::skillbook_watch::AutoWatchState>())
            .map(|s| s.snapshot())
            .unwrap_or_default();
        let mut outcome = chat_status_dispatch::dispatch_chat_message(
            chat_status_dispatch::DispatchCtx {
                db: db_pool,
                game_data,
                identity: identity.as_ref(),
                msg: utc_msg,
                local_ts: &local_ts,
                watch_rules,
                auto_watch_rules: &auto_watch_snapshot,
                is_scan: true,
                source_line_id,
                is_live: false,
            },
            None,
            &mut dstate,
        );
        // Structured domains (skills, favor, recipes, kills, ...) must
        // refresh the UI after a scan exactly like the live drain: merge the
        // dispatch outcome into the accumulated set (deduped). Without this,
        // backfilled rows stay invisible until an unrelated live line fires.
        for d in std::mem::take(&mut outcome.domains) {
            if !domains.contains(&d) {
                domains.push(d);
            }
        }
        // Forward the fresh structured events the dispatch kept (same names
        // as the live drain) so a scan refreshes open widgets identically
        // (death/rez feeds, chat-status listeners, watch toasts). Replayed
        // lines stay silent here — their persists were no-ops, so the
        // dispatch withheld the events instead of double-feeding the UI.
        if let Some(app) = app {
            if let Some(ev) = outcome.chat_status_event {
                app.emit("chat-status-event", &ev).ok();
            }
            if let Some(ev) = outcome.character_death {
                app.emit("character-death", &ev).ok();
            }
            if let Some(ev) = outcome.enemy_killed {
                app.emit("enemy-killed", &ev).ok();
            }
            if let Some(ev) = outcome.character_resuscitated {
                app.emit("character-resuscitated", &ev).ok();
            }
            if outcome.loot_receipt_updated {
                app.emit("loot-receipt-updated", ()).ok();
            }
            for ev in outcome.watch_triggered {
                app.emit("watch-rule-triggered", &ev).ok();
            }
        }
        // Observability parity with the live drain (no behavior change):
        // scans neither import ReportSaved files (live-only by design) nor
        // count unknown skills — but log both so a scan-hit skill or report
        // line leaves a trace instead of vanishing silently.
        for path in std::mem::take(&mut outcome.report_saved_paths) {
            eprintln!("[run_scan_dispatch] Skipping scan ReportSaved import (live-only): {path}");
        }
        for skill in std::mem::take(&mut outcome.unknown_skills) {
            // Same twin-collapse as the live drain (batch-local slot above).
            if crate::chat_status_dispatch::note_unknown_skill(
                &mut last_unknown_skill,
                skill.clone(),
            ) {
                eprintln!(
                    "[run_scan_dispatch] Skipping scan chat level-up for unresolvable skill: {skill}"
                );
            }
        }

        for t in std::mem::take(&mut outcome.malformed_json) {
            eprintln!("[run_scan_dispatch] Skipping malformed JSON chat line of type: {t}");
        }

        for t in std::mem::take(&mut outcome.unknown_json) {
            eprintln!("[run_scan_dispatch] Unobserved JSON chat line of type: {t} (raw row kept)");
        }

        // Scan never runs book content triggers (gourmand/hoplology/
        // teleports/report-stats/garden): the tables they fill are
        // current-state, and backfilled books are historical — importing a
        // months-old almanac or bind list as current would clobber live
        // state. Re-open the book live to populate. Logged, not silent.
        if let Some((_, title, _, _)) = outcome.json_book.take() {
            eprintln!(
                "[run_scan_dispatch] Skipping scan JSON book content import (re-open live): {title}"
            );
        }
    }
    if !domains.is_empty()
        && let Some(app) = app
    {
        app.emit("game-state-updated", &domains).ok();
    }
    // Kill-only ledger: drop unattributed gains whose link-up window has
    // closed (older than UNLINKED_GAIN_RETENTION_HOURS). Log-and-continue —
    // a sweep failure must never fail the dispatch.
    match crate::db::unknown_source_commands::sweep_unlinked_gains(db_pool) {
        Ok(0) => {}
        Ok(n) => eprintln!("[run_scan_dispatch] Swept {n} unlinked gain(s)"),
        Err(e) => eprintln!("[run_scan_dispatch] Unlinked-gain sweep failed: {e}"),
    }
    domains
}

/// Per-occurrence source-line ids (`"file:offset"`) for one scan window, in
/// parsed-message order: `ids[i]` is the byte offset of the raw line that
/// started parsed message `i` (`start_position` + window-relative bytes).
///
/// Mirrors `parse_chat_lines`' line consumption (skip empties, attempt
/// timestamped lines, fold continuations into the previous message) so the
/// ids align with the parsed stream the dispatch consumes. MUST stay in
/// sync with that loop (same three rules, same order) — the
/// `scan_offsets_mirror_parse` test pins the agreement. A miscount
/// degrades by index (`.get(idx)` → `None` = legacy collapse at the call
/// site), never by misalignment panic.
fn scan_source_line_ids(
    raw_text: &str,
    start_position: u64,
    file_name: &str,
    parsed_count: usize,
) -> Vec<Option<String>> {
    if raw_text.is_empty() {
        return vec![None; parsed_count];
    }
    let mut ids: Vec<Option<String>> = Vec::new();
    let mut pos = start_position;
    // `lines()` and the byte split agree except on empty input (guarded
    // above): both break only on `\n`, and lossy decoding never adds one.
    let segments: Vec<&[u8]> = raw_text
        .as_bytes()
        .split_inclusive(|&b| b == b'\n')
        .collect();
    for (line, seg) in raw_text.lines().zip(segments.iter()) {
        let start = pos;
        pos += seg.len() as u64;
        if line.trim().is_empty() {
            continue;
        }
        if crate::chat_parser::is_timestamped_line(line) {
            if crate::chat_parser::parse_chat_line(line).is_some() {
                ids.push(Some(format!("{file_name}:{start}")));
            }
        } else if ids.is_empty() {
            // Orphan continuation: the parser skips it (no message to fold
            // into) — no id either (`ids` is empty exactly when the parser
            // has emitted nothing).
        }
        // Folded continuations append to the previous message: no new id.
    }
    ids.truncate(parsed_count);
    while ids.len() < parsed_count {
        ids.push(None);
    }
    ids
}

/// Per-line session identity for one scanned file slice: for each parsed
/// message index, the login session in force (`Logged In As` lines open a
/// session; `Logged Out` closes it). Also returns a fallback character (the
/// file's first login character) for pre-login lines in resumed files, and
/// the file's own timezone offset (first login line that carries one) so
/// UTC conversion matches the backfill path exactly — the settings offset
/// may be unset or stale when the scan runs, which would stamp different
/// UTC instants for the same lines and defeat the idempotency guards.
///
/// Built on `parse_chat_lines_tagged`, not a parallel raw-line walk: the
/// tagged stream yields one tag per *parsed* message by construction, so an
/// unparseable timestamped line (parsed as zero messages) cannot shift every
/// later index the way a `is_timestamped_line`-gated push would.
fn scan_session_identity(
    raw_text: &str,
    parsed_count: usize,
) -> (Vec<Option<DispatchIdentity>>, Option<String>, Option<i32>) {
    let mut fallback: Option<String> = None;
    let mut file_tz_offset: Option<i32> = None;
    let mut logged_out_before_first_login = false;
    // The file's own offset + fallback come from the raw login lines (the
    // backfill uses the same source). Login lines are line-anchored, so a
    // plain line scan is exact here — session identity itself comes from
    // the tagged parse below.
    for line in raw_text.lines() {
        if let Some(info) = chat_parser::parse_chat_login_line(line) {
            fallback.get_or_insert_with(|| info.character_name.clone());
            if file_tz_offset.is_none() {
                file_tz_offset = info.timezone_offset_seconds;
            }
        } else if line.contains("******** Logged Out")
            && fallback.is_none()
            // Same scoping as the dispatch session tracker: a `[JSON:*]`
            // body or player chat line mentioning the marker is not a real
            // logout — only a non-JSON system line closes the session.
            && chat_parser::parse_chat_line(line)
                .is_none_or(|m| m.json_type.is_none() && m.is_system)
        {
            // Resumed slice whose first login comes after a logout: the
            // pre-login lines belong to a closed session, not to whoever
            // logs in next — no fallback attribution (skip those lines).
            logged_out_before_first_login = true;
        }
    }
    if logged_out_before_first_login {
        fallback = None;
    }
    let mut session_at_line: Vec<Option<DispatchIdentity>> =
        chat_parser::parse_chat_lines_tagged(raw_text)
            .into_iter()
            .map(|(_, tag)| {
                tag.map(|t| DispatchIdentity {
                    character: t.character_name,
                    server: t.server_name,
                })
            })
            .collect();
    session_at_line.truncate(parsed_count);
    while session_at_line.len() < parsed_count {
        session_at_line.push(None);
    }
    (session_at_line, fallback, file_tz_offset)
}

#[tauri::command]
pub async fn scan_chat_log_file(
    path: String,
    db_pool: State<'_, DbPool>,
    settings: State<'_, Arc<SettingsManager>>,
    game_data: State<'_, GameDataState>,
    app: AppHandle,
) -> Result<ScanResult, String> {
    let log_path = PathBuf::from(&path);
    let app_settings = settings.get();
    let excluded_channels = app_settings.excluded_chat_channels.clone();
    let tz_offset = app_settings
        .manual_timezone_override
        .or(app_settings.timezone_offset_seconds)
        .unwrap_or(0);

    if !log_path.exists() {
        return Err(format!("Chat log file not found: {}", path));
    }

    let file_name = log_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid file name")?
        .to_string();

    // An explicitly selected file always re-reads from byte 0: the stored
    // cursor can be advanced by the live tail while the file dialog is
    // open, and honoring it would silently skip the lines the user asked
    // to parse. Chat inserts stay idempotent (`INSERT OR IGNORE`) and
    // structured dispatch is replay-safe, so a full re-read is safe.
    let file_path_str = log_path.to_string_lossy().to_string();
    let file_date = chat_parser::parse_chat_log_filename(&file_name);
    let start_position = 0u64;
    let player_name = chat_parser::extract_player_name(&log_path)
        .map_err(|e| format!("Failed to extract player name: {e}"))?;

    let (local_messages, new_position) = chat_parser::read_chat_log(&log_path, start_position)
        .map_err(|e| format!("Failed to read chat log: {e}"))?;
    let (raw_text, _) = chat_parser::read_chat_log_raw(&log_path, start_position)
        .map_err(|e| format!("Failed to read chat log: {e}"))?;
    let lines_read = raw_text.lines().count();
    // File's own tz offset first (backfill parity), settings as fallback.
    let (session_at_line, fallback, file_tz_offset) =
        scan_session_identity(&raw_text, local_messages.len());
    let convert_offset = file_tz_offset.unwrap_or(tz_offset);

    // Convert chat timestamps from local time to UTC (keep the local
    // copy for the dispatch's local-time dedup keys).
    let messages: Vec<_> = local_messages
        .iter()
        .map(|msg| {
            let mut converted = msg.clone();
            converted.timestamp = chat_local_to_utc(msg.timestamp, convert_offset);
            converted
        })
        .collect();

    // The single-writer checkout MUST drop before run_scan_dispatch below:
    // the writes pool is max_size(1) and every dispatch arm checks out its
    // own write connection, so holding `conn` across dispatch would starve
    // it (15s pool timeout, arms silently skip).
    let mut messages_imported = 0;
    {
        let conn = db_pool
            .get_write()
            .map_err(|e| format!("Database error: {e}"))?;

        if !messages.is_empty() {
            messages_imported = chat_commands::insert_chat_messages(
                &conn,
                &messages,
                &file_name,
                &excluded_channels,
            )
            .map_err(|e| format!("Failed to insert messages: {e}"))?;
        }

        let metadata = file_date.map(|d| {
            serde_json::json!({
                "file_name": file_name,
                "file_date": d.strftime("%Y-%m-%d").to_string()
            })
            .to_string()
        });

        log_positions::update_position(
            &conn,
            &file_path_str,
            "chat",
            new_position,
            player_name.as_deref(),
            metadata.as_deref(),
        )
        .map_err(|e| format!("Failed to update log position: {e}"))?;
    }

    // Per-occurrence line identity from the same byte window the raw
    // insert above stored (`"file:offset"`): rescans recompute the same
    // ids, so replays collapse and genuine duplicates insert.
    let source_line_ids =
        scan_source_line_ids(&raw_text, start_position, &file_name, local_messages.len());
    // Structured dispatch with per-file identity (same rows the live
    // drain would persist). Replay-safe: re-scan inserts nothing new.
    // Identity comes from the same walk that supplied the tz offset.
    if !messages.is_empty() {
        run_scan_dispatch(
            &db_pool,
            &settings,
            &game_data,
            Some(&app),
            &messages,
            &local_messages,
            &session_at_line,
            &source_line_ids,
            fallback.as_deref(),
            app_settings.active_server_name.as_deref(),
            &app_settings.watch_rules,
        );
    }

    Ok(ScanResult {
        files_processed: 1,
        messages_imported,
        lines_read,
    })
}

/// Map the frontend `jsonScope` string to the backend filter. `None` keeps
/// the legacy behavior (no scoping); anything else is a caller bug.
fn parse_json_scope(scope: Option<String>) -> Result<Option<chat_commands::JsonScope>, String> {
    match scope.as_deref() {
        None => Ok(None),
        Some("only") => Ok(Some(chat_commands::JsonScope::Only)),
        Some("exclude") => Ok(Some(chat_commands::JsonScope::Exclude)),
        Some(other) => Err(format!("Unknown jsonScope: {other}")),
    }
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "camelCase")]
pub async fn get_chat_messages(
    channel: Option<String>,
    sender: Option<String>,
    search_text: Option<String>,
    start_time: Option<String>,
    end_time: Option<String>,
    has_item_links: Option<bool>,
    item_name: Option<String>,
    tell_partner: Option<String>,
    json_scope: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
    sort_order: Option<String>,
    db_pool: State<'_, DbPool>,
) -> Result<Vec<chat_commands::ChatMessageRow>, String> {
    let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;

    let filter = chat_commands::ChatMessageFilter {
        channel,
        sender,
        search_text,
        start_time,
        end_time,
        has_item_links,
        item_name,
        tell_partner,
        json_scope: parse_json_scope(json_scope)?,
        limit: limit.unwrap_or(100),
        offset: offset.unwrap_or(0),
        sort_order: sort_order.unwrap_or_else(|| "desc".to_string()),
    };

    chat_commands::get_chat_messages(&conn, &filter)
        .map_err(|e| format!("Failed to get messages: {e}"))
}

/// Rows + total + `hasMore` from ONE read snapshot. The client uses this for
/// Search so its progress readout and pagination never infer a total from a
/// separate, stale count flight.
#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "camelCase")]
pub async fn get_chat_page(
    channel: Option<String>,
    sender: Option<String>,
    search_text: Option<String>,
    start_time: Option<String>,
    end_time: Option<String>,
    has_item_links: Option<bool>,
    item_name: Option<String>,
    tell_partner: Option<String>,
    json_scope: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
    sort_order: Option<String>,
    db_pool: State<'_, DbPool>,
) -> Result<chat_commands::ChatPage, String> {
    let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;

    let filter = chat_commands::ChatMessageFilter {
        channel,
        sender,
        search_text,
        start_time,
        end_time,
        has_item_links,
        item_name,
        tell_partner,
        json_scope: parse_json_scope(json_scope)?,
        limit: limit.unwrap_or(100),
        offset: offset.unwrap_or(0),
        sort_order: sort_order.unwrap_or_else(|| "desc".to_string()),
    };

    chat_commands::get_chat_page(&conn, &filter)
        .map_err(|e| format!("Failed to get chat page: {e}"))
}

/// One-snapshot centred window for a day-log jump. The client must drop the
/// highlight token when `found` is false (target pushed out or purged).
#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "camelCase")]
pub async fn get_chat_seek_window(
    channel: Option<String>,
    sender: Option<String>,
    search_text: Option<String>,
    start_time: Option<String>,
    end_time: Option<String>,
    has_item_links: Option<bool>,
    item_name: Option<String>,
    tell_partner: Option<String>,
    json_scope: Option<String>,
    timestamp: String,
    target_id: i64,
    limit: Option<i64>,
    sort_order: Option<String>,
    db_pool: State<'_, DbPool>,
) -> Result<chat_commands::ChatSeekWindow, String> {
    let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;

    let filter = chat_commands::ChatMessageFilter {
        channel,
        sender,
        search_text,
        start_time,
        end_time,
        has_item_links,
        item_name,
        tell_partner,
        json_scope: parse_json_scope(json_scope)?,
        limit: limit.unwrap_or(100),
        sort_order: sort_order.unwrap_or_else(|| "desc".to_string()),
        ..Default::default()
    };

    chat_commands::get_chat_seek_window(&conn, &filter, &timestamp, target_id)
        .map_err(|e| format!("Failed to centre chat window: {e}"))
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_chat_days(
    offset_seconds: Option<i64>,
    json_scope: Option<String>,
    db_pool: State<'_, DbPool>,
) -> Result<Vec<chat_commands::ChatDayRow>, String> {
    let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;

    // `offsetSeconds` = viewer's display timezone (seconds east of UTC), so the
    // day list matches the times the UI renders. `jsonScope` narrows the
    // counts to the asking tab (same values as `get_chat_messages`).
    chat_commands::get_chat_days(
        &conn,
        offset_seconds.unwrap_or(0),
        parse_json_scope(json_scope)?,
    )
    .map_err(|e| format!("Failed to get chat days: {e}"))
}

#[tauri::command]
pub async fn get_chat_channels(db_pool: State<'_, DbPool>) -> Result<Vec<String>, String> {
    let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;

    chat_commands::get_channels(&conn).map_err(|e| format!("Failed to get channels: {e}"))
}

#[tauri::command]
pub async fn get_chat_channel_stats(
    db_pool: State<'_, DbPool>,
) -> Result<Vec<ChannelStat>, String> {
    let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;

    let stats = chat_commands::get_channel_stats(&conn)
        .map_err(|e| format!("Failed to get channel stats: {e}"))?;

    Ok(stats
        .into_iter()
        .map(|(channel, count)| ChannelStat { channel, count })
        .collect())
}

#[derive(serde::Serialize, specta::Type)]
pub struct ChannelStat {
    pub channel: String,
    #[specta(type = u32)]
    pub count: i64,
}

#[tauri::command]
pub async fn tail_chat_log(
    chat_log_file: String,
    db_pool: State<'_, DbPool>,
    settings: State<'_, Arc<SettingsManager>>,
    game_data: State<'_, GameDataState>,
    app: AppHandle,
) -> Result<Vec<chat_commands::ChatMessageRow>, String> {
    let log_path = PathBuf::from(&chat_log_file);
    let app_settings = settings.get();
    let excluded_channels = app_settings.excluded_chat_channels.clone();
    let tz_offset = app_settings
        .manual_timezone_override
        .or(app_settings.timezone_offset_seconds)
        .unwrap_or(0);

    if !log_path.exists() {
        return Err(format!("Chat log file not found: {}", chat_log_file));
    }

    // Read + parse on a READ connection first; the writer is checked out
    // only for the short insert + position-update phase (tail runs every
    // few seconds — it must never queue behind its own disk I/O).
    let file_path_str = log_path.to_string_lossy().to_string();
    let start_position = {
        let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;
        log_positions::get_position(&conn, &file_path_str)
            .map_err(|e| format!("Failed to get log position: {e}"))?
    };

    let (local_messages, new_position) = chat_parser::read_chat_log(&log_path, start_position)
        .map_err(|e| format!("Failed to read chat log: {e}"))?;
    let (raw_text, _) = chat_parser::read_chat_log_raw(&log_path, start_position)
        .map_err(|e| format!("Failed to read chat log: {e}"))?;

    if local_messages.is_empty() {
        return Ok(Vec::new());
    }

    // File's own tz offset first (backfill parity), settings as fallback.
    let (session_at_line, fallback, file_tz_offset) =
        scan_session_identity(&raw_text, local_messages.len());
    let convert_offset = file_tz_offset.unwrap_or(tz_offset);

    // Convert chat timestamps from local time to UTC (keep the local
    // copy for the dispatch's local-time dedup keys).
    let messages: Vec<_> = local_messages
        .iter()
        .map(|msg| {
            let mut converted = msg.clone();
            converted.timestamp = chat_local_to_utc(msg.timestamp, convert_offset);
            converted
        })
        .collect();

    let file_name = log_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid file name")?;

    let player_name = if start_position == 0 {
        chat_parser::extract_player_name(&log_path)
            .map_err(|e| format!("Failed to extract player name: {e}"))?
    } else {
        None
    };

    // Same scoping as above: drop the writer before run_scan_dispatch.
    {
        let conn = db_pool
            .get_write()
            .map_err(|e| format!("Database error: {e}"))?;
        chat_commands::insert_chat_messages(&conn, &messages, file_name, &excluded_channels)
            .map_err(|e| format!("Failed to insert messages: {e}"))?;

        let file_date = chat_parser::parse_chat_log_filename(file_name)
            .ok_or("Invalid chat log filename format")?;

        let metadata = serde_json::json!({
            "file_name": file_name,
            "file_date": file_date.strftime("%Y-%m-%d").to_string()
        })
        .to_string();

        log_positions::update_position(
            &conn,
            &file_path_str,
            "chat",
            new_position,
            player_name.as_deref(),
            Some(&metadata),
        )
        .map_err(|e| format!("Failed to update log position: {e}"))?;
    }

    // Per-occurrence line identity from the same byte window the raw
    // insert above stored (`"file:offset"`): re-tails recompute the same
    // ids, so replays collapse and genuine duplicates insert.
    let source_line_ids =
        scan_source_line_ids(&raw_text, start_position, file_name, local_messages.len());
    // Structured dispatch with per-file identity (same rows the live
    // drain would persist). Replay-safe: re-tail inserts nothing new.
    // Identity comes from the same walk that supplied the tz offset.
    run_scan_dispatch(
        &db_pool,
        &settings,
        &game_data,
        Some(&app),
        &messages,
        &local_messages,
        &session_at_line,
        &source_line_ids,
        fallback.as_deref(),
        app_settings.active_server_name.as_deref(),
        &app_settings.watch_rules,
    );

    // Convert to ChatMessageRow for return
    let rows: Vec<chat_commands::ChatMessageRow> = messages
        .iter()
        .enumerate()
        .map(|(i, msg)| chat_commands::ChatMessageRow {
            id: i as i64, // Temporary ID
            timestamp: format_db_timestamp(msg.timestamp),
            channel: msg.channel.clone(),
            sender: msg.sender.clone(),
            message: msg.message.clone(),
            is_system: msg.is_system,
            from_player: msg.from_player,
            item_links: msg
                .item_links
                .iter()
                .map(|link| chat_commands::ChatItemLinkRow {
                    raw_text: link.raw_text.clone(),
                    item_name: link.item_name.clone(),
                    item_id: None,
                })
                .collect(),
        })
        .collect();

    Ok(rows)
}

#[tauri::command]
pub async fn get_chat_stats(
    db_pool: State<'_, DbPool>,
) -> Result<chat_commands::ChatStats, String> {
    let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;

    chat_commands::get_chat_stats(&conn).map_err(|e| format!("Failed to get chat stats: {e}"))
}

#[tauri::command]
pub async fn get_tell_conversations(
    db_pool: State<'_, DbPool>,
) -> Result<Vec<ChannelStat>, String> {
    let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;

    let conversations = chat_commands::get_tell_conversations(&conn)
        .map_err(|e| format!("Failed to get conversations: {e}"))?;

    Ok(conversations
        .into_iter()
        .map(|(channel, count)| ChannelStat { channel, count })
        .collect())
}

#[tauri::command]
pub async fn purge_chat_messages(days: u32, db_pool: State<'_, DbPool>) -> Result<usize, String> {
    let mut conn = db_pool
        .get_write()
        .map_err(|e| format!("Database error: {e}"))?;

    let cutoff_secs = i64::from(days).saturating_mul(86_400);
    let cutoff = Timestamp::now()
        .saturating_sub(SignedDuration::from_secs(cutoff_secs))
        .expect("signed duration subtraction is always valid");
    let cutoff_str = format_db_timestamp(cutoff.to_zoned_datetime(TimeZone::UTC).datetime());

    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;

    // Delete orphaned item links for messages that will be purged
    // (in case foreign_keys pragma wasn't active for older data)
    tx.execute(
        "DELETE FROM chat_item_links WHERE message_id IN (SELECT id FROM chat_messages WHERE timestamp < ?1)",
        [&cutoff_str],
    )
    .map_err(|e| format!("Failed to purge item links: {e}"))?;

    let deleted = tx
        .execute(
            "DELETE FROM chat_messages WHERE timestamp < ?1",
            [&cutoff_str],
        )
        .map_err(|e| format!("Failed to purge messages: {e}"))?;

    tx.commit()
        .map_err(|e| format!("Failed to commit transaction: {e}"))?;

    Ok(deleted)
}

#[tauri::command]
pub async fn delete_all_chat_messages(db_pool: State<'_, DbPool>) -> Result<usize, String> {
    let mut conn = db_pool
        .get_write()
        .map_err(|e| format!("Database error: {e}"))?;

    let deleted = delete_all_chat_messages_impl(&mut conn)?;

    // Reclaim disk space (retried on SQLITE_BUSY). Must run after the commit —
    // VACUUM cannot run inside a transaction.
    crate::db::vacuum_with_retry(&conn, 3)
        .map_err(|e| format!("Failed to vacuum database (busy after 3 attempts): {e}"))?;

    Ok(deleted)
}

/// Three DELETEs in one transaction. Split out from the command so the
/// all-or-nothing behaviour is unit-testable. `conn` is `&mut` because
/// `transaction_with_behavior` needs it.
fn delete_all_chat_messages_impl(conn: &mut rusqlite::Connection) -> Result<usize, String> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("Failed to begin transaction: {e}"))?;

    // Delete item links first (in case foreign_keys pragma wasn't active for older data)
    tx.execute("DELETE FROM chat_item_links", [])
        .map_err(|e| format!("Failed to delete item links: {e}"))?;

    let deleted = tx
        .execute("DELETE FROM chat_messages", [])
        .map_err(|e| format!("Failed to delete all messages: {e}"))?;

    // Reset file positions for chat logs so they can be re-imported
    tx.execute(
        "DELETE FROM log_file_positions WHERE file_type = 'chat'",
        [],
    )
    .map_err(|e| format!("Failed to reset file positions: {e}"))?;

    tx.commit()
        .map_err(|e| format!("Failed to commit transaction: {e}"))?;

    Ok(deleted)
}

#[tauri::command]
pub async fn get_watch_rule_messages(
    rule_id: u64,
    limit: Option<i64>,
    offset: Option<i64>,
    db_pool: State<'_, DbPool>,
    settings: State<'_, Arc<SettingsManager>>,
) -> Result<Vec<chat_commands::ChatMessageRow>, String> {
    let app_settings = settings.get();
    let rule = app_settings
        .watch_rules
        .iter()
        .find(|r| r.id == rule_id)
        .ok_or_else(|| format!("Watch rule {} not found", rule_id))?;

    let conn = db_pool.get().map_err(|e| format!("Database error: {e}"))?;

    chat_commands::get_watch_rule_messages(
        &conn,
        rule,
        limit.unwrap_or(100),
        offset.unwrap_or(0),
        &app_settings.excluded_chat_channels,
    )
    .map_err(|e| format!("Failed to get watch rule messages: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// Panic-safe temp-dir guard: `Drop` removes the directory (best-effort)
    /// even when an assertion unwinds.
    struct TempDirGuard {
        path: PathBuf,
    }

    impl std::ops::Deref for TempDirGuard {
        type Target = std::path::Path;

        fn deref(&self) -> &std::path::Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn temp_dir(prefix: &str) -> TempDirGuard {
        loop {
            let n = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let dir =
                std::env::temp_dir().join(format!("{prefix}_{}_{nanos}_{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => break TempDirGuard { path: dir },
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("tmp dir {}: {e}", dir.display()),
            }
        }
    }

    /// Panic-safe temp DB path: reserves a fresh file with `create_new` so a
    /// stale PID-recycled path is never reused, and `Drop` removes the DB plus
    /// its SQLite sidecars. Bind before the pool so the pool drops first.
    struct TempDbGuard {
        path: PathBuf,
    }

    impl TempDbGuard {
        fn new(prefix: &str) -> Self {
            loop {
                let n = TEMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos();
                let path = std::env::temp_dir()
                    .join(format!("{prefix}_{}_{nanos}_{n}.db", std::process::id()));
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                {
                    Ok(_) => break TempDbGuard { path },
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("temp db {}: {e}", path.display()),
                }
            }
        }

        fn path(&self) -> &std::path::Path {
            &self.path
        }
    }

    impl Drop for TempDbGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
            for suffix in ["-wal", "-shm", "-journal"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", self.path.display()));
            }
        }
    }

    #[test]
    fn delete_all_chat_messages_rolls_back_on_partial_failure() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE chat_messages (id INTEGER PRIMARY KEY);
             CREATE TABLE chat_item_links (id INTEGER PRIMARY KEY, message_id INTEGER);
             CREATE TABLE log_file_positions (file_path TEXT, file_type TEXT);",
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO chat_messages (id) VALUES (1);
             INSERT INTO chat_item_links (message_id) VALUES (1);",
        )
        .unwrap();
        // Break the SECOND delete so the transaction must roll back the first.
        conn.execute_batch("DROP TABLE chat_messages").unwrap();
        assert!(delete_all_chat_messages_impl(&mut conn).is_err());
        let remaining: i64 = conn
            .query_row("SELECT COUNT(*) FROM chat_item_links", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            remaining, 1,
            "first DELETE must roll back when a later statement fails"
        );
    }

    fn parse_lines(lines: &[&str]) -> Vec<chat_parser::ChatMessage> {
        lines
            .iter()
            .filter_map(|l| chat_parser::parse_chat_line(l))
            .collect()
    }

    #[test]
    fn scan_identity_prefers_file_tz_offset() {
        // Raw slice with a login line carrying -05:00: identity resolves and
        // the file offset is captured for UTC conversion (backfill parity).
        // Tags come from `parse_chat_lines_tagged`: the login line itself
        // keeps the *previous* session (`None` here — it is an untagged
        // system message no identity-scoped arm touches); the gain line
        // after it carries the new session.
        let raw = "26-10-26 19:59:00\t**************************************** Logged In As Alice. Server Dreva. Timezone Offset -05:00:00.\n\
                   26-10-26 20:00:00\t[Status] Azyima has milked you.\n";
        let (at_line, fallback, tz) = scan_session_identity(raw, 2);
        assert_eq!(fallback.as_deref(), Some("Alice"));
        assert_eq!(tz, Some(-18000));
        assert_eq!(at_line.len(), 2);
        assert!(at_line[0].is_none());
        let id = at_line[1].as_ref().expect("gain line tagged");
        assert_eq!(id.character, "Alice");
        assert_eq!(id.server, "Dreva");
        // No login line: no identity, no offset — caller falls back to settings.
        let raw2 = "26-10-26 20:00:00\t[Status] Azyima has milked you.\n";
        let (at_line2, fallback2, tz2) = scan_session_identity(raw2, 1);
        assert_eq!(fallback2, None);
        assert_eq!(tz2, None);
        assert!(at_line2.iter().all(|s| s.is_none()));
    }

    #[test]
    fn scan_identity_json_marker_does_not_void_fallback() {
        // A `[JSON:*]` body mentioning the logout marker before the first
        // login must not void the fallback (same scoping as dispatch);
        // a real system logout still does.
        let raw = "26-03-09 05:04:00\t[JSON:PigeonReceived] {\"Title\": \"Gossip\", \"Body\": \"saw ******** Logged Out on the board\"}\n\
                   26-03-09 05:05:00\t**************************************** Logged In As Zenith. Server Dreva. Timezone Offset -07:00:00.\n";
        let (_, fallback, _) = scan_session_identity(raw, 2);
        assert_eq!(fallback.as_deref(), Some("Zenith"));

        let raw2 = "26-03-09 05:04:00\t**************************************** Logged Out.\n\
                    26-03-09 05:05:00\t**************************************** Logged In As Zenith. Server Dreva. Timezone Offset -07:00:00.\n";
        let (_, fallback2, _) = scan_session_identity(raw2, 2);
        assert_eq!(fallback2, None);
    }

    #[test]
    fn poop_events_pick_only_self_poops() {
        let messages = parse_lines(&[
            "26-08-10 20:42:54\t[Combat] TwinkleofToes: Poop on TwinkleofToes!",
            // Someone else's poop line (another character's log) — not ours.
            "26-08-10 20:45:00\t[Combat] OtherPerson: Poop on OtherPerson!",
            // Excluded-ish noise on the same channel: must not match.
            "26-08-10 20:46:00\t[Combat] TwinkleofToes: Collect Milk on TwinkleofToes!",
            "26-08-10 20:47:00\t[Combat] Boar #12345: Gore on TwinkleofToes! Dmg: 30 health, 0 armor",
            // Pooping on something other than yourself still counts.
            "26-08-11 21:03:00\t[Combat] TwinkleofToes: Poop on the Floor!",
            // Wrong channel, right text.
            "26-08-11 21:04:00\t[Guild] TwinkleofToes: Poop on TwinkleofToes!",
        ]);

        let events = poop_events_in_messages(&messages, "TwinkleofToes");
        assert_eq!(
            events,
            vec![
                (
                    "TwinkleofToes".to_string(),
                    "2026-08-10 20:42:54".to_string()
                ),
                ("the Floor".to_string(), "2026-08-11 21:03:00".to_string()),
            ]
        );
    }

    #[test]
    fn self_milk_events_convert_to_utc_rfc3339_and_stay_self_only() {
        let messages = parse_lines(&[
            // 20:14:16 local at -05:00 → 2026-10-13T01:14:16Z.
            "26-10-12 20:14:16\t[Combat] TwinkleofToes: Collect Milk on TwinkleofToes!",
            // Milking somebody else is not a self-milk.
            "26-10-12 20:20:00\t[Combat] TwinkleofToes: Collect Milk on Homer!",
            // Another player's line, and non-milk Combat noise.
            "26-10-12 20:21:00\t[Combat] OtherPlayer: Collect Milk on OtherPlayer!",
            "26-10-12 20:22:29\t[Combat] TwinkleofToes: Poop on TwinkleofToes!",
        ]);

        let events = self_milk_events_in_messages(&messages, "TwinkleofToes", -5 * 3600);
        assert_eq!(
            events,
            vec![(
                "TwinkleofToes".to_string(),
                "2026-10-13T01:14:16+00:00".to_string()
            )]
        );
    }

    #[test]
    fn milked_by_events_convert_to_utc_rfc3339() {
        let messages = parse_lines(&[
            // 22:07:13 local at -05:00 → 2026-10-25T03:07:13Z (the Azyima line).
            "26-10-24 22:07:13\t[Status] Azyima has milked you.",
            // Dotted/empty names fail closed via the shared normalizer.
            "26-10-24 22:08:00\t[Status] Someone. has milked you.",
            "26-10-24 22:09:00\t[Status]  has milked you.",
            // Wrong channel, right text.
            "26-10-24 22:10:00\t[Guild] Azyima has milked you.",
            // Status noise on the same channel.
            "26-10-24 22:11:00\t[Status] Bottle of Milk added to inventory.",
        ]);

        let events = milked_by_events_in_messages(&messages, -5 * 3600);
        assert_eq!(
            events,
            vec![(
                "Azyima".to_string(),
                "2026-10-25T03:07:13+00:00".to_string()
            )]
        );
    }

    #[test]
    fn ability_lines_in_file_prefilters_without_losing_matches() {
        let dir = temp_dir("glogger-ability-lines");
        let path = dir.join("prefilter.log");
        std::fs::write(
            &path,
            concat!(
                "**************************************** Logged In As Tufty. Server Dreva. Timezone Offset -05:00:00.\r\n",
                "26-10-12 20:14:16\t[Guild] Someone: hello there\r\n",
                "26-10-12 20:14:16\t[Combat] TwinkleofToes: Collect Milk on TwinkleofToes!\r\n",
                "26-10-12 20:14:20\t[Status] Bottle of Milk added to inventory.\r\n",
                "26-10-12 20:27:35\t[Combat] TwinkleofToes: Poop on TwinkleofToes!\r\n",
            ),
        )
        .unwrap();

        let (messages, file_offset) = ability_lines_in_file(
            &path,
            &[
                POOP_LINE_MARKER,
                SELF_MILK_LINE_MARKER,
                MILKED_BY_LINE_MARKER,
            ],
        )
        .unwrap();

        // The file's own offset travels with its lines — that, not today's
        // setting, is what makes a re-run reprocess the same instant.
        assert_eq!(file_offset, Some(-5 * 3600));

        // Only the two ability lines survive the pre-filter, and they come back
        // as real parsed messages: CRLF stripped, sender split out, time intact.
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].sender.as_deref(), Some("TwinkleofToes"));
        assert_eq!(messages[0].message, "Collect Milk on TwinkleofToes!");
        assert_eq!(
            format_db_timestamp(messages[0].timestamp),
            "2026-10-12 20:14:16"
        );
        assert_eq!(messages[1].message, "Poop on TwinkleofToes!");
    }

    #[test]
    fn ability_lines_in_file_without_a_login_line_reports_no_offset() {
        let dir = temp_dir("glogger-ability-lines");
        let path = dir.join("no-header.log");
        std::fs::write(
            &path,
            "26-10-12 20:27:35\t[Combat] TwinkleofToes: Poop on TwinkleofToes!\r\n",
        )
        .unwrap();

        let (messages, file_offset) = ability_lines_in_file(&path, &[POOP_LINE_MARKER]).unwrap();

        // Caller falls back to the settings offset for such files.
        assert_eq!(file_offset, None);
        assert_eq!(messages.len(), 1);
    }

    /// Opt-in diagnostic over the machine's real ChatLogs (path-dependent, so
    /// ignored by default — same convention as the survey replay tests):
    /// `cargo test --lib -- --ignored backfill_ability_history_smoke`.
    /// Honours `GLOGGER_CHAT_LOGS_DIR` / `GLOGGER_POOP_SMOKE_CHAR` /
    /// `GLOGGER_TZ_OFFSET_SECONDS`.
    #[test]
    #[ignore]
    fn backfill_ability_history_smoke() {
        let dir = match std::env::var("GLOGGER_CHAT_LOGS_DIR") {
            Ok(d) => PathBuf::from(d),
            Err(_) => {
                let Some(home) = std::env::var("USERPROFILE")
                    .or_else(|_| std::env::var("HOME"))
                    .ok()
                else {
                    eprintln!("smoke skipped: GLOGGER_CHAT_LOGS_DIR unset and no USERPROFILE/HOME");
                    return;
                };
                PathBuf::from(home).join("AppData/LocalLow/Elder Game/Project Gorgon/ChatLogs")
            }
        };
        if !dir.is_dir() {
            eprintln!(
                "smoke skipped: no chat logs dir at {} (set GLOGGER_CHAT_LOGS_DIR)",
                dir.display()
            );
            return;
        }
        let files = match chat_parser::get_chat_log_files(&dir) {
            Ok(files) => files,
            Err(e) => {
                eprintln!(
                    "smoke skipped: cannot list chat logs in {}: {e}",
                    dir.display()
                );
                return;
            }
        };
        if files.is_empty() {
            eprintln!("smoke skipped: no Chat-*.log files in {}", dir.display());
            return;
        }
        let character = std::env::var("GLOGGER_POOP_SMOKE_CHAR")
            .unwrap_or_else(|_| "TwinkleofToes".to_string());
        // Fallback only: every real archive file carries its own login line, so the
        // recorded instants must not depend on this value (asserted below).
        let fallback_tz: i32 = std::env::var("GLOGGER_TZ_OFFSET_SECONDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);

        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrations::run_migrations(&conn, None).unwrap();

        let scan = |conn: &rusqlite::Connection, fallback: i32, record: bool| {
            let mut poops = 0;
            let mut self_milks = 0;
            let mut milked_bys = 0;
            let mut instants: Vec<String> = Vec::new();
            for f in &files {
                // Same helper the command uses — exercises the byte-level
                // pre-filter and the per-file offset too.
                let (messages, file_offset) = ability_lines_in_file(
                    &f.file_path,
                    &[
                        POOP_LINE_MARKER,
                        SELF_MILK_LINE_MARKER,
                        MILKED_BY_LINE_MARKER,
                    ],
                )
                .unwrap();
                let file_tz = file_offset.unwrap_or(fallback);
                for (target, ts) in self_milk_events_in_messages(&messages, &character, file_tz) {
                    instants.push(ts.clone());
                    if record
                        && record_milking_event(
                            conn,
                            &character,
                            "Dreva",
                            &target,
                            "self_milked",
                            &ts,
                        )
                        .unwrap()
                    {
                        self_milks += 1;
                    }
                }
                for (milker, ts) in milked_by_events_in_messages(&messages, file_tz) {
                    if record
                        && record_milking_event(
                            conn,
                            &character,
                            "Dreva",
                            &milker,
                            "milked_by",
                            &ts,
                        )
                        .unwrap()
                    {
                        milked_bys += 1;
                    }
                }
                for (target, ts) in poop_events_in_messages(&messages, &character) {
                    if record && record_poop(conn, &character, "Dreva", &target, &ts).unwrap() {
                        poops += 1;
                    }
                }
            }
            (poops, self_milks, milked_bys, instants)
        };

        let (poops, self_milks, milked_bys, instants) = scan(&conn, fallback_tz, true);
        let stats =
            crate::db::game_state_commands::get_pooping_stats_for(&conn, &character, "Dreva")
                .unwrap();
        println!(
            "ability history smoke: {poops} poop(s) + {self_milks} self-milk(s) + {milked_bys} milked-by(s) over {} files; {character} total_poops={} days={} first={:?} last={:?}",
            files.len(),
            stats.total_poops,
            stats.days_pooped,
            stats.first_poop,
            stats.last_poop
        );
        assert!(poops > 0, "expected poops in the archived chat logs");
        assert!(
            self_milks > 0,
            "expected self-milks in the archived chat logs"
        );
        assert!(
            milked_bys > 0,
            "expected milked-by events in the archived chat logs"
        );
        assert_eq!(stats.total_poops as usize, poops);
        let second_pass = scan(&conn, fallback_tz, true);
        assert_eq!(
            (second_pass.0, second_pass.1, second_pass.2),
            (0, 0, 0),
            "second pass must record nothing new (ON CONFLICT DO NOTHING on both tables)"
        );

        // The self-milk instants are a function of the *logs*, not of the current
        // timezone setting: converting with a wildly different fallback offset must
        // yield byte-identical instants (every archive file has its own login line).
        assert_eq!(
            scan(&conn, fallback_tz + 7 * 3600, false).3,
            instants,
            "self-milk instants must not depend on the settings offset"
        );
    }

    #[test]
    fn scan_offsets_mirror_parse() {
        // Mirror agreement: `scan_source_line_ids` aligns 1:1 with
        // `parse_chat_lines` — same count, and each id's offset points at
        // the raw line that started the message. Fixture covers an orphan
        // continuation, empties, a folded continuation, a timestamped-but-
        // unparseable line, byte-identical duplicate loot lines, and a
        // CRLF line.
        let orphan = "orphan continuation with no message yet";
        let l0 = "26-03-09 05:01:46\t[Status] Fluorite x5 added to inventory.";
        let l1 = "";
        let l2 = "still talking here";
        let l3 = "26-03-09 05:02:00\t[Status";
        let l4 = "26-03-09 05:02:01\t[Status] Fluorite x5 added to inventory.";
        let l5 = "26-03-09 05:02:02\t[Guild] Bob: hi\r";
        let raw = format!("{orphan}\n{l0}\n{l1}\n{l2}\n{l3}\n{l4}\n{l5}\n");
        assert!(
            crate::chat_parser::is_timestamped_line(l3),
            "l3 must exercise the timestamped branch"
        );
        let parsed = crate::chat_parser::parse_chat_lines(&raw);
        // orphan skipped, l0 (+folded l2), l3 skipped, l4, l5.
        assert_eq!(parsed.len(), 3);
        assert!(
            parsed[0].message.contains("still talking here"),
            "l2 folds into l0"
        );
        let ids = scan_source_line_ids(&raw, 1000, "Chat-26-03-09.log", parsed.len());
        let o0 = 1000 + orphan.len() as u64 + 1;
        let o4 = o0
            + l0.len() as u64
            + 1
            + l1.len() as u64
            + 1
            + l2.len() as u64
            + 1
            + l3.len() as u64
            + 1;
        let o5 = o4 + l4.len() as u64 + 1;
        assert_eq!(
            ids,
            vec![
                Some(format!("Chat-26-03-09.log:{o0}")),
                Some(format!("Chat-26-03-09.log:{o4}")),
                Some(format!("Chat-26-03-09.log:{o5}")),
            ]
        );
        // Byte-exact past the CRLF line: the offset lands on the `\r`-free
        // line start, measured in raw bytes.
        let raw_bytes = raw.as_bytes();
        assert_eq!(
            &raw_bytes[o5 as usize - 1000..o5 as usize - 1000 + 10],
            b"26-03-09 0"
        );
    }

    #[test]
    fn scan_dispatch_splits_genuine_same_second_duplicates() {
        // Production-shaped scan path: two byte-identical loot lines in one
        // window, ids built by `scan_source_line_ids` exactly as the scan
        // commands build them, dispatched through `run_scan_dispatch`.
        // Genuine duplicates yield two ledger rows; re-running the same
        // window with the same ids stays stable (rescan-safe).
        let db_guard = TempDbGuard::new("glogger_scan_dup_test");
        let settings_dir = temp_dir("glogger_scan_dup_settings");
        let db_pool =
            crate::db::init_pool(db_guard.path().to_path_buf(), Some(0)).expect("init pool");
        let settings =
            crate::settings::SettingsManager::new(settings_dir.to_path_buf()).expect("settings");
        let game_data: GameDataState = std::sync::Arc::new(tauri::async_runtime::RwLock::new(
            crate::game_data::GameData::empty(),
        ));
        // Fresh timestamp: scan paths skip provisional rows already past
        // the link-up window, so a pinned old date would write nothing.
        let ts = Timestamp::now()
            .to_zoned_datetime(TimeZone::UTC)
            .datetime()
            .strftime("%y-%m-%d %H:%M:%S")
            .to_string();
        let line = format!("{ts}\t[Status] Toxic Sludge added to inventory.");
        let raw_text = format!("{line}\n{line}\n");
        let local_messages = crate::chat_parser::parse_chat_lines(&raw_text);
        assert_eq!(
            local_messages.len(),
            2,
            "identical lines parse as two messages"
        );
        let utc_messages = local_messages.clone();
        let file_name = "Chat-26-11-17.log";
        let ids = scan_source_line_ids(&raw_text, 0, file_name, local_messages.len());
        assert_ne!(ids[0], ids[1], "identical lines carry different offsets");
        let id = DispatchIdentity {
            character: "Alice".to_string(),
            server: "Dreva".to_string(),
        };
        let session_at_line = vec![Some(id.clone()), Some(id)];
        let run = || {
            run_scan_dispatch(
                &db_pool,
                &settings,
                &game_data,
                None,
                &utc_messages,
                &local_messages,
                &session_at_line,
                &ids,
                Some("Alice"),
                Some("Dreva"),
                &[],
            )
        };
        run();
        let count: i64 = db_pool
            .get()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM item_transactions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            count, 2,
            "genuine duplicates keep two ledger rows on the scan path"
        );
        run();
        let count: i64 = db_pool
            .get()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM item_transactions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2, "re-scanning the same window stays stable");
    }
}

// ── Specta schema export (shared schema contract) ───────────────
// `chat` IPC payload shapes derive `specta::Type` so
// `src/types/chat.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test chat_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<ScanProgress>()
        .register::<ScanResult>()
        .register::<AbilityHistoryBackfillResult>()
        .register::<ChannelStat>()
        .register::<crate::db::chat_commands::ChatPage>()
        .register::<crate::db::chat_commands::ChatSeekWindow>()
        .register::<crate::chat_status_parser::ChatStatusEvent>()
        .register::<crate::chat_combat_parser::ChatCombatEvent>()
        .register::<crate::chat_resuscitate_parser::ChatResuscitateEvent>()
        .register::<crate::watch_rules::WatchRuleTriggered>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/chat.specta.ts` must equal
    /// what `export_bindings` derives from the `chat` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test chat_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_chat_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/types/chat.specta.ts",);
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
