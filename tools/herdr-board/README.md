# herdr-board

Tracked sources for the personal herdr-app mods that render the orchestration
board (`.scratch/board.md`) in the glogger window. herdr-app loads mods from
`~/.config/herdr-app/`, so `install.py` copies these files there; edit here and
re-run the installer instead of editing the config copies.

## Contents

| Path | Purpose |
|---|---|
| `mods/glogger-board/` | Right-column board panel + 420×720 overlay (`Status`, `Frontier`, `Raw` views, live agent join, PR state, filter/collapse, `Fix` title date, `Look defaults`). |
| `mods/agent-board-personal/` | Agent kanban tab (`Agents`): theme-aware columns, readable titles, blocked highlights, space filter, per-column collapse, 1100×640 overlay. |
| `parse.js` | One canonical parser shared by both mods (board tables, frontier groups, title-date helper, live-agent matching). |
| `layouts/glogger.json` | The personal `glogger` layout (cloned from `main` with the board column). Opt-in install. |
| `keys-fragment.json` | `ctrl-shift-g` → `layout.toggle:board` binding. Opt-in install. |
| `install.py` | Copies mods + `parse.js` into herdr-app; optional layout/keys merge; `--check` drift report; `--self-test`. |
| `parse.test.mjs` | `node --test` pins for the parser and agent matcher. |

## Install

```sh
python tools/herdr-board/install.py            # mods + parse.js
python tools/herdr-board/install.py --layout   # also install layout if absent
python tools/herdr-board/install.py --keys     # add missing key bindings
python tools/herdr-board/install.py --dry-run  # preview every write, including layout/keys
python tools/herdr-board/install.py --check    # report drift, write nothing
```

`--dry-run` previews every write and leaves layouts and keys untouched.
`--check` exits 1 when mods drifted, a layout install is needed, or a key
binding would be added; a differing existing layout without `--force-layout`
is reported but not drift. `--force-layout` overwrites an existing
`layouts/glogger.json` (the installer never touches an existing layout
otherwise). `--keys` only adds bindings that are missing and keeps every other
key in `keys.json`. After installing, run
`herdr-app check ~/.config/herdr-app/mods/glogger-board` and
`herdr-app check ~/.config/herdr-app/mods/agent-board-personal`.

## Usage

- Board column: lives in the `glogger` layout; `ctrl-shift-g` toggles it.
- Board overlay from any layout: `herdr-app do mod.open --name glogger-board`
  (palette entry "glogger board").
- Agent kanban tab: `herdr-app do tab.new --name "Agents" --mod
  agent-board-personal --focus false`; overlay via `herdr-app do mod.open
  --name agent-board-personal` (palette "agent board").
- Both mods read `.scratch/board.md` (override per copy with `props.file`).
- Related repo scripts: `scripts/board-hygiene.py` (title date, staleness,
  PR-state contradictions, done rows in ready groups, live snapshot age) and
  `scripts/board-sync.py` (refresh the `<!-- board-sync -->` block).

## Tests

```sh
node --test tools/herdr-board/parse.test.mjs
python tools/herdr-board/install.py --self-test
python scripts/board-hygiene.py --self-test
```
