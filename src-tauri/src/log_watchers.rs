use crate::chat_parser::{
    ChatMessage, line_starts_tagged_message, parse_chat_line, parse_chat_lines_tagged,
    parse_chat_login_line,
};
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

/// Current UTC time as a civil datetime for watcher-synthesized markers.
fn utc_now() -> DateTime {
    Timestamp::now().to_zoned_datetime(TimeZone::UTC).datetime()
}
/// Log file watching infrastructure
///
/// This module provides the core abstractions for watching and parsing log files.
/// It includes:
/// - LogFileWatcher trait for unified file watching
/// - PlayerLogWatcher for monitoring Player.log
/// - ChatLogWatcher for monitoring chat log files
use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::PathBuf;

/// Type alias for pattern matcher functions
/// Takes a line and returns an optional LogEvent if the pattern matches
pub type PatternMatcher = fn(&str, &mut PlayerLogWatcher) -> Option<LogEvent>;

/// Events that can be emitted by log file watchers
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum LogEvent {
    /// Chat message parsed, tagged with the login session that produced it
    /// (`None` while no login line has been seen yet — mid-session resume
    /// from a stored byte offset: the caller falls back to the drain identity
    /// instead of dropping the gain), plus the byte offset of the line's
    /// first byte in its file. Offsets are per-OCCURRENCE: two
    /// byte-identical lines share one stored raw row but carry different
    /// offsets, so the ledger guards can separate genuine same-second
    /// duplicates from replays.
    ChatMessage(ChatMessage, Option<crate::chat_parser::ChatSessionTag>, u64),
    /// Character logged in
    CharacterLogin {
        character_name: String,
        timestamp: DateTime,
        area: Option<String>,
        /// Server from the login line itself. Chat markers declare it
        /// (`Logged In As X. Server Y`); Player.log lines carry no server,
        /// so player-sourced logins set this to None and handlers must fall
        /// back to ambient identity — never persist a guessed server.
        server_name: Option<String>,
    },

    /// Character logged out
    CharacterLogout {
        character_name: String,
        timestamp: DateTime,
    },

    /// Chat log file path announced
    ChatLogPath {
        path: String,
        /// UTC detection timestamp
        timestamp: DateTime,
    },

    /// Area transition detected
    AreaTransition {
        area: String,
        /// UTC detection timestamp
        timestamp: DateTime,
    },

    /// Survey completed
    SurveyCompleted {
        survey_type: String,
        quality: Option<u32>,
        timestamp: DateTime,
    },

    /// XP gained
    XpGained {
        skill: String,
        amount: u32,
        timestamp: DateTime,
    },

    /// Item looted
    ItemLooted {
        item_name: String,
        quantity: u32,
        timestamp: DateTime,
    },

    /// Server detected from chat log login line
    ServerDetected {
        server_name: String,
        character_name: String,
        /// Timezone offset in seconds from UTC (e.g., -25200 for -07:00:00)
        timezone_offset_seconds: Option<i32>,
    },

    /// Generic log line that wasn't parsed
    Unparsed { line: String, timestamp: DateTime },
}

/// Trait for watching and parsing log files
pub trait LogFileWatcher {
    /// Start watching the log file
    fn start(&mut self) -> Result<(), String>;

    /// Stop watching the log file
    fn stop(&mut self);

    /// Poll the file for new content and return parsed events
    fn poll(&mut self) -> Result<Vec<LogEvent>, String>;

    /// Get the current file position
    fn get_position(&self) -> u64;

    /// True if the last `poll` detected a truncation/rotation and reset the
    /// in-memory position — the caller must persist the reset (force) so the
    /// stored cursor doesn't keep the stale larger offset.
    fn position_was_reset(&self) -> bool;

    /// Caller acknowledged the reset (persisted force_position) — clear flag.
    fn clear_position_reset(&mut self);

    /// Check if the watcher is currently active
    fn is_active(&self) -> bool;
}

/// Watcher for Player.log - the master log file
pub struct PlayerLogWatcher {
    file_path: PathBuf,
    current_position: u64,
    /// Set when poll detects truncation/rotation; cleared by the caller
    /// after persisting the forced reset.
    position_reset: bool,
    active: bool,
    active_character: Option<String>,
    current_chat_log: Option<PathBuf>,
    pattern_matchers: Vec<PatternMatcher>,
    /// When true, raw lines are buffered for debug capture.
    capture_raw_lines: bool,
    raw_lines_buffer: Vec<String>,
}

impl PlayerLogWatcher {
    /// Create a new PlayerLogWatcher with default pattern matchers
    pub fn new(file_path: PathBuf) -> Self {
        let mut watcher = Self {
            file_path,
            current_position: 0,
            position_reset: false,
            active: false,
            active_character: None,
            current_chat_log: None,
            pattern_matchers: Vec::new(),
            capture_raw_lines: false,
            raw_lines_buffer: Vec::new(),
        };

        watcher.register_core_patterns();
        watcher
    }

    /// Create from existing position (resume from database)
    pub fn from_position(file_path: PathBuf, position: u64) -> Self {
        let mut watcher = Self {
            file_path,
            current_position: position,
            position_reset: false,
            active: false,
            active_character: None,
            current_chat_log: None,
            pattern_matchers: Vec::new(),
            capture_raw_lines: false,
            raw_lines_buffer: Vec::new(),
        };

        watcher.register_core_patterns();
        watcher
    }

