---
name: glogger-release
description: Operate the glogger canonical repo — integrate tested work into the main branch, build/install the glogger.Release daily driver (npm run tauri:build), cut a signed release (npm run release), keep %APPDATA%\glogger.Release data safe, and treat upstream (crisp-oddio) as an optional read-only reference.
---

# Glogger — Daily Driver & Release Pipeline

## Overview

This repo (`Glogger-Team/glogger`) is the canonical home of glogger, successor of the `cprivitere/glogger-twinkleoftoes` fork of `crisp-oddio/glogger-oddio`. It owns its config, release pipeline, update channel and branch line: `main` is both the source of truth and the release branch. Upstream is an optional read-only reference (`git fetch upstream && git merge upstream/<branch>`), never a PR target.

## Quick reference

| Task | Command |
|---|---|
| Integrate tested work | Through a PR per `docs/agents/workflow-contract.md` (feature branch → review loop → merge); build the daily driver from updated `main` |
| Verify before build | `cd src-tauri && cargo test --lib`; `npm run build` if frontend touched |
| Build daily driver | `npm run tauri:build` (from repo root; unsigned locally unless a key is set — see *Auto-update*) |
| Installer output | Local Windows build: `src-tauri/target/release/bundle/nsis/*.exe` (per-worktree default; macOS/Linux installers only come from CI — this box has no cross toolchain) |
| Publish a release | `npm run release vX.Y.Z` (creates + pushes annotated tag, zero commits; CI syncs the tag version, generates notes since the last *published* release, builds + signs + publishes Windows/macOS(aarch64)/Linux and refreshes the update channel) |
| Dry-run the release pipeline | `gh workflow run release.yml --repo Glogger-Team/glogger -f ref=<tag\|main> -f publish=false` — builds all three platforms, creates no release |
| Install/update | Run the NSIS setup — appdata `%APPDATA%\glogger.Release` is preserved on reinstall. Once a signed build is installed, the app updates itself (banner in the header / Help → Changelog) |
| Signing key material | `~/.tauri/glogger.key` + `.password` (outside the repo) ↔ repo secrets `TAURI_SIGNING_PRIVATE_KEY[_PASSWORD]`; pubkey in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`, key ID `E39F2150244B82CA`) |
| Fresh data copy | Close glogger → copy `%APPDATA%\glogger.Release\{glogger.db,glogger.db-wal,glogger.db-shm,settings.json}` |
| Type check only | `npm run build` (vue-tsc) |

## Decision rules

- **Which profile is the user running?** Window title: `glogger v<ver>` = the installed daily driver (appdata `glogger.Release`, data persists forever). `EXPERIMENTAL` = sandbox that re-seeds from the Release dir on each version bump — never treat its data as valuable. `DEV` = `npm run tauri dev` scratch DB (`glogger.Dev`).
- **Where does new work live?** Committed work lives on `feature/<name>` branches cut from `main` and merges through a PR after the workflow contract's review loop (`docs/agents/workflow-contract.md`) — never commit to `main` directly. Commit prefixes are owned by `scripts/check-commit-msg.py`.
- **Upstream is a reference remote:** absorb upstream fixes with `git fetch upstream && git merge upstream/<branch>`. Expect conflicts in the config/CI files this repo owns (`tauri.conf.json` updater block, `tauri.release.conf.json`, `scripts/*`, `.github/workflows/release.yml`, `AGENTS.md`) — resolve toward this repo's values. Never open a PR against `crisp-oddio/glogger-oddio`.
- **DB safety:** copy DBs only when the source app is closed; copy `glogger.db` + `-wal` + `-shm` together; verify with count-diff (`words_of_power`, `character_resuscitations`). Migrations are upward-only — never open a newer-schema DB with an older build.

## Build pipeline details

1. Pre-flight: confirm branch = `main`, tree clean (`git status --short`).
2. Verify: `cargo test --lib` (src-tauri dir) + `npm run build` if TS changed.
3. Build: `npm run tauri:build`. NSIS bundle lands in `src-tauri/target/release/bundle/nsis/` (per-worktree target).
4. Install: run the setup exe (installs to `%LOCALAPPDATA%\glogger\`, does not touch the data dir).
5. Smoke: launch → title `glogger v<ver>` → confirm recent events (log positions advance). Visual QA beyond that is owned by `skill://glogger-smoke` (CDP recipe, in-window only).

### Platforms shipped (CI matrix in `.github/workflows/release.yml`)

| Runner | Target | Artifacts |
|---|---|---|
| `windows-latest` | `x86_64-pc-windows-msvc` | NSIS setup (`.exe` + updater `.sig`; default tauri-action names) |
| `macos-latest` | `aarch64-apple-darwin` (`--target`) | `.dmg` + updater `.app.tar.gz` (+`.sig`; default tauri-action names) |
| `ubuntu-latest` | `x86_64-unknown-linux-gnu` | `.deb` + `.AppImage` (+ updater `.sig`; default tauri-action names) |
| `ubuntu-latest` + gnome-51 container (`.github/workflows/flatpak.yml`) | flatpak-builder | `glogger.flatpak`, attached by the same release run via `workflow_call` |

Each matrix job runs `cargo test --lib` on its own OS before building, so a release also proves the
crate compiles and tests on macOS/Linux. `latest.json` carries `windows-x86_64`, `darwin-aarch64` and
`linux-x86_64` (the Flatpak has no updater entry — it is a separate, unmanaged install).
macOS builds are unsigned (no Apple certificate) → users right-click → Open. Intel Macs are not covered
(aarch64 only, same as upstream). The matrix creates the Release as a draft;
the channel job verifies every binary + `.sig`, then publishes the Release,
attaches `latest.json` (CI-generated notes), and refreshes `updater-latest`;
the Flatpak Workflow can be smoke-tested with
`gh workflow run flatpak.yml -f tag=<tag> -f publish=false`.

## Data recovery / resync

If the Release DB drifts stale: close ALL gloggers, copy the four files into `%APPDATA%\glogger.Release\` (overwrite), relaunch. Migrations run on the copy at launch (upward-only).

## Known hazards (this machine, Windows)

- Hooks are **opt-in per clone**: `python scripts/setup-hooks.py` installs the pre-commit/pre-push/commit-msg stages via pre-commit plus directly-written post-checkout (npm sync) and post-merge/post-rewrite (runs `scripts/todo-fold.py --from-hook` on `main` when `.scratch/inbox/*.md` exists, the tree has no tracked changes, local `main` at `origin/main` after fetch, and no open PR; same fold as `mise run todo:fold`) hooks. Pre-push runs `mise run lint:push` (diff-scoped: fast slices + markdown/parity push; comment-only rust/frontend diffs skip typecheck + clippy via the shared classifier/fail-closed rules, while string-literal/UI copy changes remain executable; full push set typecheck/clippy for remaining rust/frontend/runall, unknown scope, empty diff, or base/classifier failure; docs/script-only diffs skip the heavy slices; test/audit moved to manual `mise run lint:full` + CI, constraints to `mise run lint:full` / `mise run lint:scoped` + CI) and blocks a failing push; the hard-line scanner `scripts/check-glogger-constraints.py` owns the machine patterns (TOS prose in `docs/research/glogger-game-interaction-limits.md` is one slice); CI lint + release `validate` re-check.

- PowerShell 5.1 mangles `git commit -m` here-strings with double quotes → `git commit -F <file>`.
- `src-tauri/Cargo.toml` phantom CRLF diff in `git status` — leave uncommitted.
- npm only (Node 24). No bun/yarn/pnpm.
- Do not run two glogger instances against the same data dir simultaneously.
- `version:bump` does NOT wipe the daily-driver data; it DOES wipe Experimental data — that's by design.
- Updater signing (`bundle.createUpdaterArtifacts: true` in `tauri.conf.json`): a build **fails** without `TAURI_SIGNING_PRIVATE_KEY`, but `npm run tauri:build` runs `scripts/release-build.py`, which injects a `createUpdaterArtifacts:false` override when the variable is unset — so local builds stay unsigned and working. Never publish an unsigned build: the channel job hard-fails when a platform's `.sig` is missing.
- **Auto-update correctness:** the `pubkey` in `src-tauri/tauri.conf.json` must be the public half of the repo's `TAURI_SIGNING_PRIVATE_KEY` secret, and the endpoint must stay the `updater-latest` channel tag. If either drifts, every update is silently rejected (`check()` succeeds, install fails verification) — see *Auto-update & signing* in `reference.md`.

## Deep reference

Branch map, seed-gate internals, and upstream-merge details: read `skill://glogger-release/reference.md` (same directory as this file).
