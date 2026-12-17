/// Application settings management - file-based storage
///
/// This module provides early initialization of settings before database setup.
/// Settings determine paths for database, game data, and auto-start behavior.
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct AppSettings {
    /// Monotonic write revision. Every successful settings write increments it;
    /// callers may pass it as an expected base to reject stale full-object writes.
    #[serde(default)]
    #[specta(type = u32)]
    pub revision: u64,

    /// Path to Player.log file (legacy, may deprecate)
    #[serde(default = "get_default_player_log_path")]
    pub log_file_path: String,

    /// Auto-watch Player.log on startup (legacy)
    #[serde(default)]
    pub auto_watch_on_startup: bool,

    /// Root game data directory.
    /// Windows: %AppData%\..\LocalLow\Elder Game\Project Gorgon\
    /// macOS:   ~/Library/Application Support/unity.Elder Game.Project Gorgon/
    #[serde(default = "get_default_game_data_path")]
    pub game_data_path: String,

    /// Automatically purge old data
    #[serde(default)]
    pub auto_purge_enabled: bool,

    /// Days to keep data before purging
    #[serde(default = "default_purge_days")]
    pub auto_purge_days: u32,

    /// Automatically start chat log tailing on startup
    #[serde(default)]
    pub auto_tail_chat: bool,

    /// Automatically start Player.log tailing on startup
    #[serde(default)]
    pub auto_tail_player_log: bool,

    /// Custom database path (null = default in app data dir)
    #[serde(default)]
    pub db_path: Option<String>,

    /// Chat channels to exclude from logging
    #[serde(default = "default_excluded_channels")]
    pub excluded_chat_channels: Vec<String>,

    /// Enable dev mode (reveals beta features/tools)
    #[serde(default)]
    pub dev_mode_enabled: bool,

    /// Auto-check for new CDN game data versions
    #[serde(default = "default_true")]
    pub auto_check_game_data: bool,

    /// Auto-update CDN game data when new version found
    #[serde(default = "default_true")]
    pub auto_update_game_data: bool,

    /// Watch rules for chat notifications (watchwords, item watches, sender alerts)
    #[serde(default)]
    pub watch_rules: Vec<WatchRule>,

    /// Master toggle for ephemeral auto-watch skillbook rules (default ON).
    /// OFF means zero session generation; persisted manual rules are unaffected.
    #[serde(default = "default_true")]
    pub auto_skillbook_watch_enabled: bool,
    /// Play a sound when an auto-generated skillbook watch rule fires.
    /// Off by default to preserve silent auto alerts; persisted across restarts.
    #[serde(default)]
    pub auto_skillbook_sound_enabled: bool,

    /// Mode-1 per-skill block-list (skill display names, case-insensitive).
    /// Blocked skills are skipped before CDN lookup during session generation.
    #[serde(default)]
    pub auto_skillbook_blocked_skills: Vec<String>,

    /// Persisted dismissal list for suggested skillbooks (skillbook display
    /// names, case-insensitive). Dismissed books are filtered during session
    /// generation; the WatchwordsView manager UI un-dismisses. Global across
    /// characters by design: a dismissal is an explicit "never suggest this
    /// book", and per-character known/owned filtering already handles
    /// per-character state — re-surfacing a dismissed book on an alt would
    /// defeat the dismissal.
    #[serde(default)]
    pub auto_skillbook_dismissals: Vec<String>,

    /// Whether first-time setup has been completed
    #[serde(default)]
    pub setup_completed: bool,

    /// Currently active character name
    #[serde(default)]
    pub active_character_name: Option<String>,

    /// Currently active server name
    #[serde(default)]
    pub active_server_name: Option<String>,

    /// Auto-load last used character on startup
    #[serde(default = "default_true")]
    pub auto_load_last_character: bool,

    /// Auto-watch Reports folder for new character reports
    #[serde(default = "default_true")]
    pub auto_watch_reports: bool,

    /// Interval in seconds for checking the Reports folder
    #[serde(default = "default_report_watch_interval")]
    pub report_watch_interval_seconds: u32,

    /// Exclude "Max-Enchanted" recipes from automated recipe selection
    /// (leveling optimizer, work order matching, intermediate resolution)
    #[serde(default = "default_true")]
    pub exclude_max_enchanted_recipes: bool,

    /// Market price mode: "universal" (one price per item) or "per_server" (price per item per server)
    #[serde(default = "default_market_price_mode")]
    pub market_price_mode: String,

    /// Item valuation mode for wealth/cost calculations:
    /// - "highest_market_vendor" (default): max(market, vendor)
    /// - "highest_market_buy_used": max(market, vendor * 2)
    /// - "vendor_only": vendor value only
    /// - "buy_used_only": vendor * 2
    /// - "market_only": market value only
    #[serde(default = "default_item_valuation_mode")]
    pub item_valuation_mode: String,

    /// Whether to show raw JSON in the Data Browser detail panels
    #[serde(default)]
    pub show_raw_json_in_data_browser: bool,

    /// Show items/abilities tagged Lint_NotObtainable in searches and browsers
    #[serde(default)]
    pub show_unobtainable_items: bool,

    /// Opaque per-screen UI preferences (persisted as JSON, frontend-managed)
    #[serde(default)]
    #[specta(skip)]
    pub view_preferences: Option<JsonValue>,

    /// Last app version that was run (used for logging version transitions)
    #[serde(default)]
    pub last_app_version: Option<String>,

    /// How timestamps are displayed in the UI: "local" (browser local time, default),
    /// "server" (game server time, using detected/manual timezone offset), or "utc".
    #[serde(default = "default_timestamp_display_mode")]
    pub timestamp_display_mode: String,

    /// Auto-detected timezone offset in seconds from UTC (e.g., -25200 for UTC-7).
    /// Populated from chat login line's "Timezone Offset" field.
    #[serde(default)]
    pub timezone_offset_seconds: Option<i32>,

    /// Manual timezone override in seconds from UTC. When set, takes precedence
    /// over the auto-detected offset. Advanced setting for edge cases.
    #[serde(default)]
    pub manual_timezone_override: Option<i32>,

    /// When true (default), display times in 24-hour format (e.g. "14:30").
    /// When false, use 12-hour format with AM/PM (e.g. "2:30 PM").
    #[serde(default = "default_true")]
    pub use_24_hour_time: bool,

    /// CSS font-family stack used for the app UI. Defaults to "monospace"
    /// to preserve the original appearance. Frontend-managed and applied
    /// via the --app-font-family CSS variable.
    #[serde(default = "default_ui_font_family")]
    pub ui_font_family: String,

    /// Base UI font size in pixels. Defaults to 14. Frontend-managed and
    /// applied via the --app-font-size CSS variable.
    #[serde(default = "default_ui_font_size")]
    pub ui_font_size: u32,

    /// Dashboard widget background opacity as a percentage (0–100). 100 = fully
    /// opaque (default). Frontend-managed; applied via the
    /// --dashboard-widget-bg-opacity CSS variable.
    #[serde(default = "default_dashboard_widget_opacity")]
    pub dashboard_widget_opacity: u32,

    /// Whole-app UI scale as a percentage (50–200). 100 = native size (default).
    /// Frontend-managed; applied via CSS `zoom` on the document root so it scales
    /// everything uniformly (handy on high-DPI / 4K displays).
    #[serde(default = "default_ui_scale")]
    pub ui_scale: u32,

    /// When true, re-run platform path auto-detection on every startup,
    /// overwriting the game data and Player.log paths with the OS defaults.
    /// Useful when the game install or user profile moves between launches.
    #[serde(default)]
    pub auto_detect_paths_on_startup: bool,

    /// When true (default), archive the rotated Player-prev.log copy under
    /// `<app data>/player-logs` whenever the game rotates it (poems backfill
    /// and the Statehelm gift tracker read that archive). Loot ingestion is
    /// frozen — the 10/21 game client stopped writing loot lines.
    #[serde(default = "default_true")]
    pub auto_ingest_player_prev: bool,

    /// Rotated `Player.log` archive: keep copies for at most this many days.
    /// (Same watcher as `auto_ingest_player_prev`; the archive lets the weekly
    /// Statehelm gift tracker re-read the game's own gift counts.)
    #[serde(default = "default_archive_retention_days")]
    pub player_log_archive_retention_days: u32,

    /// Rotated `Player.log` archive: keep at most this many copies.
    #[serde(default = "default_archive_max_files")]
    pub player_log_archive_max_files: u32,

    /// Rotated `Player.log` archive: keep at most this many MiB in total. A
    /// session's `Player.log` is 30–45 MB, so this is usually the binding limit.
    #[serde(default = "default_archive_max_mb")]
    pub player_log_archive_max_mb: u32,

    /// How often (in minutes) an active farming session is auto-saved to the
    /// database so its data survives a crash or power loss before the session is
    /// ended manually. 0 = disabled; otherwise one of 5, 10, or 30.
    #[serde(default = "default_farming_autosave_minutes")]
    pub farming_autosave_minutes: u32,

    /// When true, a farming session is automatically started on app launch (after the initial
    /// log catch-up) so farming is logged to the database without having to start one manually.
    /// Toggling it off ends and saves any active session. Off by default (opt-in).
    #[serde(default)]
    pub auto_start_farming_sessions: bool,

    /// Maximum active (unpaused) duration, in minutes, a single farming session
    /// may run before it's auto-ended (and saved) and rolled over to a fresh
    /// one — bounding how large any one session can grow so a long-running
    /// session can't slow down or crash the app. Default 120 (2 hours).
    #[serde(default = "default_farming_session_cap_minutes")]
    pub farming_session_cap_minutes: u32,
}

