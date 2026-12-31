# Repository Guidelines

Guidance for AI assistants working on **glogger** — a Tauri v2 desktop app that ingests Project Gorgon game logs (`Player.log`, `Chat.log`) in real time, parses them into a local SQLite database, and renders dashboards (inventory, crafting, surveys, economy, chat, combat stats) in a Vue 3 UI.

## Architecture & Data Flow

```text
Project Gorgon logs (Player.log / Chat.log)
        │  filesystem watchers (500ms polling thread)
        ▼
DataIngestCoordinator (src-tauri/src/coordinator.rs)
        │  parsers (`parsers.rs` + `*_parser.rs`: player_event, chat_status, chat_combat, arena, shop_log, …)
        ▼
SQLite (WAL) via r2d2 pool          ──►  Tauri events (game-state-updated, ...)
        ▲                                        │
        │  invoke('snake_case_cmd')              ▼
Vue 3 + Pinia frontend (src/)  ◄────────  lib.rs generate_handler!
```

- **Single Rust lib crate** (`glogger_lib` in `src-tauri/`); `main.rs` is a 5-line shim calling `run()`. `lib.rs` is the wiring hub: numbered, commented startup sequence, `tauri::generate_handler![...]` with command groups per `// <area>` comment sections (count via `grep -rc '#\[tauri::command\]' src-tauri/src`).
- **FE→BE**: `invoke('snake_case_cmd', { camelCaseArgs })` from `@tauri-apps/api/core`. Commands mostly sync `fn -> Result<T, String>`, registered in `lib.rs`.
- **BE→FE**: `app_handle.emit(...)` → `listen(...)` in stores. Key contract: `game-state-updated` payload is a **list of domain names** (e.g. `["arena"]`) — handlers must refresh only the named domains.
- **State split**: Rust `app.manage()` holds durable state (`DbPool`, `SettingsManager` JSON-file settings, `GameDataState` CDN data, `DataIngestCoordinator`). Pinia stores are session caches, hydrated via invoke and kept fresh by events — game-state durability flows through backend settings/DB, not `localStorage` (which holds only UI prefs: pinned NPCs, timer presets, and the identity-scoped timer write-through cache).
- **DB locking — the pool is the lock**: `DbPool` is a 1-write + N-read pool pair; all writers serialize at `get_write()` checkout (fair FIFO, 15s timeout). NEVER add an app-level `Mutex`/`RwLock` around writers — a second lock only adds deadlock shape (poll thread + command + watcher each holding one side). Multi-statement writes use `BEGIN IMMEDIATE`; never hold an app lock across a pool checkout (parse first, check out the writer around the transaction).

## Key Directories

| Path | Purpose |
|---|---|
| `src/components/<Area>/` | Area views: Dashboard, Character, Crafting, Inventory, Chat, Economics, StallTracker, Settings, Startup, Shared, … |
| `src/components/Dashboard/dashboardWidgets.ts` + `widgets/` | Widget registry: `{ id, name, component, configComponent?, defaultSize }` — array order = default card order for new users |
| `src/stores/` | Pinia stores (`gameStateStore` is the largest: live state + event handling) |
| `src/composables/` | `use*.ts` shared logic (navigation is provide/inject, no vue-router) |
| `src/types/` | TS mirrors of Rust payloads |
| `src/dev-panel/` | Second Vue app (own entrypoint) for live testing/debugging |
| `src-tauri/src/db/` | `<domain>_commands.rs` modules + `migrations.rs` |
| `src-tauri/src/coordinator.rs` | Log ingestion core (watchers → parsers → DB → events) |
| `src-tauri/src/survey/` | Survey tracker pipeline |
| `src-tauri/src/game_data/`, `cdn_commands.rs` | CDN game-data load/persistence |
| `scripts/` | Version bump, changelog, log analysis utilities |
| `docs/features/`, `docs/plans/` | Feature specs and plans |

## Development Commands

