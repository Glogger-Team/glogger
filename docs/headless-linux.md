# Headless Linux Development

Running and live-driving the real glogger Tauri app on a Linux box with no
desktop session (SSH, CI, containers): build the debug binary, start it on a
virtual X display, and drive the WebKitGTK webview over WebDriver.

## Why not CDP

Tauri uses a platform webview: **WebView2 on Windows** (Chromium, CDP) and
**WebKitGTK on Linux**. WebKitGTK has no CDP endpoint — the Windows CDP recipe
in `skill://glogger-smoke` does not apply here, and the harness browser/CDP
tools cannot attach to it.

The Linux automation interface is **WebDriver**:

- `Xvfb` provides a headless X display.
- `tauri-driver` wraps `WebKitWebDriver`, the native WebKitGTK WebDriver.
- `scripts/glogger-headless.py` orchestrates all three and exposes small
  commands for the live loop (`eval`, `invoke`, `shot`, `click`, …).

Because WebDriver's script execution runs in the page's **main world**,
`window.__TAURI_INTERNALS__.invoke(...)` is directly available — unlike Windows
CDP, where the Tauri IPC bridge is hidden in an isolated world. Backend
commands can be called straight from the automation script.

## Prerequisites

Linux with Rust (rustup), Node 24+, and npm (the repo's `mise.toml` pins the
toolchain; `mise install` fetches it). Plus system packages:

```bash
# Ubuntu 24.04 / Debian
sudo apt-get install -y \
  libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf \
  xvfb imagemagick webkit2gtk-driver

# Ubuntu 26.04+ — the WebDriver package was renamed (provides WebKitWebDriver)
sudo apt-get install -y xvfb imagemagick webkitgtk-webdriver

cargo install tauri-driver --locked
```

Check the four binaries the script uses: `Xvfb`, `WebKitWebDriver`,
`tauri-driver`, and ImageMagick's `import` (screenshots). `start` fails with
the matching install hint when one is missing.

## Quickstart

```bash
# First run: builds the debug glogger binary ($CARGO_TARGET_DIR/debug/glogger;
# defaults to the shared per-user cargo target from mise.toml), starts Xvfb :99,
# Vite :1420, tauri-driver :4444, and creates a WebDriver session.
python scripts/glogger-headless.py start

python scripts/glogger-headless.py shot /tmp/glogger.png
python scripts/glogger-headless.py eval 'document.body.innerText.slice(0, 200)'
python scripts/glogger-headless.py invoke get_settings_file_path
python scripts/glogger-headless.py logs

python scripts/glogger-headless.py stop
```

## Commands

| Command | What it does |
| --- | --- |
| `start [--build] [--binary PATH]` | Ensure Xvfb, Vite, `tauri-driver`, and an app session. `--build` runs `cargo build` first (also automatic when the debug binary is missing). `--binary` launches a different binary. |
| `stop` | Delete the WebDriver session, stop started daemons, reap orphaned listeners on the Vite/driver ports. |
| `relaunch` | Close and recreate the app session (keeps Xvfb, Vite, driver). Use after `build`. |
| `build` | `cargo build` in `src-tauri/`. |
| `status` | JSON: daemon PIDs, ports, session, URL, title. |
| `eval <expr>` / `eval --raw <script>` | Run JS in the app page. Bare expressions are wrapped in `return (...)`; expressions with `;`/newlines or `--raw` run as a function body. Synchronous only — use `invoke` for promises. |
| `invoke <command> [json-args]` | Call a Tauri backend command and await the result. |
| `shot [path]` | Screenshot the X display (`import -window root`), default under the state dir. |
| `click <css>` | WebDriver click on a CSS selector. |
| `clicktext <text>` | Click a button/link by exact visible text (disabled elements are skipped and candidates are listed on a miss). |
| `type <css> <text>` | Replace the value of a text input or textarea and type into it. |
| `keys <key...>` | Send keys (`Enter`, `Tab`, `Escape`, arrows, single characters). |
| `goto <url\|/path>` | Navigate the page; `/dev-panel.html` opens the dev panel, `/` restores the app. |
| `logs [--lines N]` | Tail the Vite, driver, and Xvfb logs. |

Environment overrides: `GLOGGER_DATA_HOME` (profile root, default
`~/.local/share/glogger-headless`), `GLOGGER_HEADLESS_STATE` (logs/pids/session,
default `~/.local/state/glogger-headless`), `GLOGGER_DISPLAY` (`:99`),
`GLOGGER_SCREEN` (`1600x1000x24`), `GLOGGER_REPO`, and the three ports.