fn default_farming_autosave_minutes() -> u32 {
    5
}

fn default_farming_session_cap_minutes() -> u32 {
    120
}

fn default_archive_retention_days() -> u32 {
    14
}

fn default_archive_max_files() -> u32 {
    20
}

fn default_archive_max_mb() -> u32 {
    512
}

fn default_dashboard_widget_opacity() -> u32 {
    100
}

fn default_ui_scale() -> u32 {
    100
}

fn default_ui_font_family() -> String {
    "monospace".to_string()
}

fn default_ui_font_size() -> u32 {
    16
}

fn default_timestamp_display_mode() -> String {
    "local".to_string()
}

fn default_market_price_mode() -> String {
    "universal".to_string()
}

fn default_item_valuation_mode() -> String {
    "highest_market_vendor".to_string()
}

/// Resolve the effective value of an item given vendor value and market value,
/// based on the item valuation mode setting.
pub fn resolve_item_value(mode: &str, vendor_value: f64, market_value: f64) -> f64 {
    match mode {
        "highest_market_vendor" => vendor_value.max(market_value),
        "highest_market_buy_used" => (vendor_value * 2.0).max(market_value),
        "vendor_only" => vendor_value,
        "buy_used_only" => vendor_value * 2.0,
        "market_only" => market_value,
        _ => vendor_value.max(market_value), // fallback to default
    }
}

