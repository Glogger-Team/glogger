# Advanced Settings

## Overview

The **Advanced** tab in Settings (`src/components/Settings/AdvancedSettings.vue`) holds developer, Data Browser, and report-watching preferences. Database statistics, backups, purges, and CDN actions live on separate Settings tabs:

- **User Data** (`UserDataSettings.vue`) — record counts, backup/export, auto-purge, manual purges, report import.
- **Game Data** (`GameDataSettings.vue`) — CDN version, force refresh/rebuild, auto-update.

See [settings.md](screens/settings.md) for the tab list and [settings-file.md](../architecture/settings-file.md) for the settings file layout.

## Features

### Developer Mode

- **Enable Developer Mode** — reveals beta features, experimental tools, and extra debugging information throughout the app. Off by default.
- See [dev-mode.md](dev-mode.md) for the Dev Panel, game-state inspector, and Debug Capture workflow.

### Data Browser

- **Show Raw JSON in Data Browser** — displays raw JSON at the bottom of each entity's detail view (default off).
- **Show Unobtainable Items** — includes entries tagged `Lint_NotObtainable` / `Lint_NotLearnable` in search results, Data Browser views, and the build planner.
- **History size** — maximum number of recently viewed entries kept in Data Browser history (5–200).

### Character Report Watching

- **Auto-ingest new character reports** — imports new character exports automatically. Reports are detected immediately via a Chat.log save announcement; polling (`Check interval`, 5–300 seconds) is the fallback for reports created while the app was closed.

### Chat-Log Replay (Dev Mode Only)

Visible only when Developer Mode is enabled. `Chat-Log Replay` re-parses a selected `Chat.log` and re-emits its chat events for debugging. It is a **preview only** — it never writes to the database, so it is not a backfill. Character/server identity comes from the log's own login lines. Progress and parse results are shown inline.

## Related Tabs

- **Auto-Purge / Manual Purge / Backup** — User Data tab (`auto_purge_enabled` / `auto_purge_days` persist through the backend settings file, not browser localStorage).
- **Force CDN Rebuild / Force Refresh** — Game Data tab.
- **Log reparsing** — the retired Player.log pipeline and its manual parse/dual-log replay tools are gone; Chat.log backfill remains in the Chat Logs settings.

## Settings Storage

Settings are managed by `settingsStore` (Pinia) and persisted to `settings.json` through the Rust settings backend (`src-tauri/src/settings.rs`). See [settings-file.md](../architecture/settings-file.md) for the schema and manual-editing notes.

## Safety

- Raw-JSON and unobtainable-item toggles only affect Data Browser/debug display.
- Destructive operations (purge all, CDN rebuild) live on their own tabs and require explicit confirmation or warning styling.