## Development loop

- **Frontend:** edits hot-reload through Vite into the running webview — no
  relaunch needed.
- **Rust:** `python scripts/glogger-headless.py build` then
  `python scripts/glogger-headless.py relaunch`.
- **Backend logs:** `startup_log!` lines and plugin errors land in
  `~/.local/state/glogger-headless/driver.log` (the app inherits the driver's
  stdout/stderr). **Browser console** lines (`console.log`/`console.error`) are
  forwarded by Vite into `vite.log` (`vite.config.ts` sets `forwardConsole`).
  Both are shown by `logs`.

## Profile and data

The script isolates its app data with `XDG_DATA_HOME=~/.local/share/glogger-headless`,
so the profile is `~/.local/share/glogger-headless/glogger.Dev` — separate
from any local desktop profile. First `start` runs the setup wizard and
downloads the CDN game data (~240 MB) into that profile.

There is no game log directory on a headless Linux box. To smoke real screens:

1. Create a fixture folder with `ChatLogs/`, `Reports/`, `Books/` (for
   example copy exports/reports from `test_data/` or a dev machine).
2. Point `game_data_path` at it in the profile's `settings.json` while the app
   is stopped (or enter the path in the setup wizard, then press Enter to
   validate and click Next).
3. Optionally set `db_path` to a copied database for real data.

The profile and the CLI state dir are safe to delete to start clean (move the
DB rather than deleting it if you care about the data).

## Driving recipe (analogue of the Windows smoke)

1. `start`, verify with `status` (URL `http://localhost:1420/`), and take a
   `shot`.
2. Drive through DOM/JS with `eval` — prefer real clicks (`click`/`clicktext`)
   for UI interactions and `invoke` for command-level checks.
3. Inputs validate on blur/Enter (backend validation is async): after `type`,
   send `keys Enter` (or `eval 'document.activeElement.blur()'`), then poll
   with `eval` (validation rows, or the `disabled` state of
   `button.btn-primary` — not its label: the Next label stays `Next` during
   path validation and only shows `Saving…` after it is clicked) before
   clicking a button whose enabled state depends on the value.
4. Assert render → interaction → state with `eval`/`invoke`, then a `shot`,
   and check `logs` for forwarded console errors and backend errors.
5. `goto /dev-panel.html` for the dev panel; `goto /` to return.

## Limitations and gotchas

- **Session creation blocks ~30 s** inside WebKitWebDriver even though the app
  logs ready in a few seconds. The script polls the mounted page itself
  (`pageLoadStrategy: none`); first `start` also includes the Rust build. Stick
  to Vite HMR and `relaunch` only for Rust changes.
- **Native GTK dialogs are invisible to WebDriver** (the wizard's Browse
  button opens an OS folder picker). Type paths into inputs instead.
- **CSS selectors only** for `click`/`type`; there is no XPath support. Some
  elements have no explicit attribute you might assume — e.g. the wizard's
  path input has no `type` attribute, so `input[type="text"]` matches nothing;
  use `input` or `.input`.
- **Automation mode** sets `navigator.webdriver = true` and may keep web
  storage ephemeral. glogger's durable state is SQLite + `settings.json`, so
  app behavior is unaffected; `localStorage` (pinned NPCs, timer presets) is
  the only casualty — user timers persist in SQLite once a character/server
  identity is active.
- **One app instance per profile**: the single-instance guard binds a loopback
  port derived from the identifier + app-data dir. Two sessions on the same
  profile refuse to start the second app; use a different `GLOGGER_DATA_HOME`
  for a second instance.
- **Screenshots use ImageMagick `import`** against the X root window;
  WebKitWebDriver's screenshot endpoint is unreliable under Xvfb.
- **Linux-only script**: on Windows, use the CDP recipe in
  `skill://glogger-smoke` instead.

## Troubleshooting

- `cannot reach tauri-driver`: daemons are not running — run `start`; check
  `status` and `logs`.
- `missing required tool(s)`: install the package(s) printed in the hint;
  `WebKitWebDriver` must be on `PATH`.
- Stale session/process after a crash: `stop` then `start`; `stop` reaps
  orphaned listeners on ports 1420/4444/4445 that belong to these tools.
- `no clickable element ... candidates: [...]`: the element is disabled or its
  visible label differs; inspect with `eval` first.
- Blank/black screenshot: confirm `status` reports a live session and the
  display in use is `:99` (or `GLOGGER_DISPLAY`); check `xvfb.log`.