/// How conditions within a rule are combined
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, specta::Type)]
pub enum ConditionMatch {
    /// All conditions must match
    All,
    /// Any single condition is enough
    #[default]
    Any,
}

/// A single watch rule that fires when conditions match an incoming chat message
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct WatchRule {
    #[specta(type = u32)]
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    /// Channels to match against. `None` means all channels.
    pub channels: Option<Vec<String>>,
    /// How conditions are combined: All (AND) or Any (OR). Defaults to Any.
    #[serde(default)]
    pub match_mode: ConditionMatch,
    pub conditions: Vec<WatchCondition>,
    pub notify: WatchNotifyConfig,
    /// Origin of the rule: `None` = manual/user-created rule,
    /// `Some("auto_skillbook")` = auto-generated skillbook rule.
    #[serde(default)]
    pub source: Option<String>,
}

/// A single condition within a watch rule
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", content = "value")]
pub enum WatchCondition {
    /// Case-insensitive substring match on message body AND item link names
    ContainsText(String),
    /// Case-insensitive match on item link names only
    ContainsItemLink(String),
    /// Case-insensitive exact match on sender name
    FromSender(String),
}

/// How to notify the user when a watch rule fires
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct WatchNotifyConfig {
    pub sound: bool,
    pub toast: bool,
    pub highlight: bool,
}

/// Known Project Gorgon servers
pub const PG_SERVERS: &[&str] = &["Dreva", "Arisetsu", "Laeth", "Miraverre", "Strekios"];

fn default_excluded_channels() -> Vec<String> {
    vec![
        "System".to_string(),
        "Error".to_string(),
        "Emotes".to_string(),
        "Action Emotes".to_string(),
        "NPC Chatter".to_string(),
        "Status".to_string(),
        "Combat".to_string(),
    ]
}

fn default_true() -> bool {
    true
}

fn default_purge_days() -> u32 {
    90
}

fn default_report_watch_interval() -> u32 {
    10
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            revision: 0,
            log_file_path: get_default_player_log_path(),
            auto_watch_on_startup: false,
            game_data_path: get_default_game_data_path(),
            auto_purge_enabled: false,
            auto_purge_days: default_purge_days(),
            auto_tail_chat: false,
            auto_tail_player_log: false,
            db_path: None,
            excluded_chat_channels: default_excluded_channels(),
            dev_mode_enabled: false,
            auto_check_game_data: true,
            auto_update_game_data: true,
            watch_rules: Vec::new(),
            auto_skillbook_watch_enabled: true,
            auto_skillbook_sound_enabled: false,
            auto_skillbook_blocked_skills: Vec::new(),
            auto_skillbook_dismissals: Vec::new(),
            setup_completed: false,
            active_character_name: None,
            active_server_name: None,
            auto_load_last_character: true,
            auto_watch_reports: true,
            report_watch_interval_seconds: 10,
            exclude_max_enchanted_recipes: true,
            market_price_mode: default_market_price_mode(),
            item_valuation_mode: default_item_valuation_mode(),
            show_raw_json_in_data_browser: false,
            show_unobtainable_items: false,
            view_preferences: None,
            last_app_version: None,
            timestamp_display_mode: default_timestamp_display_mode(),
            timezone_offset_seconds: None,
            manual_timezone_override: None,
            use_24_hour_time: true,
            ui_font_family: default_ui_font_family(),
            ui_font_size: default_ui_font_size(),
            dashboard_widget_opacity: default_dashboard_widget_opacity(),
            ui_scale: default_ui_scale(),
            auto_detect_paths_on_startup: false,
            auto_ingest_player_prev: true,
            player_log_archive_retention_days: default_archive_retention_days(),
            player_log_archive_max_files: default_archive_max_files(),
            player_log_archive_max_mb: default_archive_max_mb(),
            farming_autosave_minutes: default_farming_autosave_minutes(),
            auto_start_farming_sessions: false,
            farming_session_cap_minutes: default_farming_session_cap_minutes(),
        }
    }
}

/// Structured IPC rejection for a stale base revision. Serialized to a JSON
/// string in the command error so the frontend can rebase on `current`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SettingsWriteRejection {
    StaleRevision { current: AppSettings },
}