    /// Register a custom pattern matcher
    pub fn register_pattern(&mut self, matcher: PatternMatcher) {
        self.pattern_matchers.push(matcher);
    }

    /// Register the core patterns that are always active
    fn register_core_patterns(&mut self) {
        self.register_pattern(match_character_login);
        self.register_pattern(match_chat_log_path);
        self.register_pattern(match_area_transition);
    }

    /// Get the currently active character name
    pub fn get_active_character(&self) -> Option<&str> {
        self.active_character.as_deref()
    }

    /// Seed the active character from a previously saved session.
    /// Used when resuming from a saved log position so we know who was
    /// playing even if no new login line appears.
    pub fn set_active_character(&mut self, name: String) {
        self.active_character = Some(name);
    }

    /// Get the current chat log path
    pub fn get_chat_log_path(&self) -> Option<&PathBuf> {
        self.current_chat_log.as_ref()
    }

    /// Enable or disable raw line capture for debug purposes.
    pub fn set_capture_raw_lines(&mut self, enabled: bool) {
        self.capture_raw_lines = enabled;
        if !enabled {
            self.raw_lines_buffer.clear();
        }
    }

    /// Drain all buffered raw lines captured since the last drain.
    pub fn drain_raw_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.raw_lines_buffer)
    }

    /// Get the full file path (batch key for the player retry cap).
    pub fn get_file_path(&self) -> &PathBuf {
        &self.file_path
    }

    /// Rewind the in-memory cursor so the next `poll` replays bytes it
    /// already consumed (player drain: the `ChatLogPath` switch failed
    /// after `poll` advanced past the tail). Backward-only — a target at
    /// or past the cursor is ignored, so a stale batch start can never
    /// skip live bytes. Never touches the persisted cursor (the caller
    /// persists on success) or the rotation flag.
    pub fn rewind_to(&mut self, position: u64) {
        if position < self.current_position {
            self.current_position = position;
        }
    }

    /// Fingerprint of the file's first 512 bytes for the player retry key
    /// (P2: rotation reuses the path at offset 0, so path+offset alone
    /// aliases a new file's batch onto the old file's retry count).
    /// Same bytes hash the same: a replaced file with different content
    /// re-keys, while same-file appends leave the prefix untouched so a
    /// poison batch still accumulates toward the skip-ahead cap while
    /// the log grows. `None` (open/read failed) degrades to the
    /// path+offset key — same as before this helper existed.
    pub fn prefix_fingerprint(&self) -> Option<u64> {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        use std::io::Read;
        let file = std::fs::File::open(&self.file_path).ok()?;
        let mut buf = Vec::new();
        file.take(512).read_to_end(&mut buf).ok()?;
        let mut hasher = DefaultHasher::new();
        buf.hash(&mut hasher);
        Some(hasher.finish())
    }

    /// Parse a single line from Player.log
    fn parse_line(&mut self, line: &str) -> Option<LogEvent> {
        let matchers = self.pattern_matchers.clone();

        for matcher in matchers {
            if let Some(event) = matcher(line, self) {
                return Some(event);
            }
        }

        None
    }
}

// ============================================================
// Core Pattern Matchers
// ============================================================

/// Match a Player.log character login line, recording the character as active.
///
/// Current clients write `Logged in as character <Name>. Time UTC=MM/DD/YYYY
/// HH:MM:SS. Timezone Offset …` — parsed by
/// [`crate::parsers::parse_player_log_login_line`], which also yields the
/// session's own UTC instant. Older clients bracketed the name
/// (`Logged in as character [<Name>]`) and declared no time; that form still
/// matches, with the event carrying the ingest time.
fn match_character_login(line: &str, watcher: &mut PlayerLogWatcher) -> Option<LogEvent> {
    if let Some((character_name, utc)) = crate::parsers::parse_player_log_login_line(line) {
        watcher.active_character = Some(character_name.clone());
        return Some(LogEvent::CharacterLogin {
            character_name,
            timestamp: utc,
            area: None,
            server_name: None,
        });
    }

    if let Some(start) = line.find("Logged in as character [")
        && let Some(end) = line[start..].find(']')
    {
        let name_start = start + "Logged in as character [".len();
        let name_end = start + end;
        let character_name = line[name_start..name_end].to_string();

        watcher.active_character = Some(character_name.clone());

        return Some(LogEvent::CharacterLogin {
            character_name,
            timestamp: utc_now(),
            area: None,
            server_name: None,
        });
    }
    None
}

/// Match chat log path announcement: "Logging chat to C:/Users/.../ChatLogs/Chat-26-03-06.log"
fn match_chat_log_path(line: &str, watcher: &mut PlayerLogWatcher) -> Option<LogEvent> {
    if let Some(start) = line.find("Logging chat to ") {
        let path_start = start + "Logging chat to ".len();
        let path = line[path_start..].trim().to_string();

        watcher.current_chat_log = Some(PathBuf::from(&path));

        return Some(LogEvent::ChatLogPath {
            path,
            timestamp: utc_now(),
        });
    }
    None
}

