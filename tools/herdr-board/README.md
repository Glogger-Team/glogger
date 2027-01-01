# herdr-board

Tracked sources for the personal herdr-app mods that render the orchestration
board (`.scratch/board.md`) in the glogger window. herdr-app loads mods from
`~/.config/herdr-app/`, so `install.py` copies these files there; edit here and
re-run the installer instead of editing the config copies.

## Scope: optional tooling, removable later

This directory and the related board scripts are **optional contributor
tooling for herdr-app users** — glogger itself does not require them. The Rust
app, frontend, release pipeline, and existing tests never import or invoke
them, and the CI gate is path-filtered so unrelated PRs pay no CI time. They
only act when a person runs them (`install.py` writes `~/.config/herdr-app`;
the scripts read `.scratch/board.md` and may call `gh` / `hc`).

If a future maintainer does not want herdr-related tooling in the repo, it can
be removed cleanly in one PR by deleting:

- `tools/herdr-board/`
- `scripts/board_md.py`, `scripts/board_model.py`, `scripts/board-hygiene.py`,
  `scripts/board-sync.py`
- the `board_tools` path filter/output/log lines and `board-tools` job in
  `.github/workflows/lint.yml`
- `[tasks."test:board-tools"]` and the `mise run test:board-tools` entry in
  `lint:full` in `mise.toml`
- the `board_tools` scope entry/`EXPECTED_SCOPES` item in
  `scripts/lint-scoped.py`
- the board-tooling notes in `AGENTS.md` (and the related
  `.scratch/inbox/herdr-board-*.md` captures, when present)

Installed copies already under `~/.config/herdr-app/mods/` are user-local and
are not touched by removing the repo files. No glogger feature, build, test,
or release depends on any of this, so removal needs no migration.

## Contents

| Path | Purpose |
|---|---|
| `mods/glogger-board/` | Right-column board panel + 420×720 overlay (`Status`, `Frontier`, `Raw` views, live agent join, PR state, filter/collapse, `Fix` title date, `Look defaults`). |
| `mods/agent-board-personal/` | Agent kanban tab (`Agents`): theme-aware columns, readable titles, blocked highlights, space filter, per-column collapse, 1100×640 overlay. |
| `parse.js` | One canonical parser shared by both mods and Python tooling (board tables, frontier groups with kind/claimRefs, own-PR refs, title-date helper, live-agent matching). |
| `parse-cli.mjs` | JSON stdin/stdout bridge over `parse.js` consumed by `scripts/board_model.py` (Python tooling reuses the JS parser — no Python parser duplicate). |
| `layouts/glogger.json` | The personal `glogger` layout (cloned from `main` with the board column). Opt-in install. |
| `keys-fragment.json` | `ctrl-shift-g` → `layout.toggle:board` binding. Opt-in install. |
| `install.py` | Copies mods + `parse.js` into herdr-app; optional layout/keys merge; `--check` drift report; `--self-test`. |
| `parse.test.mjs` | `node --test` pins for the parser and agent matcher. |

## Install

```sh
python tools/herdr-board/install.py            # mods + parse.js
python tools/herdr-board/install.py --layout   # also install layout if absent
python tools/herdr-board/install.py --keys     # add missing key bindings
python tools/herdr-board/install.py --dry-run --layout --keys  # preview every write
python tools/herdr-board/install.py --check    # report drift, write nothing
```

`--check` and `--dry-run` always inspect the six mod files; they also inspect
layout/keys only when `--layout` (`--force-layout`) / `--keys` are passed
(`--check --layout --keys` / `--dry-run --layout --keys` preview everything).
`--check` exits 1 when mod files drifted, a requested layout install is
needed, or a requested key binding would be added, and 0 when clean. A
differing existing layout without `--force-layout` is reported but not drift;
a conflicting existing key binding is kept and reported as conflict, not drift.
`--dry-run` previews every requested change and leaves layouts and keys
untouched. `--force-layout` overwrites an existing `layouts/glogger.json` (the
installer never touches an existing layout otherwise). `--keys` only adds
bindings that are missing and keeps every other key; when `keys.json` does not
exist it is left alone with a note (open herdr-app once so it writes the
default keymap, then re-run `--keys`). After installing, run
`herdr-app check ~/.config/herdr-app/mods/glogger-board` and
`herdr-app check ~/.config/herdr-app/mods/agent-board-personal`.

Mod and `parse.js` sources are pre-read before any target is touched, and every
target write (mods, layout, keys) goes to a temp file beside the target and is
atomically replaced. A mod/layout read or write `OSError`, a keys-fragment read
failure, or a keys write `OSError` (blocked directory, locked or non-file
target, etc.) is reported as `error: <path>: ...` plus a `N failed` summary and
exits nonzero instead of raising a traceback; a mod staging failure aborts
before any mod, layout, or keys target is replaced, and leftover temp files are
cleaned up. An unreadable or non-object `keys.json` remains a reported note
(unchanged, not drift), as before.

## Usage

- Board column: lives in the `glogger` layout; `ctrl-shift-g` toggles it.
- Board overlay from any layout: `herdr-app do mod.open --name glogger-board`
  (palette entry "glogger board").
- Agent kanban tab: `herdr-app do tab.new --name "Agents" --mod
  agent-board-personal --focus false`; overlay via `herdr-app do mod.open
  --name agent-board-personal` (palette "agent board").
- Both mods read `.scratch/board.md` (override per copy with `props.file`).
- Both mods gate polling timers on `window()?.visible` and refresh on the next
  visible tick (`glogger-board` honors its configurable `refresh_seconds`
  interval); `agent-board-personal` drops its redundant 30s notify timer.
- Related repo scripts: `scripts/board-hygiene.py` (title date, staleness,
  PR-state contradictions, done rows in ready groups, live snapshot age),
  `scripts/board-sync.py` (refresh the `<!-- board-sync -->` block),
  `scripts/board_md.py` (shared fence-aware board-sync marker scanner) and
  `scripts/board_model.py` (bridge to `parse.js` for Python tooling).

## Tests

CI gates these on the `board_tools` path filter (`tools/herdr-board/**`,
`scripts/board*.py`); locally run the same slice:

```sh
mise run test:board-tools
```

which runs `node --test tools/herdr-board/parse.test.mjs`,
`python scripts/board_md.py --self-test`,
`python scripts/board_model.py --self-test`,
`python scripts/board-hygiene.py --self-test`,
`python scripts/board-sync.py --self-test`, and
`python tools/herdr-board/install.py --self-test` (including fault-injection
checks for blocked directories and unwritable targets).