fn stale_revision_error(current: &AppSettings) -> String {
    serde_json::to_string(&SettingsWriteRejection::StaleRevision {
        current: current.clone(),
    })
    .unwrap_or_else(|_| r#"{"kind":"stale_revision"}"#.to_string())
}

/// Settings manager with early initialization support
pub struct SettingsManager {
    settings: Arc<RwLock<AppSettings>>,
    settings_path: PathBuf,
    /// Serializes file write + memory publish so concurrent updates cannot
    /// leave disk and in-memory settings describing different states.
    write_lock: std::sync::Mutex<()>,
}

impl SettingsManager {
    /// Create a new settings manager with the given app data directory
    pub fn new(app_data_dir: PathBuf) -> Result<Self, String> {
        // Ensure app data directory exists
        std::fs::create_dir_all(&app_data_dir)
            .map_err(|e| format!("Cannot create app data dir: {e}"))?;

        let settings_path = app_data_dir.join("settings.json");

        // Load settings from file or use defaults
        let settings = if settings_path.exists() {
            let contents = std::fs::read_to_string(&settings_path)
                .map_err(|e| format!("Failed to read settings file: {e}"))?;

            serde_json::from_str(&contents)
                .map_err(|e| format!("Failed to parse settings file: {e}"))?
        } else {
            AppSettings::default()
        };

        Ok(Self {
            settings: Arc::new(RwLock::new(settings)),
            settings_path,
            write_lock: std::sync::Mutex::new(()),
        })
    }

    /// Get a clone of the current settings
    pub fn get(&self) -> AppSettings {
        self.settings.read().unwrap().clone()
    }

    /// Write settings contents atomically: temp file in the same directory,
    /// then rename over the target (rename replaces on Windows). A failed
    /// temp write or rename leaves the previous file intact; callers publish
    /// memory only after this succeeds.
    fn write_settings_atomic(&self, contents: &str) -> Result<(), String> {
        let tmp_path = self.settings_path.with_extension("json.tmp");
        std::fs::write(&tmp_path, contents)
            .map_err(|e| format!("Failed to write settings file: {e}"))?;
        if let Err(e) = std::fs::rename(&tmp_path, &self.settings_path) {
            // Best-effort cleanup in an already-failing path.
            let _ = std::fs::remove_file(&tmp_path);
            Err(format!("Failed to write settings file: {e}"))
        } else {
            Ok(())
        }
    }

    /// Update settings and save to disk. `expected_revision`, when supplied,
    /// must match the current revision or the write is rejected with the
    /// current settings so the caller can rebase — no disk/memory write occurs.
    pub fn update(
        &self,
        settings: AppSettings,
        expected_revision: u64,
    ) -> Result<AppSettings, String> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|e| format!("Settings write lock poisoned: {e}"))?;
        let current = self.settings.read().unwrap().clone();
        if expected_revision != current.revision {
            return Err(stale_revision_error(&current));
        }
        let mut next = settings;
        next.revision = current
            .revision
            .checked_add(1)
            .ok_or_else(|| "Settings revision overflow; cannot save".to_string())?;
        // Write the file first. A failed write must not leave memory claiming a
        // state the backend never persisted.
        let contents = serde_json::to_string_pretty(&next)
            .map_err(|e| format!("Failed to serialize settings: {e}"))?;
        self.write_settings_atomic(&contents)?;
        *self.settings.write().unwrap() = next.clone();
        Ok(next)
    }

    /// Read-modify-write under one lock. When `expected_revision` is supplied a
    /// stale base is rejected before any write; the closure always sees a fresh
    /// snapshot. Returns the written settings with a bumped revision, or the
    /// unchanged snapshot when the closure reports no change (no write).
    pub fn update_with<F>(
        &self,
        expected_revision: Option<u64>,
        mutate: F,
    ) -> Result<AppSettings, String>
    where
        F: FnOnce(&mut AppSettings) -> bool,
    {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|e| format!("Settings write lock poisoned: {e}"))?;
        let original = self.settings.read().unwrap().clone();
        if expected_revision.is_some_and(|expected| expected != original.revision) {
            return Err(stale_revision_error(&original));
        }
        let mut settings = original.clone();
        if !mutate(&mut settings) {
            // Return the untouched snapshot: the closure may have mutated its
            // copy before deciding to abort, and nothing was written.
            return Ok(original);
        }
        // Derive from the original snapshot, not a closure-mutated value.
        settings.revision = original
            .revision
            .checked_add(1)
            .ok_or_else(|| "Settings revision overflow; cannot save".to_string())?;
        let contents = serde_json::to_string_pretty(&settings)
            .map_err(|e| format!("Failed to serialize settings: {e}"))?;
        self.write_settings_atomic(&contents)?;
        *self.settings.write().unwrap() = settings.clone();
        Ok(settings)
    }

    /// Read-modify-write one or more named keys under the write lock. The
    /// closure-free API mirrors `update_with` but takes a partial snake_case
    /// JSON object so the frontend never sends (or overwrites) unrelated keys:
    /// unknown keys and an explicit `revision` patch are rejected, types are
    /// validated by deserializing the merged object, and a no-op patch returns
    /// the current snapshot without bumping the revision. A stale base is
    /// rejected before any file/memory write with the structured rejection.
    pub fn update_patch(
        &self,
        patch: JsonValue,
        expected_revision: u64,
    ) -> Result<AppSettings, String> {
        let _guard = self
            .write_lock
            .lock()
            .map_err(|e| format!("Settings write lock poisoned: {e}"))?;
        let original = self.settings.read().unwrap().clone();
        if expected_revision != original.revision {
            return Err(stale_revision_error(&original));
        }
        let patch_object = patch
            .as_object()
            .ok_or_else(|| "Settings patch must be a JSON object".to_string())?;
        let mut merged = serde_json::to_value(&original)
            .map_err(|e| format!("Failed to serialize settings: {e}"))?;
        let baseline = merged.clone();
        let target = merged
            .as_object_mut()
            .ok_or_else(|| "Settings snapshot is not a JSON object".to_string())?;
        for (key, value) in patch_object {
            if key.as_str() == "revision" {
                return Err(
                    "Settings revision is managed by expected_revision; do not patch it"
                        .to_string(),
                );
            }
            if !target.contains_key(key.as_str()) {
                return Err(format!("Unknown settings key: {key}"));
            }
            target.insert(key.clone(), value.clone());
        }
        if merged == baseline {
            return Ok(original);
        }
        let mut next: AppSettings =
            serde_json::from_value(merged).map_err(|e| format!("Invalid settings patch: {e}"))?;
        next.revision = original
            .revision
            .checked_add(1)
            .ok_or_else(|| "Settings revision overflow; cannot save".to_string())?;
        let contents = serde_json::to_string_pretty(&next)
            .map_err(|e| format!("Failed to serialize settings: {e}"))?;
        self.write_settings_atomic(&contents)?;
        *self.settings.write().unwrap() = next.clone();
        Ok(next)
    }

    /// Get the path to the settings file
    pub fn settings_file_path(&self) -> &PathBuf {
        &self.settings_path
    }

    /// Get the database path (either custom or default)
    pub fn get_db_path(&self, default_app_data_dir: &Path) -> PathBuf {
        let settings = self.settings.read().unwrap();

        if let Some(custom_path) = &settings.db_path {
            PathBuf::from(custom_path)
        } else {
            default_app_data_dir.join("glogger.db")
        }
    }

    /// Get the game data path
    #[allow(dead_code)]
    pub fn get_game_data_path(&self) -> String {
        self.settings.read().unwrap().game_data_path.clone()
    }

    /// Get Player.log path.
    ///
    /// Uses the explicit `log_file_path` setting when non-empty (macOS).
    /// Falls back to `game_data_path / "Player.log"` for backward compat (Windows).
    pub fn get_player_log_path(&self) -> Option<PathBuf> {
        let settings = self.settings.read().unwrap();

        if !settings.log_file_path.is_empty() {
            return Some(PathBuf::from(&settings.log_file_path));
        }

        if settings.game_data_path.is_empty() {
            return None;
        }

        Some(PathBuf::from(&settings.game_data_path).join("Player.log"))
    }

    /// Get Player-prev.log path (the previous session, rotated by the game).
    /// Derived as a sibling of the active Player.log.
    pub fn get_player_prev_log_path(&self) -> Option<PathBuf> {
        let player_log = self.get_player_log_path()?;
        let parent = player_log.parent()?;
        Some(parent.join("Player-prev.log"))
    }

    /// Get ChatLogs directory path
    pub fn get_chat_logs_dir(&self) -> Option<PathBuf> {
        let settings = self.settings.read().unwrap();

        if settings.game_data_path.is_empty() {
            return None;
        }

        Some(PathBuf::from(&settings.game_data_path).join("ChatLogs"))
    }

    /// Whether automatic Player-prev.log backfill is enabled.
    pub fn get_auto_ingest_player_prev(&self) -> bool {
        self.settings.read().unwrap().auto_ingest_player_prev
    }
}