/// Match area transition: "LOADING LEVEL AreaCasino"
fn match_area_transition(line: &str, _watcher: &mut PlayerLogWatcher) -> Option<LogEvent> {
    if let Some(start) = line.find("LOADING LEVEL ") {
        let area_start = start + "LOADING LEVEL ".len();
        let area = line[area_start..].trim().to_string();

        return Some(LogEvent::AreaTransition {
            area,
            timestamp: utc_now(),
        });
    }
    None
}

impl LogFileWatcher for PlayerLogWatcher {
    fn start(&mut self) -> Result<(), String> {
        if !self.file_path.exists() {
            return Err(format!("Player.log not found at {:?}", self.file_path));
        }

        self.active = true;
        Ok(())
    }

    fn stop(&mut self) {
        self.active = false;
    }

    fn poll(&mut self) -> Result<Vec<LogEvent>, String> {
        use std::io::Read;

        if !self.active {
            return Ok(Vec::new());
        }

        let mut file =
            File::open(&self.file_path).map_err(|e| format!("Failed to open Player.log: {}", e))?;

        let file_size = file
            .metadata()
            .map_err(|e| format!("Failed to get Player.log metadata: {}", e))?
            .len();

        // Detect file truncation / rotation (e.g. game restart creates a new Player.log)
        if file_size < self.current_position {
            eprintln!(
                "[player-poll] Player.log was rotated (size {} < position {}), resetting to beginning",
                file_size, self.current_position
            );
            self.current_position = 0;
            self.position_reset = true;
        }

        if self.current_position >= file_size {
            return Ok(Vec::new());
        }

        file.seek(SeekFrom::Start(self.current_position))
            .map_err(|e| format!("Failed to seek in Player.log: {}", e))?;

        let mut content = Vec::new();
        file.read_to_end(&mut content)
            .map_err(|e| format!("Failed to read Player.log: {}", e))?;

        // Only advance position to the last complete line. If the file doesn't
        // end with a newline the final partial line is left for the next poll.
        let usable_len = match content.iter().rposition(|&b| b == b'\n') {
            Some(pos) => pos + 1,
            None => {
                // No newline found — entire read is a partial line, skip for now
                return Ok(Vec::new());
            }
        };

        self.current_position += usable_len as u64;
        let content_str = String::from_utf8_lossy(&content[..usable_len]);

        let mut events = Vec::new();
        for line_content in content_str.lines() {
            // Buffer raw line for debug capture if enabled
            if self.capture_raw_lines {
                self.raw_lines_buffer.push(line_content.to_string());
            }

            if let Some(event) = self.parse_line(line_content) {
                events.push(event);
            }
        }

        Ok(events)
    }

    fn get_position(&self) -> u64 {
        self.current_position
    }

    fn position_was_reset(&self) -> bool {
        self.position_reset
    }

    /// Caller acknowledged the reset (persisted force_position) — clear flag.
    fn clear_position_reset(&mut self) {
        self.position_reset = false;
    }

    fn is_active(&self) -> bool {
        self.active
    }
}

/// Watcher for chat log files
///
/// Chat logs are daily files (Chat-YY-MM-DD.log) that span multiple play sessions.
/// They contain login/logout markers: `******** Logged In As [Name]` / `******** Logged Out`
///
/// This watcher handles:
/// - Session tracking within daily files
/// - Message parsing (all channels — filtering is handled downstream)
/// - Position tracking for incremental reads
pub struct ChatLogWatcher {
    file_path: PathBuf,
    current_position: u64,
    /// Set when poll detects truncation/rotation; cleared by the caller
    /// after persisting the forced reset.
    position_reset: bool,
    active: bool,
    player_name: Option<String>,
    current_session_start: Option<DateTime>,
    /// Timezone offset (seconds east of UTC) learned from the session's
    /// login line, used to convert marker line timestamps to UTC. Seeded
    /// from persisted settings when resuming mid-session.
    timezone_offset_seconds: Option<i32>,
    /// Manual user override; takes precedence over the login line's offset
    /// (mirrors coordinator chat-timestamp conversion).
    manual_timezone_override: Option<i32>,
    /// When true, raw lines are buffered for debug capture.
    capture_raw_lines: bool,
    raw_lines_buffer: Vec<String>,
}

impl ChatLogWatcher {
    /// Create a new ChatLogWatcher
    pub fn new(file_path: PathBuf) -> Self {
        Self {
            file_path,
            current_position: 0,
            position_reset: false,
            active: false,
            player_name: None,
            current_session_start: None,
            timezone_offset_seconds: None,
            manual_timezone_override: None,
            capture_raw_lines: false,
            raw_lines_buffer: Vec::new(),
        }
    }

    /// Create from existing position (resume from database)
    pub fn from_position(file_path: PathBuf, position: u64) -> Self {
        Self {
            file_path,
            current_position: position,
            position_reset: false,
            active: false,
            player_name: None,
            current_session_start: None,
            timezone_offset_seconds: None,
            manual_timezone_override: None,
            capture_raw_lines: false,
            raw_lines_buffer: Vec::new(),
        }
    }

    /// Set the player name for this chat log
    pub fn set_player_name(&mut self, name: String) {
        self.player_name = Some(name);
    }

    /// Get the session start time
    #[allow(dead_code)]
    pub fn get_session_start(&self) -> Option<DateTime> {
        self.current_session_start
    }

    /// Seed the session timezone offset from persisted settings (resume).
    pub fn set_timezone_offset_seconds(&mut self, offset: Option<i32>) {
        self.timezone_offset_seconds = offset;
    }

