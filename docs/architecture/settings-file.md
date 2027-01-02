# Settings System Guide

## Overview

Application settings are stored in a local JSON file managed by the Rust backend. The Vue frontend communicates with Rust via Tauri `invoke` commands to read and write settings. Settings are never stored in `localStorage`.

**Key properties:**

- **Portable** - Easy to back up or transfer between machines
- **Inspectable** - View and edit with any text editor
- **Rust-authoritative** - The Rust `SettingsManager` is the single source of truth; the Vue store is a synchronized mirror

## File Location

The settings file is created automatically in the app-data dir for the
running build's identifier (`glogger.Dev`, `glogger.Release`, or
`glogger.Experimental`):

**Windows:**

```text
%APPDATA%\glogger.Dev\settings.json
```

Typical full path: `C:\Users\YourName\AppData\Roaming\glogger.Dev\settings.json`
(substitute your build's identifier directory for Release/Experimental builds).

The exact path is displayed at the bottom of the Settings page in the app.

## Fields (selected)

**Source:** [`src-tauri/src/settings.rs`](../../src-tauri/src/settings.rs) — `AppSettings` struct.

This section intentionally does not re-list every field: the struct and its
`Default` impl / `default_*` fns in `settings.rs` are canonical, mirrored by
the `AppSettings`/`BackendSettings` interfaces in `settingsStore.ts` and the
generated bindings in `src/types/settings.specta.ts`. (A previous full table
here drifted repeatedly — wrong defaults, missing fields — and was removed
in favor of this pointer.) Fields load-bearing for behavior described
elsewhere in this doc:

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `revision` | number | `0` | Monotonic CAS base revision, bumped on every successful write and persisted with the file |
| `game_data_path` | string | auto-detected | Root Project Gorgon data folder |
| `db_path` | string or null | `null` | Custom database path (`null` = default in app data dir) |
| `active_character_name` | string or null | `null` | Currently active character (auto-detected from logs) |
| `active_server_name` | string or null | `null` | Currently active server (auto-detected from chat login) |
| `report_watch_interval_seconds` | number | `10` | How often to check the Reports folder (seconds) |
| `view_preferences` | JSON or null | `null` | Opaque per-screen UI preferences (frontend-managed, persisted as JSON) |

The file uses **snake_case** field names. The Vue frontend uses **camelCase** equivalents (see [Rust/Vue Communication](#rustvue-communication) below).

---

## Rust/Vue Communication

### Architecture

```text
settings.json <--> SettingsManager (Rust) <--> Tauri Commands <--> settingsStore (Vue)
                    [source of truth]          [IPC bridge]        [reactive mirror]
```

### Rust Side (`src-tauri/src/settings.rs`)

The `SettingsManager` struct owns the settings lifecycle:

- **`SettingsManager::new(app_data_dir)`** - Loads `settings.json` from disk on startup, or creates defaults if the file doesn't exist. The `AppSettings` struct is held in an `Arc<RwLock<>>` for thread-safe access.
- **`SettingsManager::get()`** - Returns a clone of the current in-memory settings.
- **`SettingsManager::update(settings, expected_revision)`** - Revision-CAS write: rejects with a structured `stale_revision` payload (carrying the current settings) when `expected_revision` doesn't match, writing nothing. On match it bumps the revision, writes `settings.json` first (a failed write publishes nothing), then swaps memory, and returns the committed `AppSettings`.
- **`SettingsManager::update_with(expected_revision?, mutate)`** - Read-modify-write under the write lock: the closure sees a fresh snapshot, an optional expected revision is CAS-checked, and on change it writes the file first (atomically) then publishes; a closure returning `false` aborts with the untouched snapshot and no write. Internal backend writers (identity, coordinator sync) use this path.
- **`SettingsManager::update_patch(patch, expected_revision)`** - Per-key read-modify-write: the patch is a partial snake_case JSON object merged onto the fresh snapshot under the write lock. Unknown keys and a patched `revision` are rejected, types are validated by deserializing the merged object, a no-op patch returns the untouched snapshot without bumping the revision, and a stale expected revision returns the structured `stale_revision` rejection before any write.
- **`SettingsManager::get_db_path()`** - Returns the custom `db_path` if set, otherwise `{app_data_dir}/glogger.db`.
- **`SettingsManager::get_player_log_path()`** - Derives `Player.log` path from `game_data_path`.
- **`SettingsManager::get_chat_logs_dir()`** - Derives `ChatLogs/` directory from `game_data_path`.

Settings-related Tauri commands exposed to the frontend (the CRUD commands plus path/server helpers):

| Tauri Command | Rust Function | Purpose |
|---------------|---------------|---------|
| `load_settings` | `load_settings()` | Returns the current `AppSettings` to the frontend |
| `save_settings_patch` | `save_settings_patch(patch, expected_revision)` | CAS-writes a partial snake_case patch of changed keys only; returns the committed `AppSettings` or a `stale_revision` rejection carrying the current settings |
| `save_settings` | `save_settings(settings, expected_revision)` | Full-object CAS write retained for backend/full-snapshot callers; frontend writes go through `save_settings_patch` |
| `get_settings_file_path` | `get_settings_file_path()` | Returns the absolute path to `settings.json` for display |
| `get_server_list` | `get_server_list()` | Returns the known server names for character pickers |
| `get_default_game_data_path_command` | `get_default_game_data_path_command()` | Platform default game data folder (empty where unknown) |
| `get_default_player_log_path_command` | `get_default_player_log_path_command()` | Platform default Player.log path (empty where derived from the game data folder) |

### Vue Side (`src/stores/settingsStore.ts`)

The Pinia `settingsStore` mirrors the Rust settings as reactive state:

- **`initialize(force?)`** - Called on app startup and once more (forced) after the log catch-up poll. Invokes `load_settings` to hydrate the store, and `get_settings_file_path` to display the file location. Returns `false` when the backend read fails: the store keeps its current copy, and a failed first load leaves `isLoaded` false so a later call retries.
- **Per-key write pipeline** - Every writer goes through `persistWithRebase`, which owns a generation token per key (`settings key`, `logFilePath`, `gameDataPath`, or `viewPrefs:<screenKey>`). New writes begin their generation immediately; same-key writes serialize behind the previous in-flight write for those keys, adopt its backend snapshot as the rebase base, and reconcile or correct it (including an empty-patch reversal back to the baseline). Each attempt diffs a detached snapshot of the actual installed/backend base (rebuilt from the durable baselines, because aliased `viewPreferences` arrays may be mutated in place in the live store) to a partial `save_settings_patch` payload and rebases on a `stale_revision` rejection; error/success attribution uses only the generation keys whose fields actually changed in that attempted patch (a multi-key mutator may deliberately skip a key after awaiting a predecessor). A superseded response is handed forward to the newer generation without installing its stale snapshot; only the current generation installs the backend-accepted snapshot on success. If the surviving generation then fails, it installs any newer accepted/backend snapshot handed forward by a superseded predecessor before recording the keyed error, so the store and baselines match `settings.json` and caller reverts keep the committed change. Local state is never written ahead of the backend.
- **Keyed error surface** - Failures are recorded in `saveErrors` under the still-active generation key(s) that were actually present in the attempted patch (still-active keys skipped by the mutator do not get errors, and when no patched key remains active the result is `superseded`), and cleared only by a current-generation real backend patch success for a key present in that patch; a baseline-equal empty-patch success performs no backend write and leaves a prior keyed error in place, so programmatic failure reverts cannot erase it. The app shell aggregates the distinct messages in one banner; components can still show their own status or revert optimistic locals. Callers that perform post-commit side effects (restarting the report watcher, reloading market values for the active price mode) reconcile from the installed settings on success and on non-superseded failure, because a failed superseding write may have installed an accepted superseded snapshot; superseded calls defer to the newer generation's handler. Local input refs are resynced from installed settings only on non-superseded failure (including that installed snapshot), so a successful save never overwrites in-progress edits to another field while its write is in flight. Writers never throw: they return a `SettingsSaveResult` (`ok`, `superseded`, or `superseded: false` + raw error).
- **Individual updaters** (`updateLogFilePath`, `updateGameDataPath`, `updateViewPrefs`) - Return the `SettingsSaveResult`; Player.log and game-data path updates own distinct `logFilePath` and `gameDataPath` generation/error keys so one path field cannot supersede, skip, or clear the other's failure. Dependent path ownership is derived from the base snapshot actually mutated (after waiting on prior writes and stale rebases): a game-data write waits for pending `logFilePath` writes before claiming that key, dynamically acquires `logFilePath` only when its actual base has a derived Player.log path, and skips that field when the base is no longer derived. If a newer `logFilePath` write supersedes the dependent generation while the game-data write is pending, the game-data patch still commits the derived path update (the newer log write serializes behind it, adopts the committed snapshot, and overrides on success or fails back to the committed derived path); an unrelated custom Player.log path leaves the two writes independent. Primary keys are checked independently of acquired dependent keys: if every primary key a call owns (e.g. `gameDataPath`) has been superseded, the call returns `superseded` instead of mutating or reporting success for a dependent key alone (and stops acquiring further dependents); a log path update still owns its own primary key and works normally. `viewPrefs:<screenKey>` entries are generated/reconciled per screen key. Value-form deltas use the last requested snapshot while in flight (so reversing to the persisted baseline still wins) and re-apply unchanged predecessor fields that the actual base never committed when a prior request was superseded before sending, while preserving a concurrent writer's other fields of the same key.
- **`updateSettings(partial)`** - Partial callers name explicit keys: every supplied key still begins its write generation even when the desired value equals the last installed baseline (for example reversing an in-flight toggle); whole-map callers (all known keys present) are reduced to keys that differ from the baseline so unchanged snapshot keys never supersede a co-fired winner. Applies the still-current keys on each rebase attempt and returns a `SettingsSaveResult`. Every caller handles the result (reverting optimistic local state on a real failure only for the fields the failed payload attempted — a failed auto-purge toggle leaves a concurrent days edit alone — ignoring supersession, and surfacing startup-step errors inline). Supersession means a newer write owns that key, so the older call never sets an error or reverts local state.

### Case Conversion

The JSON file and Rust struct use **snake_case**. The Vue `AppSettings` interface uses **camelCase**. Two private functions in `settingsStore.ts` handle conversion:

- `toBackendSettings(settings)` - camelCase -> snake_case (before sending to Rust)
- `fromBackendSettings(settings)` - snake_case -> camelCase (after receiving from Rust)

When adding a new setting, you must update every place that enumerates the fields:

1. `AppSettings` struct in `settings.rs` (with `#[serde(default)]` for backwards compatibility; default via the `Default` impl / `default_*` fns)
2. `BackendSettings` interface + `AppSettings` interface in `settingsStore.ts`
3. Both conversion functions (`toBackendSettings` / `fromBackendSettings`, including the `??` fallbacks in `fromBackendSettings`)
4. `getDefaultSettings()` in `settingsStore.ts` (typed `AppSettings` — vue-tsc fails without it)
5. Regenerate the specta bindings (`OVERWRITE_BINDINGS=1 cargo test settings_specta`) or the freshness pin fails

---

## Settings Page Structure

The Settings page (`src/components/Settings.vue`) is a tabbed container. The settings file path is displayed at the bottom of the page regardless of which tab is active.

### General Tab

Contains day-to-day configuration:

- **Game Data Directory** — text input + Browse for the Project Gorgon data folder
- **Startup Behavior** — checkboxes for auto-tailing Player.log and Chat.log
- **Timestamp Display** — choose between Local Time, Server Time, or UTC for all timestamp displays
- **Game Data (CDN)** — shows cached vs. remote CDN version, update status, force refresh button

### User Data Tab

`UserDataSettings.vue` — the data-management surface (record counts, backups, purges):

- **User Data Storage** — record counts + compact database
- **Backup & Export** — export survey/market/sales history to a backup file
- **Auto-Purge** — checkbox + days input for automatic *database* cleanup on startup (off by default)
- **Manual Purge** — purge records by age or purge all
- **Reports Import** — reserved for the reports auto-import

### Advanced Tab

`AdvancedSettings.vue` — developer/diagnostics surface:

- **Developer Mode** — reveals beta features, experimental tools, and extra debugging info (off by default)
- **Data Browser** — raw-JSON panel, unobtainable-item visibility, history size
- **Character Report Watching** — auto-ingest new character exports (chat detection + fallback polling)
- **Chat-Log Replay** — dev-mode-only Chat.log re-parse preview (re-emits chat events, never writes to the database)

(Record counts, database compaction, and manual purges live in the **User Data** tab —
`UserDataSettings.vue`; CDN table rebuild lives in the **Game Data** tab — `GameDataSettings.vue`.)

### Game State Tab

`GameStateDebug.vue` exposes live game-state inspection. It is visible when dev mode is **off** and hidden when dev mode is on (the Dev Panel provides the Game State inspector). App version/build info lives in the Help overlay's About tab (`src/components/Help/AboutTab.vue`).

### Component Conventions

- Path inputs save on blur or Enter key, not on every keystroke
- Local `ref()` values shadow store values to avoid saving on every character typed; `watch()` syncs if the store changes externally
- Destructive operations (purge all, CDN rebuild) use visual warning/danger styling and require explicit user action

---

## Manual Editing

You can edit `settings.json` while the app is closed:

1. Close the application completely
2. Open `settings.json` in any text editor
3. Make changes (use double backslashes `\\` for Windows paths)
4. Save the file
5. Restart the application

New fields added in newer app versions use `#[serde(default)]` in Rust, so older settings files missing those fields will load fine with defaults filled in.

## Backup & Restore

Copy the `settings.json` file to back up. Replace it to restore. Restart the app after restoring.

When transferring to another machine, update `game_data_path` to match the new machine's directory structure.

## Troubleshooting

### Settings Not Saving

- Check file permissions on the app data directory
- Check disk space
- Check antivirus (some block writes to AppData)
- View console logs for error messages from `save_settings_patch` (the keyed error is also shown in the app banner)

### Settings Reset on Startup

- File may be deleted by antivirus — a missing file is recreated with defaults on next start
- File may have JSON syntax errors or be unreadable — startup fails with the read/parse error and the app does not start (there is no fallback to defaults); delete the file to reset, then restart
- File permissions may prevent reading (same startup failure)

### Can't Find Settings File

- Open the app, go to Settings — the full path is displayed at the bottom
- Or open Windows Run (Win+R) and type: `%APPDATA%\glogger.Dev` (your build's identifier dir)

### Invalid JSON Errors

- Validate at [JSONLint](https://jsonlint.com/)
- Or delete the file entirely and restart the app to reset to defaults (recreated on next start)