/// Get the default Player.log path, or empty string if not determinable.
/// On macOS Player.log lives under ~/Library/Logs/, separate from game data.
/// On Windows returns empty so callers fall back to game_data_path/Player.log.
pub fn get_default_player_log_path() -> String {
    if cfg!(target_os = "macos")
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home)
            .join("Library")
            .join("Logs")
            .join("Elder Game")
            .join("Project Gorgon")
            .join("Player.log")
            .to_str()
            .unwrap_or_default()
            .to_string();
    }
    String::new()
}

/// Get default game data path (platform-aware).
///
/// Windows: %APPDATA%\..\LocalLow\Elder Game\Project Gorgon\
/// macOS:   ~/Library/Application Support/unity.Elder Game.Project Gorgon/
pub fn get_default_game_data_path() -> String {
    if cfg!(target_os = "windows") {
        if let Ok(local_appdata_low) = std::env::var("APPDATA") {
            // APPDATA points to Roaming, we need LocalLow
            let path = PathBuf::from(local_appdata_low)
                .parent()
                .map(|p| p.join("LocalLow").join("Elder Game").join("Project Gorgon"))
                .and_then(|p| p.to_str().map(|s| s.to_string()))
                .unwrap_or_default();

            if !path.is_empty() {
                return path;
            }
        }
    } else if cfg!(target_os = "macos")
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("unity.Elder Game.Project Gorgon")
            .to_str()
            .unwrap_or_default()
            .to_string();
    }

    // Fallback for other OSes or if we can't determine the path
    String::new()
}