    /// Track the user's manual timezone override (mirrors coordinator conversion).
    pub fn set_manual_timezone_override(&mut self, offset: Option<i32>) {
        self.manual_timezone_override = offset;
    }

    /// Convert a session-marker line's local timestamp to UTC using the same
    /// offset rules as `ChatMessage` rows; falls back to poll time only when
    /// no offset is known.
    fn session_marker_timestamp(&self, line: &str, line_offset: Option<i32>) -> DateTime {
        let Some(local) = parse_chat_line(line).map(|msg| msg.timestamp) else {
            return utc_now();
        };
        let Some(offset) = self
            .manual_timezone_override
            .or(line_offset)
            .or(self.timezone_offset_seconds)
        else {
            return utc_now();
        };
        crate::parsers::chat_local_to_utc(local, offset)
    }

    /// Get the file name (just the filename component, not the full path)
    pub fn get_file_name(&self) -> &str {
        self.file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
    }

    /// Get the full file path
    pub fn get_file_path(&self) -> &PathBuf {
        &self.file_path
    }

    /// Enable or disable raw line capture for debug purposes.
    pub fn set_capture_raw_lines(&mut self, enabled: bool) {
        self.capture_raw_lines = enabled;
        if !enabled {
            self.raw_lines_buffer.clear();
        }
    }

    /// Drain all buffered raw lines captured since the last drain.
    pub fn drain_raw_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.raw_lines_buffer)
    }

    /// Rewind the in-memory cursor so the next `poll` replays bytes it
    /// already consumed (D5-47: the raw-batch insert failed after `poll`
    /// advanced past the tail). Backward-only — a target at or past the
    /// cursor is ignored, so a stale batch start can never skip live
    /// bytes. Never touches the persisted cursor (the caller persists on
    /// success) or the rotation flag. Watcher session state
    /// (`player_name`) re-derives from the replayed markers, so no
    /// snapshot is needed.
    pub fn rewind_to(&mut self, position: u64) {
        if position < self.current_position {
            self.current_position = position;
        }
    }

    /// Check a line for session markers (login/logout).
    /// Returns a vec of LogEvents if the line is a session marker.
    fn check_session_marker(&mut self, line: &str) -> Vec<LogEvent> {
        let mut events = Vec::new();

        // Check for login marker using the chat login line parser
        // Format: "******** Logged In As Zenith. Server Dreva. Timezone Offset -07:00:00."
        if let Some(info) = parse_chat_login_line(line) {
            let timestamp = self.session_marker_timestamp(line, info.timezone_offset_seconds);
            if let Some(offset) = info.timezone_offset_seconds {
                self.timezone_offset_seconds = Some(offset);
            }
            self.player_name = Some(info.character_name.clone());
            self.current_session_start = Some(timestamp);

            events.push(LogEvent::ServerDetected {
                server_name: info.server_name.clone(),
                character_name: info.character_name.clone(),
                timezone_offset_seconds: info.timezone_offset_seconds,
            });

            events.push(LogEvent::CharacterLogin {
                character_name: info.character_name,
                timestamp,
                area: None,
                server_name: Some(info.server_name),
            });

            return events;
        }

        // Check for logout marker: ******** Logged Out. Gated on the
        // parser's strict shape (parsed system non-JSON record carrying
        // the marker) — the same condition `parse_chat_lines_tagged`
        // uses to close the session. A bare `contains` also fires on
        // player chat quoting the marker, JSON bodies, and continuation
        // lines; those spurious events were inert until the drain grew a
        // CharacterLogout arm, which clears the live identity.
        match parse_chat_line(line) {
            Some(m)
                if m.is_system
                    && m.json_type.is_none()
                    && m.message.contains("******** Logged Out") =>
            {
                if let Some(player) = &self.player_name {
                    let timestamp = self.session_marker_timestamp(line, None);
                    events.push(LogEvent::CharacterLogout {
                        character_name: player.clone(),
                        timestamp,
                    });
                    self.current_session_start = None;
                }
            }
            _ => {}
        }

        events
    }
}

impl LogFileWatcher for ChatLogWatcher {
    fn start(&mut self) -> Result<(), String> {
        if !self.file_path.exists() {
            return Err(format!("Chat log not found at {:?}", self.file_path));
        }

        self.active = true;
        Ok(())
    }

    fn stop(&mut self) {
        self.active = false;
    }