| Action | Command | Notes |
|---|---|---|
| Dev server (CDP-ready) | `export WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222; npm run tauri dev` | Default for any session that may need to see the app: flag MUST be exported in the same command (does not carry across calls). WebView2 listens on 9222; attach via `skill://glogger-smoke` recipe. Without the flag there is no CDP endpoint. |
| Dev server (headless)| `npm run tauri dev`| Vite HMR on :1420, auto-rebuilds Rust. Only when no visual verification is planned. |
| Headless Linux (SSH/no desktop)| `python scripts/glogger-headless.py start [--build]`| Xvfb + Vite + tauri-driver + WebKitWebDriver (no CDP on Linux). Commands: `status`/`eval`/`invoke`/`shot`/`click`/`clicktext`/`type`/`keys`/`goto`/`logs`/`build`/`relaunch`/`stop`. See `docs/headless-linux.md`. |
| Frontend build + typecheck | `npm run build` | `vue-tsc --noEmit && vite build` |
| Rust check | `cd src-tauri && cargo check` | Faster feedback |
| Rust tests | `cd src-tauri && cargo test --lib` | Count reported per run; all fast except `#[ignore]`-gated suites |
|Grid standards|`npm run check:grids`|Raw-`<table>`/census/exemption gate (`scripts/check-grid-standards.py` owns the machine list) — run it when touching a table or the census, and hand its output to a review round (see `docs/agents/workflow-contract.md`)|
| Full Rust tests | `cd src-tauri && cargo test` | No `src-tauri/tests/` dir exists; everything is in-lib |
| Version bump | `npm run version:bump patch\|minor\|major\|x.y.z`|See version section|
| Release | `npm run release [vX.Y.Z]`|On `main`, clean tree: bare run suggests the tag via `scripts/next-version.py` (subjects + squash-body `* type:` bullets; `!:`/BREAKING → major, `feat:` → minor, else patch) with a confirm gate, triage pass in $EDITOR (.txt temp — raw-text editor: `code --wait`, Notepad++ (`notepad++.exe -multiInst -nosession`, close that window after saving); not formatted-markdown Notepad), explicit version skips the suggest; commits `release-notes/<tag>.md` triage notes, then creates + pushes the annotated tag `v<semver>` (no version-file commits). CI syncs the tag version, generates notes since the last *published* release (`scripts/last-published-tag.py`), builds + signs + publishes, refreshes the channel. The tag is the version record — committed version files are a dev fallback |
| Release (agent) | `release.py vX.Y.Z --notes-file PATH` / `--tag-only` | Run from the repo root (root = cwd). Same preconditions as Release, no $EDITOR: `--dry-run` for rows (consumes no `--notes-file`) → write PATH (STE-flavored; the asd-ste100 skill's external `ste-lint.py` reports 0 hard violations) → `--notes-file` consumes it (mutually exclusive with `--yes`); merge the notes PR → `--tag-only` cuts the tag with no re-triage (requires explicit version + committed notes file). `--yes` with an empty range writes the stability-update stub (pre-rewrite: wrote nothing). Refusals, fail closed: existing `release-notes/<tag>.md` blocks re-triage; same-content-different-hash divergence prints `git reset --hard origin/main` + `--tag-only` instead of merging. |
| Changelog | `npm run changelog` | Git-log notes since a base tag (default: nearest tag — pass the last published tag explicitly after a failed release); CI uses the same generator for the GitHub Release body + `latest.json` notes |

## Workflow and review

The detailed **workflow and review contract** lives in [`docs/agents/workflow-contract.md`](docs/agents/workflow-contract.md): it is the single authoritative home for ticket/backlog handling, inbox fold guards, review stages and ordering, the closeout ledger and backlog-home rules, merge-authorization exceptions, the pre-commit self-review checklist, and the oh-my-pi harness tool routing matrix. Skills (`glogger-release`, `glogger-fanout`) and supporting docs point there instead of restating stages.

Hard guardrails (details in the contract):

- **Branch-based development — never commit to `main` directly.** All work happens on `feature/<name>` branches cut from `main` and merges back only through a PR after the review loop closes clean. Direct pushes to `main` are rejected by branch protection (GH013). `main` stays releasable at all times; release tags point at `main`, never a feature branch.
- **One ticket = one worktree = one PR.** Cut with `mise run worktree feature/<name> main` from a freshly fast-forwarded `main` checkout; never run the agent in the `main` checkout; the agent never removes its own worktree (the parent cleans up after merge).
- **Backlog and capture.** `TODO.md` holds open-only `- [ ]` Backlog entries; a **Ticket** is one worktree plus one PR; raw captures go to `.scratch/inbox/<slug>.md` (TODO-shaped, absolute path in worktree briefs). Workers do not edit `TODO.md` at capture or implementation time; the ticket PR's docs-only closeout commit (which deletes the shipped backlog entry and folds follow-ups, categorised) or `mise run todo:fold` is the sanctioned fold — the fold guard skips while any PR is open and requires local `main` at `origin/main`. `TODO.md` is never a tombstone (no `- [x]`).
- **Merge authorization.** Merging into `main` requires a fresh, explicit user instruction naming the PR/branch — never inherited from a plan, handoff, green ledger, or prior "yes". Two auto-merge exceptions sit side by side: non-draft `*.md`-only PRs targeting `main` from a same-repo head branch via `.github/workflows/docs-automerge.yml` on green `Lint`, and release version-sync PRs via `.github/workflows/release.yml`. All other agent PRs stop at PR-ready for the user.
- **Review loop.** A → B (full) → Red-team → Closeout, or for the small-ticket lane (one ticket, ≤500 changed lines, no risk class) A → B (one reviewer total) → Closeout, all on the same frozen HEAD; behavior/non-doc commits restart at A, docs-only and comment-only deltas do not. Unreleased-schema residue is never a finding.
- **Harness tool routing (oh-my-pi).** Read-only git inspection via `read git://...`; GitHub via the `github` tool with cached `read pr://<N>`/`issue://<N>`; files via `read`/`grep`/`glob`; selective commits via the eval `commit` namespace; builds, tests, scripts, and git mutations via the embedded `bash` shell under `bash.gitGuard`; `gh` CLI only for operations the `github` tool does not expose (merge, check watch, event listen). Shell `cat`/`grep`/`rg`/`find` blocks are intentional `bashInterceptor` routing to the dedicated tools — use them, do not work around them. Full matrix: `docs/agents/workflow-contract.md`.

## Code Conventions & Common Patterns

- **Commands**: snake_case, verb-first (`get_*`, `save_*`, `scan_*`, `backfill_*`). Adding one: define `#[tauri::command]` fn + **register in `lib.rs`'s `generate_handler!`** (single giant list, easy to forget).
- **Errors**: uniformly `Result<T, String>` with human-readable messages (`map_err(|e| format!(...))`); no custom error enums across the IPC boundary. Collapsed failures must stay distinguishable: use an explicit tri-state (value / absent / `Failed` with cause, `SessionServerLookup`-style) and log path + error at the collapse point; a lookup failure never falls through to the next tier.
- **Async**: sync commands by default; `async fn` only for CDN/IO-heavy work. Background work: `tauri::async_runtime::spawn`; ingestion runs on threads with batched emits and yield guards.
- **Migrations**: append-only in `src-tauri/src/db/migrations.rs` (head in `migrations.rs`). Add `migration_vN_*` + `if current_version < N` block + `record_migration`. **Never edit a shipped migration.** One new version per PR at most (`lint:migrations` enforces: chain integrity always, added-count vs base); squash a superseded *unreleased* migration into its successor before merge instead of stacking a drop-table follow-up.
- **State management**: `defineStore` + composables for shared logic; no vue-router (views toggled via provide/inject navigation; `App.vue` hand-rolls keep-alive with `v-if="visited.has(view)"` + `v-show`). Every Pinia store **must** have an `acceptHMRUpdate` block (see gotchas); add it when touching a store.
- **Dashboard widget**: create `src/components/Dashboard/widgets/<Name>Widget.vue` (+ optional `<Name>Config.vue`), then append to `DASHBOARD_WIDGETS` in `dashboardWidgets.ts`. Widgets are dumb consumers of Pinia stores, refreshed by `game-state-updated` domain payloads.
- **Tailwind v4**: CSS-first via `@tailwindcss/vite`; **no** `tailwind.config.js`/`postcss.config.js`. Classes applied directly in templates.
- **Component naming**: PascalCase with role suffixes (`*Widget.vue`, `*Tab.vue`, `*View.vue`, `*Panel.vue`, `*Overlay.vue`). Rust: `<domain>_commands.rs`, `<domain>_parser.rs`.
- **Rust↔TS contract**: Rust snake_case structs, hand-mirrored camelCase types in `src/types/`. When adding a setting: update both `toBackendSettings`/`fromBackendSettings` converters + defaults in `settingsStore.ts`.
- **Default directories** (never guess; all from `settings.rs::get_default_game_data_path` / `get_default_player_log_path`): game data root is `%APPDATA%\..\LocalLow\Elder Game\Project Gorgon\` on Windows (`~/Library/Application Support/unity.Elder Game.Project Gorgon/` on macOS). `Player.log` sits under the game root on Windows but under the separate `~/Library/Logs/Elder Game/Project Gorgon/` on macOS (game-rotated `Player-prev.log` is its sibling either way); `ChatLogs/`, `Reports/` (`Character_*.json`, `*_items_*.json`), `Books/` hang off the game root. glogger-side lives under Tauri's `app_data_dir` (per-build identifier: `glogger.Dev` / `glogger.Release` / `glogger.Experimental`): `glogger.db` (or custom `db_path`), `settings.json`, `data/` (CDN cache), `icons/`, `gst/`, `tesseract/`, `player-logs/` (rotated-Player.log archive; derived from the settings file's parent, not the game dir). Survey replay fixtures resolve via relative paths (`test_data/`, `docs/CDN-full-examples/`), not these defaults; live-export/smoke `#[ignore]` tests fall back to the real game dirs when fixtures are absent.

## Important Files

| File | Why it matters |
|---|---|
| `src-tauri/src/lib.rs` | Wiring hub: startup sequence, command registration, event emission |
| `src-tauri/src/db/migrations.rs` | Schema; additive-only convention |
| `src-tauri/src/coordinator.rs` | Log ingestion pipeline (3k+ lines) |
| `src/App.vue` | Phase-driven shell (splash → wizard → ready), view keep-alive |
| `src/components/Dashboard/dashboardWidgets.ts` | Widget registry |
| `src-tauri/tauri.conf.json` | Local-build version source of truth + updater + window config (the pushed tag is the release version record; CI syncs workspaces in-build) |
| `vite.config.ts` | Two HTML inputs (`index.html`, `dev-panel.html`), port 1420 strict |
| `.github/workflows/release.yml` | Tag-only release pipeline: version from the tag → test gate → tauri-action direct-mode signed Windows/macOS(aarch64)/Linux builds → channel job attaches `latest.json` + refreshes `updater-latest` (`workflow_dispatch` with `publish=false` = dry run, no release); calls `flatpak.yml` to attach `glogger.flatpak` |
| `.github/workflows/flatpak.yml` | Flatpak bundle build (gnome-51 builder container + offline cargo/npm source lists) driven from `flatpak/io.github.cprivitere.glogger.yml` |
| `.github/workflows/retired-noun-audit.yml` | Weekly never-blocking whole-tree doc-orphan audit; uploads raw findings + a triage index artifact |
| `TODO.md` | Open backlog only — no `[x]` entries, no merge log, no completed-ticket narration: the landing ticket PR deletes shipped entries (PR/commit bodies are the record; gate in `scripts/check-lint-parity.py`). Official backlog tracker — raw captures go to the local `.scratch/inbox/` and fold in via closeout commit or `mise run todo:fold`; user and non-contributor reports are GitHub issues |
| `scripts/release.py` | Release tag cutter: suggests tag via `next-version.py`, triage pass in `$EDITOR` (`.txt` temp — use a raw-text editor: `code --wait`, Notepad++ (`notepad++.exe -multiInst -nosession`, close that window after saving); not formatted-markdown Notepad), `release-notes/<tag>.md` commit, annotated tag push. `--dry-run` previews triage read-only (skips clean-tree + sync gates); `--yes` approves drafts as-is. Direct `main` push blocked by branch protection falls back to `release/<tag>-notes` branch + PR — merge, then re-run to tag. |

## Testing & QA

- **Rust only**; conventional in-file `#[cfg(test)] mod tests` blocks at file bottom, no external runner, no integration dir. Count per `cargo test --lib` run; all fast except the slow/path-dependent suites, which are `#[ignore]`-gated (chat-log backfill + character-report import).
- DB tests use `rusqlite::Connection::open_in_memory()` + `crate::db::migrations::run_migrations` via a local `setup()` helper per module; parser tests embed real log-line fixtures as string constants.
- **Full-fixture tests.** Parser/dispatch tests feed the whole fixture file (`parse_all`-style) plus targeted asserts — single-line synthetics encode the implementation (the pigeon same-second pair and the Riding XP sequence both escaped tests that dispatched one line; the full-fixture dispatch caught them). Synthetic single-line only when ≤1 live exemplar is observed (entity_report today: one arena-tip line). Freeze fixtures from the raw logs first, docs second — the EntityReport body sat truncated in the docs (`Here's a hot tip:…`) while the full line waited in the live Chat.log; a doc-sourced fixture pins the truncation.
- Frontend: `node --test` helper pins (`mise run test:frontend-helpers`, gated in CI and `lint:full`) plus `vue-tsc --noEmit`; no component tests — the dev panel is for manual/live testing.
- Board tooling: `mise run test:board-tools` (gated in CI `board-tools` job on the `board_tools` path filter and in `lint:full`) runs `parse.js` node tests plus the `board_md` / `board_model` / `board-hygiene` / `board-sync` / `herdr-board install` self-tests. Python tooling consumes `parse.js` through `scripts/board_model.py` and shared fence/marker scans through `scripts/board_md.py` — do not re-implement board parsing in Python.
- Live smoke = `skill://glogger-smoke` recipe (verbatim owner, read it):
  - Launch: `export WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222; npm run tauri dev` (same command — the export does not carry across calls).
  - Attach at `http://127.0.0.1:9222` after verifying the port LISTENs (stale `msedgewebview2.exe` renderers block it — kill + restart the app).
  - Drive `navigateToView({ view, subTab })` off `Symbol(view-navigation)` — never click labels.
  - `tab.evaluate` for DOM (`tab.run` has none); prefer MutationObserver over round trips. In evaluated strings avoid arrow-IIFEs and regex literals (CDP rejects them); use `function(){}` + `indexOf`.
  - Assert render → sort → drill, then `tab.errors()` empty; in-window only (external `localhost:1420` has no Tauri IPC). Native file dialogs and Tauri IPC are invisible from CDP eval — user picks the path, or use the dev-panel bundle context for `invoke`/`listen`.
- **Headless Linux (SSH / no desktop):** Tauri on Linux is WebKitGTK (no CDP) — drive the real app with `scripts/glogger-headless.py` (Xvfb + tauri-driver + WebKitWebDriver); recipe and gotchas in `docs/headless-linux.md`.
- Replay fixtures live **outside the crate** (`test_data/`, `docs/CDN-full-examples/`), reached via relative paths from `src-tauri` — breaks if run from another CWD.
- The release workflow gates releases with `npm run build` + `cargo test --lib` before bundling; ignored replay tests never run in CI.

## Linting

Before committing, lint every file type you changed and fix what the linter reports — local feedback first, not CI. Tools live in `mise.toml` (`mise install` fetches them); run from the repo root:

- `mise run lint` — the full push set (`lint:fast` slices + `lint:markdown-push` + `lint:parity-push` + `lint:typecheck` + `lint:clippy`), used by `lint:full` and CI references. `mise run lint:push` — diff-scoped pre-push hook entrypoint: runs `lint:fast` + `lint:markdown-push` + `lint:parity-push`; comment-only `rust`/`frontend` diffs (same classifier and fail-closed rules as `lint:scoped`; no executable tokens, attributes, item signatures, or user-facing string literal changes) skip both heavy slices (`lint:typecheck` + `lint:clippy`), while any remaining `rust`/`frontend`/`runall` scope, unknown scope, empty diff, `--files` synthetic mode, or base-resolution/classifier failure runs the full push set; docs-only, `.omp/config.yml`, and script-only diffs also skip both heavy slices. `mise run lint:full` — the full gate, push set plus `lint:test` + `test:frontend-helpers` + `test:board-tools` + `lint:audit` + `lint:constraints` (full/fallback Stage A; CI runs each gated `lint:*` slice individually — aggregate, push-only and advisory tasks are local-only). `mise run lint:scoped` — path-scoped Stage A gate for script/docs-only diffs: reads the CI path-filter scopes from `.github/workflows/lint.yml`, runs the always-run and matching slices, and skips Rust tests/clippy/frontend helper tests; comment-only `.rs`/`.ts`/`.vue` diffs (including files whose paths are risk-class, since comment-only diffs are not risk-class; string-literal/UI copy changes are not comment-only) exempt the heavy slices for that scope but keep its fast slices (`rust` → `lint:fmt`; `frontend` → `lint:format` + `lint:typecheck`), while any remaining rust/frontend/runall scope (Cargo/npm manifests included) falls back to `mise run lint:full`. Only the full vite bundle stays CI-only (`lint:build`, not in either — too slow even for push).

| File type | Linter | Covered by |
| --------- | ------ | ---------- |
| TS/Vue/JS (`.ts`, `.vue`) | vue-tsc (gated today) + prettier 3 defaults (no config file; `**/*.md` and specta-generated `src/types/*.specta.ts` excluded via `.prettierignore`); eslint (pending `npm i -D`) | `lint:fast` → `lint:format` (`npm run format:check`: `src/**/*.{ts,tsx,vue,css,scss}`, root `*.{ts,json,html}`, `.github/workflows/*.{yml,yaml}`; commit set, also in push via `lint:fast`); pre-push `lint:push` → `lint:typecheck` for frontend/rust/runall diffs (skipped for docs/script-only and comment-only diffs; string-literal/UI copy changes stay executable) (`npm run typecheck`, no bundle); CI adds `lint:build` (`npm run build`) + the format step on the frontend scope |
| TOS/CoC hard lines | `python scripts/check-glogger-constraints.py` | Game-interaction limits gate: `lint:full` + always-run in `lint:scoped` + CI `lint.yml` frontend job + release `validate` job (not in push `lint`/`lint:push`; install hooks with `python scripts/setup-hooks.py`) |
| IPC parity (window-shaped replays) | stock replays over `stall_events` carry the History window (`scripts/check-tauri-ipc-parity.py`) | `lint:fast` → `lint:parity-ipc` (commit set, also in push via `lint:fast`) |
| Python (`.py`) | ruff check + format --check (gated in CI; `ruff.toml` pins `line-length = 88`) | `lint:fast` → `ruff check scripts/`, `ruff format --check scripts/` (commit set, also in push via `lint:fast`) |
| YAML / Workflows (`.yml`) | yamllint + zizmor medium+ (config `.github/zizmor.yml`) + pinact (SHA pins + version comments) + arbitre (workflows, composite actions, Dependabot, shellcheck integration; config `.github/arbitre.yaml`; replaces actionlint) | `lint:fast` → `lint:yaml` (`yamllint .github/`, `zizmor -o --config .github/zizmor.yml --min-severity medium .github/workflows/`, `pinact run --check`, `pre-commit validate-config`; CI runs all via mise — stock runners can't run `pinact-action` (aqua bootstrap `command is not found`, v3.0.1, 2026-10-25), so CI installs mise via pinned `jdx/mise-action`) + `lint:arbitre` (`arbitre` repo scan; accepted release-cache drift in `.github/arbitre.yaml`; CI runs it in the yaml job on the `actions` scope) |
| Rust (`.rs`) | rustfmt (gated; tree formatted in the formatter-gates series) + clippy (gated, zero warnings) | `lint:fast` → `lint:fmt` (`cargo fmt -- --check` from `src-tauri/`; commit set, also in push via `lint:fast`); pre-push `lint:push` → clippy `-D warnings` entry for rust/frontend/runall diffs (skipped for docs/script-only and comment-only diffs; string-literal/UI copy changes stay executable) (full push set via `lint`/`lint:full`; `lint.yml:rust-tests` runs `cargo clippy --all-targets -- -D warnings` + the `lint:fmt` step) |
| Rust deps (`Cargo.lock`) | cargo-audit, gated (critical/high only, CVSS ≥ 7.0; unscored advisories block unless OSV confirms unrated-for-all-locked-versions) | `lint:full` → `python scripts/cargo-audit-gate.py` (not in push `lint`; needs `cargo install cargo-audit --locked`; single source of truth shared with CI `lint.yml: cargo-audit` — inline CVSS vector first, OSV max-score fallback per locked version; partial OSV failure with no blocking score fails closed; `--ignore <RUSTSEC-id>` only with justification, documented in the script) |
| Markdown (`.md`) | markdownlint-cli2 (changed-files gate: all hand-maintained docs; `CHANGELOG.md` excluded as generated, `release-notes/v*.md` excluded as triage-written) | commit `lint:fast` → `lint:markdown` (no-`--base`: staged + unstaged + unpushed commits; untracked files out of scope); pre-push `lint:push`/push `lint` → `lint:markdown-push` (`--push`: unpushed only, fail on worktree overlap); CI passes `--base`, same scope script; full-tree cleanup: `markdownlint-cli2 --fix --config .markdownlint-cli2.json "**/*.md" "!CHANGELOG.md"`; never invoke the linter directly on a file — always go through the `mise run lint:*` task so scope/exclusions apply |
| Commit-msg hook | warn-only prefix check (no linter) | `lint:fast` → `lint:commit` (`python scripts/check-commit-msg.py --self-test`; commit set, also in push via `lint:fast`) |
| Version sync (release staging + stamps) | `python scripts/check-version-sync.py` (+ `--self-test`) | `lint:fast` → `lint:version-sync` (commit set, also in push via `lint:fast`); CI `lint.yml:version-sync` job |
| Migration chain (SQLite) | `python scripts/check-migration-chain.py` (chain integrity always + `--added-since`: at most one new version vs base) | `lint:fast` → `lint:migrations` (commit set, also in push via `lint:fast`); CI `lint.yml` migration-chain step (explicit base: PR base on pull_request; push runs integrity only by design) |
| SQL prepare (SQLite) | `python scripts/check-sql-prepare.py` (+ `--self-test`): every static DML statement prepares against the dispatcher-order replayed schema (temp/export tables included; format!-built SQL skipped) | `lint:fast` → `lint:sql` (commit set, also in push via `lint:fast`); CI `lint.yml` SQL-prepare steps (path-scoped: `src-tauri/src/**/*.rs` + the script) |
| Watcher forms (Vue `watch`) | `python scripts/check-watch-forms.py` (+ `--self-test`): single-getter-array `watch(() => [...])` must be multi-source `watch([() => ...])` (reference-compare always fires; element-wise does not) | `lint:fast` → `lint:watchers` (commit set, also in push via `lint:fast`); CI `lint.yml` watcher-forms steps (path-scoped: `src/**/*.vue` + `src/**/*.ts` + the script) |
| Author-discipline (command registration, backfill wiring + self-test, store HMR, exec bit, doc orphans, hook/fold/scoped/push/scratch self-tests) | `python scripts/check-tauri-commands.py` (+ `--self-test`), `python scripts/check-store-hmr.py`, `python scripts/check-exec-bit.py`, `python scripts/check-doc-orphans.py`, `python scripts/setup-hooks.py --self-test`, `python scripts/todo-fold.py --self-test`, `python scripts/lint-scoped.py --self-test`, `python scripts/lint-push.py --self-test`, `python scripts/scratch-cleanup.py --self-test` | `lint:fast` → `lint:authoring` (commit set, also in push via `lint:fast`); CI `lint.yml` authoring job |
| Workflow expressions (`.yml`) | `scripts/check-workflow-expressions.py` (+ `--self-test`) | `lint:fast` → `lint:workflow` (identifier/LF/needs-output wiring/env declarations); CI runs it in the yaml job |
| Grid census (`.vue`) | `scripts/check-grid-standards.py` | `lint:fast` → `lint:grids` (`npm run check:grids`); CI gates on `src/**/*.vue`, the script, TODO.md and ux-standards.md |
| Review patterns (`.rs` + TS/Vue silence AST) | `scripts/check-review-patterns.py` (+ `--self-test`; AST helper `scripts/check-review-patterns-ast.mjs`) | `lint:fast` → `lint:review`; CI frontend job gates on `src-tauri/src/**/*.rs`, `src/**/*.ts`, `src/**/*.vue` + both scripts (installs npm deps for the AST helper) |
| Lint parity (config drift) | `scripts/check-lint-parity.py` (+ `--push`) | `lint:fast` → `lint:parity`; pre-push → `lint:parity-push`; CI yaml job runs `lint:parity` |

Not installed, add only if wanted: stylelint (CSS), eslint-plugin-jsonc (JSON validity), `gasa` (no mise package). Formatters are gated lint, not a separate job: prettier defaults (`lint:format`, no config file), `cargo fmt -- --check` (`lint:fmt`), `ruff format --check` (`lint:ruff`); Markdown stays markdownlint-owned and specta-generated types are prettier-ignored.

## Gotchas

- **`acceptHMRUpdate` on every Pinia store**: without it, `tauri dev` HMR leaves stale store singletons causing silent no-op bugs. Mirror the pattern at the bottom of `buildPlannerStore.ts`:

  ```ts
  if (import.meta.hot) {
    import.meta.hot.accept(acceptHMRUpdate(useBuildPlannerStore, import.meta.hot))
  }
  ```

  Only stores already migrated have it — add it when touching a store. (The old claim that stores use `persist: true` is wrong: no `pinia-plugin-persistedstate` exists; durability goes through the backend settings file or per-character DB rows.)
  Changing a composable export + its consumer in one HMR pass can unmount the widget — verify export changes with a reload, not just HMR. Guard recurring timers with `globalThis` so HMR re-execution does not double-tick.
- **Time math**: never parse display-formatted time strings (`formatTimeFull` honors 12/24h user setting; 12h strings break `tsToSeconds` → NaN). Parse machine formats; format only at render; guard comparisons with `Number.isFinite`. Week boundary is Eastern, owned by the frontend (`useStatehelmTracker.getCurrentWeekStart`) — the backend week helpers were deleted with the Player.log pipeline, so any new backend week logic must reuse the frontend's definition, or rows write into one week and filter into another.
- **TS casts in templates:** inline type literals in a template expression fail `vue-tsc` `TS1005` — shape rows in `computed` instead; `as number` / `as string` inside slots is fine (same for synthetic column keys hidden behind `as unknown as`).
- **SFC template root must be a single element:** a comment (or any node) before the root `<div>` makes the root a Fragment, which silently drops every fallthrough attribute (`class`/`style`/`ref`/native listeners) with no error — keep template comments *inside* the root element.
- **Shell quoting:** in the embedded bash shell, heredocs whose body contains `$` need `<< 'EOF'`; for complex or multiline `gh --body` text use `--body-file` (or stdin) rather than inline quoting.
- **Bash tool and routing:** omp's `bash` tool is the embedded bash 5.3 engine (not PowerShell) with an in-process git builtin; `git`, `npm`, `node`, `python`, and `mise` resolve directly, and `export VAR=...; cmd` works within one call. Shell `cat`/`grep`/`rg`/`find` blocks are intentional `bashInterceptor` routing to the dedicated `read`/`grep`/`glob`/`find` tools — don't work around them. Read-only git inspection uses `read git://...`; never wrap ordinary git in `eval` Node `execSync`. Never `cmd.exe /c` (user veto). Full routing matrix: `docs/agents/workflow-contract.md`.
- **Dev server service launch:** `export WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222; node node_modules/@tauri-apps/cli/tauri.js dev` as a named service (`glogger-dev`, ready log `Local:   http://localhost:1420/`); the `export …;` prefix works in the same command and the flag reaches WebView2 through the service env. Probe 9222 with `netstat -an`; kill with `taskkill //FI "IMAGENAME eq glogger.exe"` (double slash — single `/FI` is eaten by the shell). Never pipe the app service output into truncating commands.
- **Rust toolchain rejects `str::as_str` (E0658) and let-chains in `match` guards** — use plain `match` + nested `if`, compare `s < now_now.as_str()` via deref coercion.
- **Selective-commit tooling only sees tracked edits.** Make committable changes with `edit`; replay shell-applied hunks through `edit` before committing. Incident detail: `docs/agents/gotchas.md`.
- **Stale context fails closed:** carried-over plans/notebooks go stale when the branch moves without them (observed PR #202: resumed against a diverged notebook). Before acting on resumed instructions, reconcile — `git rev-parse --short HEAD`, `git status -sb`, and the PR head SHA via `read pr://<N>` vs the recorded values. If they mismatch, supersede the notebook first, then work.
- **Dev-DB wipe is move-never-delete, and only on request**: `taskkill /F /IM glogger.exe`, move `glogger.db` (+ `-wal`/`-shm`) from `%APPDATA%\glogger.Dev\` to a timestamped `db-backup-*` dir beside it; keep `settings.json` + `data/` (CDN cache). Full ritual lives in `skill://glogger-smoke`.
- `game-state-updated` payloads are domain lists — refresh only named domains.
- **Structural edits to `scripts/check-tauri-commands.py`:** replace the whole function from a fresh read, then run the script, its `--self-test`, and `ruff format --check` before the next edit. Detail: `docs/agents/gotchas.md`.
- **Avoid force-pushes to shared branches** — an accidental force-push once wiped `main` (restored via PR). `main` is the release branch; cut a release with bare `npm run release` (suggests the tag + confirms) or `npm run release vX.Y.Z`, which creates + pushes the annotated tag (zero commits — CI syncs the tag version and generates notes since the last *published* release). A tag whose Release run failed never published, so the next notes must still cover its commits (v1.3.8 → v1.3.9 dropped them and had to be repaired by hand). Avoid force-pushes to `main`.
- `scripts/bump-version.py` rewrites the release window title with a version-agnostic regex.
- Commit prefixes: `feat:`, `fix:`, `impv:`, `docs:`, `test:`, `build:` (`scripts/check-commit-msg.py` owns the list — `release:` and `Merge` commits are exempt; runs as the `commit-prefix` pre-commit hook). **PR titles carry the same prefix** — squash-merge subjects come from the PR title, and `next-version.py` reads them (plus squash-body `* type:` bullets) for the release bump; an unprefixed feature title under-bumps to patch (v1.7.1 instead of v1.8.0, 2026-10-30).
- **Bare `gh` commands may hit the wrong repo**: `gh` follows the per-clone default, which a fresh clone may resolve elsewhere — so bare `gh release view` can read the wrong repo's releases. Check with `gh repo set-default --view`; pin with `gh repo set-default Glogger-Team/glogger` (per-clone, not committed). Scripts MUST NOT rely on the default: pass `-R/--repo` explicitly (CI uses `${{ github.repository }}`).
- **Never kill `gh` (or git-to-GitHub) on a short timeout**: stored credentials may be expiring tokens `gh` refreshes mid-call (`gh auth status --json hosts` shows `refreshable` + `tokenExpiresAt`); killing during refresh spends the old refresh token without saving the new one and forces re-sign-in. Give `gh`/git network calls generous timeouts (minutes, not seconds); if you cannot wait, stop waiting but let the process finish instead of killing it. A `refresh_expired` auth state is unrecoverable non-interactively — ask the user to run `gh auth login`/`gh auth refresh`. Never cache `gh auth token` output (rotation invalidates it); re-fetch or use `gh api`.
- **Wait on PR events with `gh event listen`, not polling** (preview, github.com, verified live 2026-12-24): `gh event listen --resource https://github.com/<owner>/<repo>/pull/<N> --event com.github.pull_request.check_suite.status.changed.v1 --timeout 30m` streams CloudEvent JSON per line and exits 8 on timeout. Start the listener FIRST, wait for its "Listening for events" stderr line, then snapshot state once (`gh pr checks <N>`); after each event re-read checks once and re-listen — one check-suite event ≠ all suites done. Events before attach are never delivered (initial snapshot covers them); subscriptions expire in 24h and ids are reused per (resource, event set). Prefer this over `gh pr checks --watch` polling loops when waiting on reviews/CI/merge; `gh event subscription list` manages active subscriptions.
- **CI `startup_failure` with 0 jobs: stop and ask for the error text.** When a workflow run shows `startup_failure` with no jobs and no retrievable logs, the error text lives only in the Actions UI banner (the check-suite API confirms the conclusion but exposes `total_count: 0` check-runs; `gh run view --log` returns "log not found"; the `skill://gh` reference has no path to it). Do NOT bisect, toggle repo/org Actions settings, or push debug branches — that burns runs and risks real config for an unknown cause. Stop, report the run URL, and ask the user to paste the banner text from the run page.
- **CI zero runs for a pushed branch: platform-side, stop after one re-fire.** When no workflow runs exist at all for a pushed branch (`gh run list --branch <name>` empty while other branches trigger fine), the push event never reached Actions — not a config signal. If a PR is open, push one empty commit to re-fire `pull_request: synchronize`; if no PR exists yet, open one first (`lint.yml` push trigger covers only `main`, so a bare-branch push fires nothing — no empty commit will help). `workflow_dispatch` is the last resort. If a re-fire still yields zero runs, stop and say so. Do NOT stack debug pushes or re-derive the workflow — each push burns a full local gate (pre-push hook) and pollutes the PR for an event-delivery issue outside the checkout.
- **Release caches stay on, poison-narrowed**: `setup-node` `cache: npm` + `Swatinem/rust-cache` are kept (linux build is ~30 min without them). Safety comes from narrowing writers, not dropping caches: `rust-cache` gets `save-if: ${{ github.event_name == 'push' }}` so dispatched smoke tests restore but never save (only tag pushes write what releases read); no `pull_request` trigger exists so no untrusted run can poison either cache. `npm ci` (frozen lockfile) is the npm integrity anchor. Signing secrets stay repo-level (`TAURI_SIGNING_PRIVATE_KEY[_PASSWORD]`): environment-scoping them would require re-entering values nobody has on hand, and buys nothing here — a job that names an environment still sees repo-level secrets, so the split adds a second copy to rotate, not a narrower audience.

## Agent skills

### Issue tracker

Issues live in GitHub Issues for Glogger-Team/glogger — user and non-contributor reports only; AI work follow-ups and backlog go in TODO.md. See `docs/agents/issue-tracker.md`.

### Triage labels

Default five-label vocabulary (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: root `GLOSSARY.md` + `docs/adr/` (if the ADR directory exists; `docs/agents/domain.md` proceeds silently when it does not). See `docs/agents/domain.md`.