// ============================================================
// Tauri Commands (frontend interface)
// ============================================================

/// Load settings (called from frontend)
#[tauri::command]
pub fn load_settings(
    settings_manager: tauri::State<'_, Arc<SettingsManager>>,
) -> Result<AppSettings, String> {
    Ok(settings_manager.get())
}

/// Save settings (called from frontend)
#[tauri::command]
pub fn save_settings(
    settings_manager: tauri::State<'_, Arc<SettingsManager>>,
    settings: AppSettings,
    expected_revision: u64,
) -> Result<AppSettings, String> {
    settings_manager.update(settings, expected_revision)
}

/// Save a partial, per-key settings patch (called from frontend)
#[tauri::command]
pub fn save_settings_patch(
    settings_manager: tauri::State<'_, Arc<SettingsManager>>,
    patch: JsonValue,
    expected_revision: u64,
) -> Result<AppSettings, String> {
    settings_manager.update_patch(patch, expected_revision)
}

/// Get the list of known Project Gorgon servers
#[tauri::command]
pub fn get_server_list() -> Vec<String> {
    PG_SERVERS.iter().map(|s| s.to_string()).collect()
}

/// Return the platform-appropriate default Player.log path.
#[tauri::command]
pub fn get_default_player_log_path_command() -> String {
    get_default_player_log_path()
}

/// Return the platform-appropriate default game data path.
#[tauri::command]
pub fn get_default_game_data_path_command() -> String {
    get_default_game_data_path()
}