    fn poll(&mut self) -> Result<Vec<LogEvent>, String> {
        use std::io::Read;

        if !self.active {
            return Ok(Vec::new());
        }

        let mut file =
            File::open(&self.file_path).map_err(|e| format!("Failed to open chat log: {}", e))?;

        let file_size = file
            .metadata()
            .map_err(|e| format!("Failed to get file metadata: {}", e))?
            .len();

        // Handle file shrink (game recreated file)
        if self.current_position > file_size {
            self.current_position = 0;
            self.position_reset = true;
        }

        if self.current_position >= file_size {
            return Ok(Vec::new());
        }

        file.seek(SeekFrom::Start(self.current_position))
            .map_err(|e| format!("Failed to seek in chat log: {}", e))?;

        let mut content = Vec::new();
        file.read_to_end(&mut content)
            .map_err(|e| format!("Failed to read chat log: {}", e))?;

        // Only advance position to the last complete line to avoid reading
        // a partial line if the game is mid-write.
        let usable_len = match content.iter().rposition(|&b| b == b'\n') {
            Some(pos) => pos + 1,
            None => {
                // No newline found — entire read is a partial line, skip for now
                return Ok(Vec::new());
            }
        };

        self.current_position += usable_len as u64;

        let content_str = String::from_utf8_lossy(&content[..usable_len]);

        // Buffer raw lines for debug capture if enabled
        if self.capture_raw_lines {
            for line in content_str.lines() {
                self.raw_lines_buffer.push(line.to_string());
            }
        }

        let lines: Vec<&str> = content_str.lines().collect();
        // Byte offset of each line's first byte, file-absolute: the batch
        // started at `batch_start`, and segments split on `\n` (a trailing
        // `\r` stays inside its segment, so CRLF and LF both measure
        // exactly). The batch ends at a `\n`, so segments align 1:1 with
        // `lines` — per-OCCURRENCE identity even for byte-identical lines.
        let batch_start = self.current_position - usable_len as u64;
        let mut line_starts: Vec<u64> = Vec::with_capacity(lines.len());
        {
            let mut pos = batch_start;
            for segment in content[..usable_len].split_inclusive(|&b| b == b'\n') {
                line_starts.push(pos);
                pos += segment.len() as u64;
            }
        }
        if line_starts.len() != lines.len() {
            eprintln!(
                "[chat-poll] line offset mirror drift in {:?} @{}: {} byte segments vs {} str lines; offsets fall back to batch start",
                self.file_path,
                batch_start,
                line_starts.len(),
                lines.len()
            );
        }
        debug_assert_eq!(
            line_starts.len(),
            lines.len(),
            "byte split and str::lines disagree on line count"
        );

        // Pre-scan: the index of the last login line. Reading from position
        // 0 the file holds every historical login — only the most recent
        // marker survives the collapse below. Pure scan: no watcher state
        // moves here.
        let mut last_login_idx: Option<usize> = None;
        for (idx, line) in lines.iter().enumerate() {
            if parse_chat_login_line(line).is_some() {
                last_login_idx = Some(idx);
            }
        }

        // The tagged message stream in file order, consumed line by line
        // below (`line_starts_tagged_message` mirrors its push conditions).
        let tagged = parse_chat_lines_tagged(&content_str);
        let mut tagged_iter = tagged.into_iter();

        let mut events = Vec::new();
        // Predicate hits with a dry stream: today's mirrors agree, so this
        // stays zero — counted only to make a future desync release-visible.
        let mut tagged_dropped = 0usize;

        // One ordered pass: markers at their file position (watcher session
        // state mutates in file order too), each followed by that line's own
        // message. Leading untagged lines stay ahead of the login marker,
        // so the drain resolves them against the pre-batch identity;
        // trailing post-logout lines stay behind the logout, so they see
        // the cleared identity instead of the stale session.
        for (idx, line) in lines.iter().enumerate() {
            let marker_events = self.check_session_marker(line);
            let collapsed = marker_events
                .iter()
                .any(|e| matches!(e, LogEvent::CharacterLogin { .. }))
                && Some(idx) != last_login_idx;
            // A collapsed login still advanced the watcher session state
            // above (which session a logout names); only its events are dropped.
            if !collapsed {
                events.extend(marker_events);
            }
            if line_starts_tagged_message(line) {
                if let Some((msg, session)) = tagged_iter.next() {
                    // Misalignment degrades to the batch start (shared id =
                    // collapse, the safe direction), never a fresh id.
                    let offset = line_starts.get(idx).copied().unwrap_or(batch_start);
                    events.push(LogEvent::ChatMessage(msg, session, offset));
                } else {
                    // Same outcome as before (message dropped), now counted
                    // for the release-visible drift log below.
                    tagged_dropped += 1;
                }
            }
        }
        let tagged_surplus = tagged_iter.count();
        if tagged_dropped > 0 || tagged_surplus > 0 {
            eprintln!(
                "[chat-poll] tagged mirror drift in {:?} @{}: {} predicate hits dropped, {} surplus stream items over {} lines",
                self.file_path,
                batch_start,
                tagged_dropped,
                tagged_surplus,
                lines.len()
            );
        }
        debug_assert_eq!(
            tagged_dropped, 0,
            "predicate fired with no tagged message left"
        );
        debug_assert_eq!(
            tagged_surplus, 0,
            "tagged message stream outlived its lines"
        );

        Ok(events)
    }

    fn get_position(&self) -> u64 {
        self.current_position
    }

    fn position_was_reset(&self) -> bool {
        self.position_reset
    }

    /// Caller acknowledged the reset (persisted force_position) — clear flag.
    fn clear_position_reset(&mut self) {
        self.position_reset = false;
    }

