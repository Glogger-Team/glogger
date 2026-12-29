---
name: glogger-startup-benchmark
description: "Benchmark glogger startup and profile its phases by capturing stderr; use for slow-startup reports and deferred-backfill verification"
---

# glogger startup benchmark

Use when asked why glogger starts slowly or to benchmark/profile startup. This is the Phase-1 timing loop for `/skill:diagnosing-bugs`.

## Why this works

`startup_log!` (`src-tauri/src/lib.rs`) stamps backend phases to stderr with millisecond timestamps, and the frontend `log()` (`src/stores/startupStore.ts`, via the `log_startup` command) writes into the same stream. A Windows GUI-subsystem Tauri build does write to a redirected stderr file — no CDP needed. `GLOGGER_STARTUP_PROFILE=1` adds opt-in `[PROFILE]` spans (chat-login scan, catch-up poll sub-spans, each backfill, chain total).

## Procedure

1. Read-only first: note saved cursors vs live sizes (SQLite ro URI) in `%APPDATA%\glogger.Release\glogger.db` and compare with `os.stat()` under `%LOCALAPPDATA%\Low\Elder Game\Project Gorgon\`. A cursor past the file size triggers the rotation branch in `coordinator.rs` (full replay from 0).
2. Build the branch in a worktree: `node node_modules/vite/bin/vite.js build` then `cargo build --release` from `src-tauri`. **Release binaries built this way still load `devUrl` (`http://localhost:1420`), not embedded assets** — start the worktree's Vite dev server on 1420 (`node node_modules/vite/bin/vite.js --host 127.0.0.1 --port 1420 --strictPort`) for the duration of the benchmark or the WebView shows `ERR_CONNECTION_REFUSED`, never logs `App is interactive`, and deferred backfills never run.
3. Copy the Release DB with `sqlite3.Connection.backup()` into a fresh `%TEMP%\glogger-bench-X` dir; write `%APPDATA%\glogger.Dev\settings.json` as a copy of the Release settings with `db_path` pointing at that DB copy. Back up the existing Dev settings first.
4. Launch the exe via Node/Python `spawn` with `detached`, stderr redirected to a temp log, `GLOGGER_STARTUP_PROFILE=1` in env. Poll the log for `App is interactive` and `[PROFILE] backfill chain (all steps)`; record wall time from before spawn. Kill only the spawned PID tree (`taskkill /F /T /PID`).
5. Run once cold (primes cursors), then again warm on the **same DB copy**. Parse `^\[\d\d:\d\d:\d\d\.\d{3}\]` lines and print deltas for `starting up`, `Settings loaded`, `Database initialized`, `Game data ready: v`, `Catch-up chat-login scan`, `Catch-up complete`, `Character data loaded`, `Game state ready`, `App is interactive`, and all `[PROFILE]` spans. Verify `App is interactive` precedes the first backfill profile line — that proves deferral.
6. Restore Dev settings explicitly: set `db_path` to `null` (a pre-benchmark backup may itself contain the explicit default path string). Delete temp DB copies; they contain copied Release data. Leave stderr logs if useful as evidence.

## Safety

- Never rewind log positions in the live Release DB or point live `settings.json` at a copied DB. Never broad-kill WebView2; kill only the spawned glogger PID tree.
- Do not add a temporary `#[test]` to the crate for a one-off probe.
- Expect ~1.8–2.1s warm on the installed Release app with current cursors. A much slower run is conditional — reproduce after a real game session.

## Evidence from 2026-12-06

- Critical path: frontend checklist awaits four tasks (`startupStore.ts:215-408`), with blocking `poll_watchers` at `:326`.
- `chat_session_servers` scans all 144 `Chat-*.log` (~369 MB) from byte 0 on each catch-up.
- Step 5d backfills now run **after** ready via `run_startup_backfills` and use per-file cursors in v107 `backfill_cursors` + `backfill_file_identity` with a 1 MB lookback; poems remains a full scan.
- Benchmark (release exes, Dev-profile DB copy + Vite): before interactive 9701ms / catch-up 4642ms / chain 17158ms; first run 8049 / 565 / 13096; warm 2150 / 622 / 351.
- Adversarial reviews (m1/m2) found no new runtime defect but flagged stringly cursor namespaces as a silent-never-runs risk for future backfills; no completion event; game-data failure skips the invoke.