/// Get the settings file path (for user reference)
#[tauri::command]
pub fn get_settings_file_path(
    settings_manager: tauri::State<'_, Arc<SettingsManager>>,
) -> Result<String, String> {
    settings_manager
        .settings_file_path()
        .to_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "Invalid path".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `AppSettings` key must survive being dropped from `settings.json`:
    /// strip each serialized key in turn and assert the file still parses to the
    /// same value as the full baseline (missing keys fall back to `Default` /
    /// `#[serde(default)]`). Catches the class where the frontend stops sending
    /// a key the backend requires (2026-11-09: `auto_watch_on_startup` removal
    /// broke every save), including parseable-but-wrong fallbacks (e.g. 0 for a
    /// retention-days field whose default is 90).
    #[test]
    fn every_settings_key_has_a_deserialize_fallback() {
        let full = serde_json::to_value(AppSettings::default()).unwrap();
        let obj = full.as_object().unwrap();
        assert!(
            obj.len() > 40,
            "baseline must cover the whole struct, got {} keys",
            obj.len()
        );
        // A parseable-but-wrong fallback is as bad as a failure: stripping every
        // key must round-trip to the same value as the full baseline (e.g. a
        // missing `auto_purge_days` falling back to 0 instead of 90 would silently
        // clamp retention and evict nearly everything).
        let defaults = AppSettings::default();
        let defaults_value = serde_json::to_value(&defaults).unwrap();
        for key in obj.keys() {
            let mut stripped = obj.clone();
            stripped.remove(key);
            let parsed: AppSettings = serde_json::from_value(serde_json::Value::Object(stripped))
                .unwrap_or_else(|e| panic!("settings.json without '{key}' must still parse: {e}"));
            let reparsed = serde_json::to_value(&parsed).unwrap();
            assert_eq!(
                reparsed, defaults_value,
                "settings.json without '{key}' must fall back to Default values"
            );
        }
    }

    /// Existing settings.json files still carry the now-removed retention keys;
    /// `AppSettings` must not use `deny_unknown_fields`, so they keep parsing.
    #[test]
    fn legacy_settings_with_removed_keys_still_deserialize() {
        let json = r#"{
            "log_file_path": "",
            "auto_watch_on_startup": false,
            "game_data_path": "/tmp/game",
            "auto_purge_enabled": false,
            "auto_purge_days": 90,
            "chat_retention_days": 30,
            "tells_retention_days": 60,
            "guild_retention_days": 90,
            "user_data_auto_purge_days": 14
        }"#;
        let s: AppSettings = serde_json::from_str(json).unwrap();
        assert_eq!(s.game_data_path, "/tmp/game");
        assert_eq!(s.auto_purge_days, 90);
        assert!(!s.auto_purge_enabled);
        // Settings files written before the rotated-log archive existed must
        // pick up the archive defaults, not 0 (which would clamp to 1 and
        // evict everything but one copy).
        assert_eq!(s.player_log_archive_retention_days, 14);
        assert_eq!(s.player_log_archive_max_files, 20);
        assert_eq!(s.player_log_archive_max_mb, 512);
    }

    /// A settings.json path that is a directory makes every disk write fail.
    /// Both writers must fail without publishing the mutation to memory, so a
    /// later full-object save cannot resurrect state the backend never wrote.
    #[test]
    fn failed_disk_write_does_not_publish_memory() {
        let dir = std::env::temp_dir().join(format!(
            "glogger-settings-write-pin-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // Construct while settings.json is absent (defaults), then make the
        // path a directory so every subsequent disk write fails.
        let manager = SettingsManager::new(dir.clone()).unwrap();
        std::fs::create_dir(dir.join("settings.json")).unwrap();
        let before = manager.get();

        assert!(
            manager
                .update_with(None, |settings| {
                    settings.setup_completed = true;
                    true
                })
                .is_err()
        );
        assert_eq!(manager.get().setup_completed, before.setup_completed);

        let mut full = manager.get();
        full.setup_completed = true;
        assert!(manager.update(full, manager.get().revision).is_err());
        assert_eq!(manager.get().setup_completed, before.setup_completed);

        std::fs::remove_dir_all(dir).ok();
    }

    fn temp_manager(tag: &str) -> (std::path::PathBuf, Arc<SettingsManager>) {
        let dir = std::env::temp_dir().join(format!(
            "glogger-settings-revision-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let manager = Arc::new(SettingsManager::new(dir.clone()).unwrap());
        (dir, manager)
    }

    #[test]
    fn stale_base_revision_is_rejected_without_writing() {
        let (dir, manager) = temp_manager("stale");
        let current = manager.get();
        assert_eq!(current.revision, 0);

        let mut stale = current.clone();
        stale.setup_completed = true;
        let error = manager.update(stale, 9).unwrap_err();
        let rejection: SettingsWriteRejection = serde_json::from_str(&error).unwrap();
        match rejection {
            SettingsWriteRejection::StaleRevision { current } => {
                assert_eq!(current.revision, 0);
                assert!(!current.setup_completed);
            }
        }
        assert!(!manager.get().setup_completed);
        // No file was written at all — not merely an unchanged value.
        assert!(!dir.join("settings.json").exists());

        let mut fresh = manager.get();
        fresh.setup_completed = true;
        let written = manager.update(fresh, 0).unwrap();
        assert_eq!(written.revision, 1);
        assert!(manager.get().setup_completed);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn patch_writes_only_named_keys_and_preserves_others() {
        let (dir, manager) = temp_manager("patch");
        manager
            .update_with(None, |settings| {
                settings.setup_completed = true;
                settings.auto_purge_days = 42;
                true
            })
            .unwrap();
        let before = manager.get();
        assert_eq!(before.revision, 1);

        let patched = manager
            .update_patch(
                serde_json::json!({
                    "auto_tail_chat": true,
                    "db_path": "/tmp/glogger.db",
                }),
                before.revision,
            )
            .unwrap();
        assert_eq!(patched.revision, 2);
        assert!(patched.auto_tail_chat);
        assert!(patched.setup_completed);
        assert_eq!(patched.auto_purge_days, 42);
        assert_eq!(patched.db_path.as_deref(), Some("/tmp/glogger.db"));
        let on_disk: AppSettings =
            serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(on_disk.revision, 2);
        assert!(on_disk.auto_tail_chat);
        assert_eq!(on_disk.db_path.as_deref(), Some("/tmp/glogger.db"));

        // Nullable fields can be cleared back to null by a patch.
        let cleared = manager
            .update_patch(serde_json::json!({ "db_path": null }), patched.revision)
            .unwrap();
        assert_eq!(cleared.revision, 3);
        assert_eq!(cleared.db_path, None);
        assert!(cleared.auto_tail_chat);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn patch_stale_revision_is_rejected_with_current_snapshot() {
        let (dir, manager) = temp_manager("patch-stale");
        assert_eq!(manager.get().revision, 0);

        let error = manager
            .update_patch(serde_json::json!({ "setup_completed": true }), 9)
            .unwrap_err();
        let rejection: SettingsWriteRejection = serde_json::from_str(&error).unwrap();
        match rejection {
            SettingsWriteRejection::StaleRevision { current } => {
                assert_eq!(current.revision, 0);
                assert!(!current.setup_completed);
            }
        }
        assert!(!manager.get().setup_completed);
        assert!(!dir.join("settings.json").exists());

        let written = manager
            .update_patch(serde_json::json!({ "setup_completed": true }), 0)
            .unwrap();
        assert_eq!(written.revision, 1);
        assert!(manager.get().setup_completed);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn patch_rejects_invalid_shapes_without_writing() {
        let (dir, manager) = temp_manager("patch-invalid");

        let unknown = manager
            .update_patch(serde_json::json!({ "not_a_setting": true }), 0)
            .unwrap_err();
        assert!(unknown.contains("Unknown settings key: not_a_setting"));

        let revision = manager
            .update_patch(serde_json::json!({ "revision": 99 }), 0)
            .unwrap_err();
        assert!(revision.contains("expected_revision"));

        let non_object = manager.update_patch(serde_json::json!([1]), 0).unwrap_err();
        assert!(non_object.contains("must be a JSON object"));

        let wrong_type = manager
            .update_patch(serde_json::json!({ "auto_purge_days": "nope" }), 0)
            .unwrap_err();
        assert!(wrong_type.contains("Invalid settings patch"));

        assert_eq!(manager.get().revision, 0);
        assert!(!dir.join("settings.json").exists());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn patch_noop_does_not_bump_revision_or_write() {
        let (dir, manager) = temp_manager("patch-noop");
        let current = manager.get();
        let returned = manager
            .update_patch(serde_json::json!({}), current.revision)
            .unwrap();
        assert_eq!(returned.revision, current.revision);
        assert!(!dir.join("settings.json").exists());

        let updated = manager
            .update_patch(
                serde_json::json!({ "setup_completed": true }),
                current.revision,
            )
            .unwrap();
        assert_eq!(updated.revision, 1);
        let noop = manager
            .update_patch(serde_json::json!({ "setup_completed": true }), 1)
            .unwrap();
        assert_eq!(noop.revision, 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn update_with_abort_returns_untouched_snapshot() {
        let (_dir, manager) = temp_manager("abort");
        let before = manager.get();
        let returned = manager
            .update_with(None, |settings| {
                settings.setup_completed = true;
                false
            })
            .unwrap();
        assert_eq!(returned.revision, before.revision);
        assert!(!returned.setup_completed);
        assert_eq!(manager.get().revision, before.revision);
        assert!(!manager.get().setup_completed);
    }

    #[test]
    fn concurrent_checked_writers_serialize_one_wins_one_gets_fresh() {
        let (dir, manager) = temp_manager("checked");
        let left = manager.clone();
        let right = manager.clone();
        let a = std::thread::spawn(move || {
            left.update_with(Some(0), |settings| {
                settings.auto_tail_chat = true;
                true
            })
        });
        let b = std::thread::spawn(move || {
            right.update_with(Some(0), |settings| {
                settings.auto_tail_player_log = true;
                true
            })
        });
        let results = [a.join().unwrap(), b.join().unwrap()];
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        let rejection: SettingsWriteRejection =
            serde_json::from_str(results.iter().find_map(|r| r.as_ref().err()).unwrap()).unwrap();
        assert!(matches!(
            rejection,
            SettingsWriteRejection::StaleRevision { .. }
        ));
        let final_settings = manager.get();
        assert_eq!(final_settings.revision, 1);
        assert!(final_settings.auto_tail_chat || final_settings.auto_tail_player_log);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn concurrent_patch_writers_serialize_one_wins_one_gets_fresh() {
        let (dir, manager) = temp_manager("patch-concurrent");
        let left = manager.clone();
        let right = manager.clone();
        let a = std::thread::spawn(move || {
            left.update_patch(serde_json::json!({ "setup_completed": true }), 0)
        });
        let b = std::thread::spawn(move || {
            right.update_patch(serde_json::json!({ "auto_tail_chat": true }), 0)
        });
        let results = [a.join().unwrap(), b.join().unwrap()];
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        let rejection: SettingsWriteRejection =
            serde_json::from_str(results.iter().find_map(|r| r.as_ref().err()).unwrap()).unwrap();
        assert!(matches!(
            rejection,
            SettingsWriteRejection::StaleRevision { .. }
        ));
        let final_settings = manager.get();
        assert_eq!(final_settings.revision, 1);
        assert!(final_settings.setup_completed || final_settings.auto_tail_chat);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn concurrent_unchecked_writers_both_apply_under_lock() {
        let (dir, manager) = temp_manager("unchecked");
        let left = manager.clone();
        let right = manager.clone();
        let a = std::thread::spawn(move || {
            left.update_with(None, |settings| {
                settings.auto_tail_chat = true;
                true
            })
            .unwrap()
        });
        let b = std::thread::spawn(move || {
            right
                .update_with(None, |settings| {
                    settings.auto_tail_player_log = true;
                    true
                })
                .unwrap()
        });
        let revisions = [a.join().unwrap().revision, b.join().unwrap().revision];
        assert!(revisions.contains(&1));
        assert!(revisions.contains(&2));
        let final_settings = manager.get();
        assert_eq!(final_settings.revision, 2);
        assert!(final_settings.auto_tail_chat && final_settings.auto_tail_player_log);
        std::fs::remove_dir_all(dir).ok();
    }
}

// ── Specta schema export (TODO.md:113 shared schema contract) ───────────────
// `settings` IPC payload shapes derive `specta::Type` so
// `src/types/settings.specta.ts` can be generated from them. Test-only plumbing:
// the exporters live in `[dev-dependencies]`, so no new runtime dependency
// ships beyond `specta` itself, and this fn compiles out of non-test builds.
// Regenerate with `OVERWRITE_BINDINGS=1 cargo test settings_specta`.
#[cfg(test)]
pub fn export_bindings() -> Result<String, Box<dyn std::error::Error>> {
    let types = specta::Types::default()
        .register::<AppSettings>()
        .register::<ConditionMatch>()
        .register::<WatchRule>()
        .register::<WatchCondition>()
        .register::<WatchNotifyConfig>();
    Ok(specta_typescript::Typescript::default().export(&types, specta_serde::Format)?)
}

#[cfg(test)]
mod specta_bindings_tests {
    use super::export_bindings;

    /// Freshness pin: the checked-in `src/types/settings.specta.ts` must equal
    /// what `export_bindings` derives from the `settings` payload shapes. Any
    /// shape change (field add/remove/rename, serde attribute) fails here until the
    /// bindings are regenerated — that failure IS the drift signal. Regenerate with
    /// `OVERWRITE_BINDINGS=1 cargo test settings_specta`, inspect the diff, and
    /// confirm it matches the hand-mirrored frontend types before committing.
    #[test]
    fn test_settings_specta_bindings_are_fresh() {
        let fresh = export_bindings().expect("specta export failed");
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/types/settings.specta.ts",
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