    fn is_active(&self) -> bool {
        self.active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat_parser::parse_chat_lines;

    #[test]
    fn test_parse_character_login() {
        let mut watcher = PlayerLogWatcher::new(PathBuf::from("test.log"));

        // Current client: un-bracketed name plus the session's declared UTC time.
        let event = watcher.parse_line(
            "[22:43:41] Logged in as character TestCharacter. Time UTC=10/14/2026 22:43:41. Timezone Offset -05:00:00",
        );
        assert!(event.is_some());

        if let Some(LogEvent::CharacterLogin {
            character_name,
            timestamp,
            ..
        }) = event
        {
            assert_eq!(character_name, "TestCharacter");
            assert_eq!(
                timestamp.strftime("%Y-%m-%d %H:%M:%S").to_string(),
                "2026-10-14 22:43:41"
            );
        } else {
            panic!("Expected CharacterLogin event");
        }

        assert_eq!(watcher.get_active_character(), Some("TestCharacter"));

        // Older clients bracketed the name and declared no time.
        let mut watcher = PlayerLogWatcher::new(PathBuf::from("test.log"));
        let event = watcher.parse_line("Logged in as character [TestCharacter]");
        assert!(event.is_some());

        if let Some(LogEvent::CharacterLogin { character_name, .. }) = event {
            assert_eq!(character_name, "TestCharacter");
        } else {
            panic!("Expected CharacterLogin event");
        }

        assert_eq!(watcher.get_active_character(), Some("TestCharacter"));
    }

    #[test]
    fn test_parse_chat_log_path() {
        let mut watcher = PlayerLogWatcher::new(PathBuf::from("test.log"));

        let event = watcher.parse_line("Logging chat to C:/Users/Test/ChatLogs/Chat-26-03-06.log");
        assert!(event.is_some());

        if let Some(LogEvent::ChatLogPath { path, .. }) = event {
            assert_eq!(path, "C:/Users/Test/ChatLogs/Chat-26-03-06.log");
        } else {
            panic!("Expected ChatLogPath event");
        }

        assert!(watcher.get_chat_log_path().is_some());
    }

    #[test]
    fn test_parse_area_transition() {
        let mut watcher = PlayerLogWatcher::new(PathBuf::from("test.log"));

        let event = watcher.parse_line("LOADING LEVEL AreaCasino");
        assert!(event.is_some());

        if let Some(LogEvent::AreaTransition { area, .. }) = event {
            assert_eq!(area, "AreaCasino");
        } else {
            panic!("Expected AreaTransition event");
        }
    }

    #[test]
    fn test_chat_login_marker() {
        let mut watcher = ChatLogWatcher::new(PathBuf::from("test.log"));

        // Use the actual chat log format
        let events = watcher.check_session_marker("26-03-22 18:12:49\t**************************************** Logged In As TestCharacter. Server Dreva. Timezone Offset -07:00:00.");
        assert_eq!(events.len(), 2);

        // First event: ServerDetected
        if let LogEvent::ServerDetected {
            server_name,
            character_name,
            timezone_offset_seconds,
        } = &events[0]
        {
            assert_eq!(server_name, "Dreva");
            assert_eq!(character_name, "TestCharacter");
            assert_eq!(*timezone_offset_seconds, Some(-25200)); // -07:00:00
        } else {
            panic!("Expected ServerDetected event, got {:?}", events[0]);
        }

        // Second event: CharacterLogin carries the marker's own server so the
        // handler never persists ambient (possibly stale) active_server, and
        // its timestamp comes from the log line converted with the declared
        // timezone offset (18:12:49 -07:00 -> 2026-03-23 01:12:49 UTC).
        if let LogEvent::CharacterLogin {
            character_name,
            server_name,
            timestamp,
            ..
        } = &events[1]
        {
            assert_eq!(character_name, "TestCharacter");
            assert_eq!(server_name.as_deref(), Some("Dreva"));
            assert_eq!(
                crate::time_utils::format_db_timestamp(*timestamp),
                "2026-03-23 01:12:49"
            );
        } else {
            panic!("Expected CharacterLogin event, got {:?}", events[1]);
        }

        assert_eq!(watcher.player_name, Some("TestCharacter".to_string()));
        assert!(watcher.current_session_start.is_some());
    }

    #[test]
    fn test_chat_logout_marker() {
        let mut watcher = ChatLogWatcher::new(PathBuf::from("test.log"));
        watcher.player_name = Some("TestCharacter".to_string());

        // Real logout line: timestamped system record carrying the marker.
        let events = watcher.check_session_marker(
            "26-03-09 05:05:00\t**************************************** Logged Out",
        );
        assert_eq!(events.len(), 1);

        if let LogEvent::CharacterLogout { character_name, .. } = &events[0] {
            assert_eq!(character_name, "TestCharacter");
        } else {
            panic!("Expected CharacterLogout event");
        }

        assert!(watcher.current_session_start.is_none());

        // Quoted marker in player chat, JSON body, and untimestamped
        // continuation lines are not logouts: no event, session untouched.
        watcher.current_session_start = Some(utc_now());
        let quoted = watcher.check_session_marker(
            "26-03-09 05:06:00\t[Guild] Bob: ******** Logged Out, see you tomorrow",
        );
        assert!(quoted.is_empty());
        let json = watcher.check_session_marker(
            "26-03-09 05:06:00\t[JSON:PigeonReceived] {\"Title\": \"Gossip\", \"Body\": \"saw ******** Logged Out\"}",
        );
        assert!(json.is_empty());
        let bare = watcher.check_session_marker("******** Logged Out");
        assert!(bare.is_empty());
        assert!(watcher.current_session_start.is_some());
    }

    #[test]
    fn test_chat_logout_marker_timestamp_uses_line_and_session_offset() {
        let mut watcher = ChatLogWatcher::new(PathBuf::from("test.log"));
        let _ = watcher.check_session_marker(
            "26-03-22 18:12:49\t**************************************** Logged In As TestCharacter. Server Dreva. Timezone Offset -07:00:00.",
        );
        let events = watcher.check_session_marker(
            "26-03-22 19:15:00\t**************************************** Logged Out",
        );
        assert_eq!(events.len(), 1);
        if let LogEvent::CharacterLogout { timestamp, .. } = &events[0] {
            assert_eq!(
                crate::time_utils::format_db_timestamp(*timestamp),
                "2026-03-23 02:15:00"
            );
        } else {
            panic!("Expected CharacterLogout event, got {:?}", events[0]);
        }
    }

    #[test]
    fn test_chat_marker_manual_timezone_override_takes_precedence() {
        let mut watcher = ChatLogWatcher::new(PathBuf::from("test.log"));
        watcher.set_manual_timezone_override(Some(2 * 3600));
        let events = watcher.check_session_marker(
            "26-03-22 18:12:49\t**************************************** Logged In As TestCharacter. Server Dreva. Timezone Offset -07:00:00.",
        );
        if let LogEvent::CharacterLogin { timestamp, .. } = &events[1] {
            assert_eq!(
                crate::time_utils::format_db_timestamp(*timestamp),
                "2026-03-22 16:12:49"
            );
        } else {
            panic!("Expected CharacterLogin event, got {:?}", events[1]);
        }
    }

    #[test]
    fn test_chat_message_parsing() {
        let line = "26-03-09 14:23:45\t[Global] TestPlayer: Hello world!";
        let messages = parse_chat_lines(line);

        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].channel, Some("Global".to_string()));
        assert_eq!(messages[0].sender, Some("TestPlayer".to_string()));
        assert_eq!(messages[0].message, "Hello world!");
    }

    #[test]
    fn test_all_channels_parsed() {
        // All channels are now parsed — no exclusion at the watcher/parser level
        let line = "26-03-09 14:23:45\t[Status] You earned 50 XP in Mining.";
        let messages = parse_chat_lines(line);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].channel, Some("Status".to_string()));
    }

    #[test]
    fn test_chat_watcher_get_file_name() {
        let watcher = ChatLogWatcher::new(PathBuf::from("/some/path/Chat-26-03-09.log"));
        assert_eq!(watcher.get_file_name(), "Chat-26-03-09.log");
    }

    #[test]
    fn test_custom_pattern_registration() {
        let mut watcher = PlayerLogWatcher::new(PathBuf::from("test.log"));

        fn match_xp_gain(line: &str, _watcher: &mut PlayerLogWatcher) -> Option<LogEvent> {
            if line.contains("You gain") && line.contains("experience in") {
                Some(LogEvent::XpGained {
                    skill: "TestSkill".to_string(),
                    amount: 100,
                    timestamp: utc_now(),
                })
            } else {
                None
            }
        }

        watcher.register_pattern(match_xp_gain);

        let event = watcher.parse_line("You gain 100 experience in TestSkill");
        assert!(event.is_some());

        if let Some(LogEvent::XpGained { skill, amount, .. }) = event {
            assert_eq!(skill, "TestSkill");
            assert_eq!(amount, 100);
        } else {
            panic!("Expected XpGained event from custom pattern");
        }
    }

    #[test]
    fn test_pattern_registration_order() {
        let mut watcher = PlayerLogWatcher::new(PathBuf::from("test.log"));

        let event1 = watcher.parse_line("Logged in as character [TestChar]");
        assert!(matches!(event1, Some(LogEvent::CharacterLogin { .. })));

        let event2 = watcher.parse_line("LOADING LEVEL TestArea");
        assert!(matches!(event2, Some(LogEvent::AreaTransition { .. })));
    }

    #[test]
    fn test_chat_poll_tags_gains_by_producing_session() {
        // The frozen-review repro at the watcher level: a daily file with two
        // sessions. The collapsed login markers carry only the last session,
        // but each gain ChatMessage keeps the session that produced it.
        use crate::chat_parser::ChatSessionTag;
        use std::io::Write;
        let dir = crate::test_support::TempDirGuard::new("glogger_chat_tag_test");
        let path = dir.join("Chat-26-03-09.log");
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(
            file,
            "26-03-09 05:01:46\t**************************************** Logged In As AltA. Server Dreva. Timezone Offset -07:00:00.\n\
             26-03-09 05:02:00\t[Status] Fluorite x5 added to inventory.\n\
             26-03-09 06:01:46\t**************************************** Logged In As AltB. Server Legacy. Timezone Offset -07:00:00.\n\
             26-03-09 06:02:00\t[Status] Fluorite x3 added to inventory."
        )
        .unwrap();
        drop(file);

        let mut watcher = ChatLogWatcher::new(path.clone());
        watcher.start().unwrap();
        let events = watcher.poll().unwrap();

        // Last login survives the marker collapse (pre-existing behaviour).
        let logins: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                LogEvent::CharacterLogin { character_name, .. } => Some(character_name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(logins, vec!["AltB".to_string()]);

        // But each gain keeps its own producing session.
        let tags: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                LogEvent::ChatMessage(msg, tag, _) if msg.channel.as_deref() == Some("Status") => {
                    Some(tag.clone())
                }
                _ => None,
            })
            .collect();
        assert_eq!(tags.len(), 2);
        assert_eq!(
            tags[0],
            Some(ChatSessionTag {
                character_name: "AltA".to_string(),
                server_name: "Dreva".to_string(),
            })
        );
        assert_eq!(
            tags[1],
            Some(ChatSessionTag {
                character_name: "AltB".to_string(),
                server_name: "Legacy".to_string(),
            })
        );
    }
    #[test]
    fn test_chat_poll_emits_file_ordered_with_collapsed_login() {
        // D5-48 residual: markers ride at their file position instead of
        // sorting first. Leading lines stay ahead of the login marker (the
        // drain resolves them against the pre-batch identity), the logout
        // stays ahead of the trailing lines (they see the cleared identity),
        // and only the last login's markers survive the collapse.
        use crate::chat_parser::ChatSessionTag;
        use std::io::Write;
        let dir = crate::test_support::TempDirGuard::new("glogger_chat_order_test");
        let path = dir.join("Chat-26-03-09.log");
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(
            file,
            "26-03-09 05:01:46\t**************************************** Logged In As AltA. Server Dreva. Timezone Offset -07:00:00.\n\
             26-03-09 05:02:00\t[Status] Fluorite x5 added to inventory.\n\
             26-03-09 05:05:00\t**************************************** Logged Out\n\
             26-03-09 05:06:00\t[Status] Fluorite x9 added to inventory.\n\
             \n\
             26-03-09 06:01:46\t**************************************** Logged In As AltB. Server Legacy. Timezone Offset -07:00:00.\n\
             26-03-09 06:02:00\t[Guild] Bob: hello\n\
             still talking here\n\
             26-03-09 06:04:00\t[Status] Fluorite x3 added to inventory."
        )
        .unwrap();
        drop(file);

        let mut watcher = ChatLogWatcher::new(path.clone());
        watcher.start().unwrap();
        let events = watcher.poll().unwrap();

        fn tag(tag: &Option<ChatSessionTag>) -> String {
            tag.as_ref()
                .map(|t| format!("{}/{}", t.character_name, t.server_name))
                .unwrap_or_else(|| "none".to_string())
        }
        let described: Vec<String> = events
            .iter()
            .map(|e| match e {
                LogEvent::ChatMessage(msg, t, _) => {
                    let head: String = msg.message.chars().take(20).collect();
                    format!("msg[{}]:{head}", tag(t))
                }
                LogEvent::ServerDetected {
                    character_name,
                    server_name,
                    ..
                } => {
                    format!("server:{character_name}/{server_name}")
                }
                LogEvent::CharacterLogin { character_name, .. } => {
                    format!("login:{character_name}")
                }
                LogEvent::CharacterLogout { character_name, .. } => {
                    format!("logout:{character_name}")
                }
                other => format!("other:{other:?}"),
            })
            .collect();

        // Markers at their file position: AltA's login markers are collapsed
        // away, its messages keep its tag, the logout precedes the trailing
        // untagged gain, and AltB's markers precede only AltB's lines. The
        // continuation line stays glued to its guild message (tagged-stream
        // alignment), and the empty line emits nothing.
        assert_eq!(
            described,
            vec![
                "msg[none]:********************".to_string(),
                "msg[AltA/Dreva]:Fluorite x5 added to".to_string(),
                "logout:AltA".to_string(),
                "msg[AltA/Dreva]:********************".to_string(),
                "msg[none]:Fluorite x9 added to".to_string(),
                "server:AltB/Legacy".to_string(),
                "login:AltB".to_string(),
                "msg[none]:********************".to_string(),
                "msg[AltB/Legacy]:hello\nstill talking ".to_string(),
                "msg[AltB/Legacy]:Fluorite x3 added to".to_string(),
            ]
        );
    }

    #[test]
    fn test_poll_offsets_are_per_occurrence_and_byte_exact() {
        // Two byte-identical loot lines must carry different, exact byte
        // offsets: per-occurrence identity the ledger guards use to split
        // genuine same-second duplicates (raw storage dedups the bytes to
        // one row, so a rowid could not separate them).
        use std::io::Write;
        let dir = crate::test_support::TempDirGuard::new("glogger_chat_offset_test");
        let path = dir.join("Chat-26-03-09.log");
        let login = "26-03-09 05:01:46\t**************************************** Logged In As AltA. Server Dreva. Timezone Offset -07:00:00.";
        let loot = "26-03-09 05:02:00\t[Status] Fluorite x5 added to inventory.";
        let mut file = std::fs::File::create(&path).unwrap();
        write!(file, "{login}\n{loot}\n{loot}\n").unwrap();
        drop(file);

        let mut watcher = ChatLogWatcher::new(path.clone());
        watcher.start().unwrap();
        let events = watcher.poll().unwrap();
        let offsets: Vec<u64> = events
            .iter()
            .filter_map(|e| match e {
                LogEvent::ChatMessage(msg, _, offset)
                    if msg.channel.as_deref() == Some("Status") =>
                {
                    Some(*offset)
                }
                _ => None,
            })
            .collect();
        // Login line is a system message, not Status: only the two loot
        // lines match, at their exact byte starts.
        let o1 = login.len() as u64 + 1;
        assert_eq!(offsets, vec![o1, o1 + loot.len() as u64 + 1]);
        // Stability: a second poll re-emits nothing — the same lines never
        // get fresh ids (rescan-safety at the source).
        assert!(watcher.poll().unwrap().is_empty());
    }
}
