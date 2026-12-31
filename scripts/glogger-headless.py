#!/usr/bin/env python3
"""Run and drive the glogger Tauri app headlessly on Linux.

Linux Tauri uses WebKitGTK, which has no CDP endpoint. This script drives the
real app through the WebDriver stack instead: Xvfb (virtual display) +
tauri-driver + WebKitWebDriver. JavaScript runs in the page's main world, so
``window.__TAURI_INTERNALS__.invoke(...)`` reaches the real Rust backend, and
screenshots are captured from the X display with ImageMagick ``import``.

Usage: python scripts/glogger-headless.py <command> [args]
Run ``python scripts/glogger-headless.py help`` for the command list.
See docs/headless-linux.md for the full walkthrough.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request
from datetime import UTC, datetime
from pathlib import Path

HOME = Path.home()
STATE_DIR = Path(
    os.environ.get(
        "GLOGGER_HEADLESS_STATE", HOME / ".local" / "state" / "glogger-headless"
    )
)
PROFILE_DATA_HOME = Path(
    os.environ.get("GLOGGER_DATA_HOME", HOME / ".local" / "share" / "glogger-headless")
)
DISPLAY_NUM = os.environ.get("GLOGGER_DISPLAY", "99")
SCREEN = os.environ.get("GLOGGER_SCREEN", "1600x1000x24")
DRIVER_PORT = int(os.environ.get("GLOGGER_DRIVER_PORT", "4444"))
NATIVE_PORT = int(os.environ.get("GLOGGER_NATIVE_PORT", "4445"))
VITE_PORT = int(os.environ.get("GLOGGER_VITE_PORT", "1420"))

REPO = Path(os.environ.get("GLOGGER_REPO", str(Path(__file__).resolve().parent.parent)))


def _cargo_target_dir() -> Path:
    explicit = os.environ.get("CARGO_TARGET_DIR")
    if explicit:
        p = Path(explicit)
        if not p.is_absolute():
            # build_app() runs cargo from REPO/src-tauri.
            p = (REPO / "src-tauri" / p).resolve()
        return p
    # Per-worktree default: raw dev builds stay isolated (shared cache is only
    # for lint/test via scripts/cargo-shared-target.py).
    return REPO / "src-tauri" / "target"


CARGO_TARGET_DIR = _cargo_target_dir()
BINARY = CARGO_TARGET_DIR / "debug" / "glogger"

VITE_LOG = STATE_DIR / "vite.log"
DRIVER_LOG = STATE_DIR / "driver.log"
XVFB_LOG = STATE_DIR / "xvfb.log"
SESSION_FILE = STATE_DIR / "session.json"

PID_FILES = {
    "xvfb": STATE_DIR / "xvfb.pid",
    "vite": STATE_DIR / "vite.pid",
    "driver": STATE_DIR / "driver.pid",
}

ELEMENT_KEY = "element-6066-11e4-a52e-4f735466cecf"
PORT_OWNER_MARKERS = (
    "vite",
    "tauri-driver",
    "WebKitWebDriver",
    "/debug/glogger",
)

SPECIAL_KEYS = {
    "Enter": "\ue007",
    "Tab": "\ue004",
    "Escape": "\ue00c",
    "Backspace": "\ue003",
    "Delete": "\ue017",
    "ArrowUp": "\ue013",
    "ArrowDown": "\ue015",
    "ArrowLeft": "\ue012",
    "ArrowRight": "\ue014",
    "Space": "\ue00d",
    "Home": "\ue011",
    "End": "\ue010",
    "PageUp": "\ue00e",
    "PageDown": "\ue00f",
}


class HeadlessError(Exception):
    """User-facing failure; printed without a traceback."""


# --- small helpers ---------------------------------------------------------


def read_pid(path: Path) -> int | None:
    try:
        pid = int(path.read_text().strip())
    except (OSError, ValueError):
        return None
    return pid if pid > 0 else None


def pid_alive(pid: int | None) -> bool:
    if not pid:
        return False
    try:
        os.kill(pid, 0)
    except PermissionError:
        return True
    except OSError:
        return False
    return True


def write_pid(path: Path, pid: int) -> None:
    path.write_text(f"{pid}\n")


def port_open(port: int, host: str = "127.0.0.1", timeout: float = 0.3) -> bool:
    try:
        with socket.create_connection((host, port), timeout=timeout):
            return True
    except OSError:
        return False


def wait_for(label: str, check, timeout: float = 30.0, interval: float = 0.2) -> None:
    deadline = time.monotonic() + timeout
    while True:
        if check():
            return
        if time.monotonic() > deadline:
            raise HeadlessError(f"timed out waiting for {label}")
        time.sleep(interval)


def spawn_detached(cmd: list[str], log_path: Path, **kwargs) -> int:
    with log_path.open("a") as log_file:
        child = subprocess.Popen(
            cmd,
            stdin=subprocess.DEVNULL,
            stdout=log_file,
            stderr=subprocess.STDOUT,
            start_new_session=True,
            **kwargs,
        )
    return child.pid


def tail_file(path: Path, lines: int) -> str:
    try:
        text = path.read_text()
    except OSError:
        return f"({path} not found)"
    return "\n".join(text.splitlines()[-lines:])


def load_session() -> dict | None:
    try:
        data = json.loads(SESSION_FILE.read_text())
    except (OSError, json.JSONDecodeError):
        return None
    return data if data.get("sessionId") else None


def save_session(data: dict) -> None:
    SESSION_FILE.write_text(json.dumps(data, indent=2) + "\n")


def clear_session() -> None:
    try:
        SESSION_FILE.unlink()
    except OSError:
        pass


def require_session() -> dict:
    session = load_session()
    if not session:
        raise HeadlessError("no active session — run: glogger-headless start")
    return session


def print_value(value) -> None:
    if isinstance(value, str):
        print(value)
    else:
        print(json.dumps(value, indent=2))


def missing_tools(names: list[str]) -> list[str]:
    return [name for name in names if shutil.which(name) is None]


def install_hint(missing: list[str]) -> str:
    lines = [f"missing required tool(s): {', '.join(missing)}", "install:"]
    if {"Xvfb", "WebKitWebDriver", "import"} & set(missing):
        lines.append(
            "  sudo apt-get install -y xvfb imagemagick "
            "webkitgtk-webdriver  # Ubuntu 24.04: webkit2gtk-driver"
        )
    if "tauri-driver" in missing:
        lines.append("  cargo install tauri-driver --locked")
    return "\n".join(lines)


# --- WebDriver HTTP --------------------------------------------------------


def _parse_wd_payload(raw: str) -> object:
    try:
        payload = json.loads(raw)
    except json.JSONDecodeError as exc:
        raise HeadlessError(f"invalid WebDriver response: {raw[:400]}") from exc
    if isinstance(payload, dict) and "value" in payload:
        value = payload["value"]
        if isinstance(value, dict) and "error" in value:
            message = value.get("message") or ""
            raise HeadlessError(f"{value['error']}: {message}")
        return value
    return payload


def wd(method: str, path: str, body: object | None = None) -> object:
    url = f"http://127.0.0.1:{DRIVER_PORT}{path}"
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(url, data=data, method=method)
    if data is not None:
        request.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(request, timeout=180) as response:
            raw = response.read().decode()
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode()
        try:
            payload = json.loads(raw)
        except json.JSONDecodeError as err:
            raise HeadlessError(f"WebDriver HTTP {exc.code}: {raw[:400]}") from err
        value = payload.get("value") if isinstance(payload, dict) else None
        if isinstance(value, dict) and "error" in value:
            message = value.get("message") or ""
            raise HeadlessError(f"{value['error']}: {message}") from exc
        raise HeadlessError(f"WebDriver HTTP {exc.code}: {raw[:400]}") from exc
    except (urllib.error.URLError, TimeoutError, OSError) as exc:
        raise HeadlessError(
            f"cannot reach tauri-driver on :{DRIVER_PORT} ({exc}) — "
            "run: glogger-headless start"
        ) from exc
    return _parse_wd_payload(raw)


def find_element(session_id: str, selector: str) -> str:
    value = wd(
        "POST",
        f"/session/{session_id}/element",
        {"using": "css selector", "value": selector},
    )
    if not isinstance(value, dict) or ELEMENT_KEY not in value:
        raise HeadlessError(f"element lookup returned no element for {selector!r}")
    return value[ELEMENT_KEY]


def exec_sync(session_id: str, script: str, args: list | None = None) -> object:
    return wd(
        "POST",
        f"/session/{session_id}/execute/sync",
        {"script": script, "args": args or []},
    )


# --- daemon lifecycle ------------------------------------------------------


def ensure_xvfb() -> dict:
    socket_path = Path(f"/tmp/.X11-unix/X{DISPLAY_NUM}")
    pid = read_pid(PID_FILES["xvfb"])
    if pid_alive(pid) and socket_path.exists():
        return {"reused": True, "pid": pid}
    if socket_path.exists():
        # Display exists but was not started by this script (no pidfile).
        return {"reused": True, "pid": None}
    missing = missing_tools(["Xvfb"])
    if missing:
        raise HeadlessError(install_hint(missing))
    pid = spawn_detached(
        ["Xvfb", f":{DISPLAY_NUM}", "-screen", "0", SCREEN, "-nolisten", "tcp", "-ac"],
        XVFB_LOG,
        cwd=STATE_DIR,
    )
    write_pid(PID_FILES["xvfb"], pid)
    wait_for(f"Xvfb :{DISPLAY_NUM}", socket_path.exists, timeout=10, interval=0.1)
    return {"reused": False, "pid": pid}


def ensure_vite() -> dict:
    if port_open(VITE_PORT):
        return {"reused": True, "pid": None}
    missing = missing_tools(["npm"])
    if missing:
        raise HeadlessError(install_hint(missing))
    pid = spawn_detached(["npm", "run", "dev"], VITE_LOG, cwd=REPO)
    write_pid(PID_FILES["vite"], pid)
    wait_for(f"Vite on :{VITE_PORT}", lambda: port_open(VITE_PORT), timeout=30)
    return {"reused": False, "pid": pid}


def ensure_driver() -> dict:
    if port_open(DRIVER_PORT):
        if not port_open(NATIVE_PORT):
            raise HeadlessError(
                f"port {DRIVER_PORT} is in use but native WebDriver port "
                f"{NATIVE_PORT} is not — stale tauri-driver?"
            )
        return {"reused": True, "pid": None}
    missing = missing_tools(["tauri-driver", "WebKitWebDriver"])
    if missing:
        raise HeadlessError(install_hint(missing))
    env = {
        **os.environ,
        "DISPLAY": f":{DISPLAY_NUM}",
        "XDG_DATA_HOME": str(PROFILE_DATA_HOME),
        "WEBKIT_DISABLE_DMABUF_RENDERER": "1",
        "WEBKIT_DISABLE_COMPOSITING_MODE": "1",
        "LIBGL_ALWAYS_SOFTWARE": "1",
    }
    pid = spawn_detached(
        [
            "tauri-driver",
            "--port",
            str(DRIVER_PORT),
            "--native-port",
            str(NATIVE_PORT),
        ],
        DRIVER_LOG,
        cwd=REPO,
        env=env,
    )
    write_pid(PID_FILES["driver"], pid)
    wait_for(
        f"tauri-driver on :{DRIVER_PORT}",
        lambda: port_open(DRIVER_PORT) and port_open(NATIVE_PORT),
        timeout=15,
        interval=0.15,
    )
    return {"reused": False, "pid": pid}


def build_app() -> None:
    src_tauri = REPO / "src-tauri"
    print(
        f"[glogger-headless] cargo build ({src_tauri}, CARGO_TARGET_DIR={CARGO_TARGET_DIR})",
        file=sys.stderr,
    )
    env = {**os.environ, "CARGO_TARGET_DIR": str(CARGO_TARGET_DIR)}
    result = subprocess.run(["cargo", "build"], cwd=src_tauri, env=env, check=False)
    if result.returncode != 0:
        raise HeadlessError(f"cargo build failed (exit {result.returncode})")


def wait_page_ready(session_id: str) -> None:
    deadline = time.monotonic() + 30
    while True:
        try:
            ready = exec_sync(
                session_id,
                'var root = document.querySelector("#app") || document.body;\n'
                'return document.readyState !== "loading" && !!root '
                "&& root.children.length > 0;",
            )
            if ready is True:
                return
        except HeadlessError:
            pass  # page still swapping documents; retry until the deadline
        if time.monotonic() > deadline:
            raise HeadlessError("timed out waiting for the app page to mount")
        time.sleep(0.15)


def create_session(binary: Path) -> str:
    if not binary.exists():
        raise HeadlessError(
            f"app binary not found: {binary} — run: glogger-headless build"
        )
    # pageLoadStrategy "none" skips WebDriver's default document wait; we poll
    # the mounted Vue app instead (the app's own readiness, not the load event).
    value = wd(
        "POST",
        "/session",
        {
            "capabilities": {
                "alwaysMatch": {
                    "pageLoadStrategy": "none",
                    "tauri:options": {"application": str(binary), "args": []},
                }
            }
        },
    )
    if not isinstance(value, dict) or "sessionId" not in value:
        raise HeadlessError("WebDriver session creation returned no sessionId")
    session_id = value["sessionId"]
    save_session(
        {
            "sessionId": session_id,
            "binary": str(binary),
            "startedAt": datetime.now(UTC).isoformat(),
        }
    )
    try:
        wait_page_ready(session_id)
    except HeadlessError:
        try:
            wd("DELETE", f"/session/{session_id}")
        except HeadlessError:
            pass
        clear_session()
        raise
    return session_id


def delete_current_session() -> bool:
    session = load_session()
    if not session:
        return False
    try:
        wd("DELETE", f"/session/{session['sessionId']}")
    except HeadlessError:
        # Session half-dead (app exited, driver killed): nothing to close.
        pass
    clear_session()
    return True


def kill_pid_file(name: str) -> None:
    path = PID_FILES[name]
    pid = read_pid(path)
    if pid_alive(pid):
        # Spawned detached, so the child is a process-group leader; signalling
        # the group takes down wrappers (npm) together with their children.
        try:
            os.killpg(pid, signal.SIGTERM)
        except OSError:
            try:
                os.kill(pid, signal.SIGTERM)
            except OSError:
                pass
    try:
        path.unlink()
    except OSError:
        pass


def matching_listener_pids(port: int) -> list[int]:
    """Listener PIDs on a port that look like our daemons (never unrelated ones)."""
    if shutil.which("ss") is None:
        return []
    result = subprocess.run(
        ["ss", "-tlnp"], capture_output=True, text=True, check=False
    )
    if result.returncode != 0:
        return []
    pids: set[int] = set()
    for line in result.stdout.splitlines():
        if f":{port} " not in line:
            continue
        for match in re.finditer(r"pid=(\d+)", line):
            pid = int(match.group(1))
            try:
                cmdline = (
                    Path(f"/proc/{pid}/cmdline")
                    .read_bytes()
                    .decode(errors="replace")
                    .replace("\0", " ")
                )
            except OSError:
                continue
            if any(marker in cmdline for marker in PORT_OWNER_MARKERS):
                pids.add(pid)
    return sorted(pids)


def kill_port_orphans() -> None:
    for port in (DRIVER_PORT, NATIVE_PORT, VITE_PORT):
        for pid in matching_listener_pids(port):
            try:
                os.kill(pid, signal.SIGTERM)
            except OSError:
                pass


# --- commands --------------------------------------------------------------


def cmd_start(opts: dict) -> None:
    if opts["build"] or not BINARY.exists():
        build_app()
    binary = Path(opts["binary"]) if opts["binary"] else BINARY
    xvfb = ensure_xvfb()
    vite = ensure_vite()
    driver = ensure_driver()

    session = load_session()
    reused_session = False
    if session:
        try:
            wd("GET", f"/session/{session['sessionId']}/url")
            reused_session = True
        except HeadlessError:
            clear_session()
            session = None
    if not session:
        session_id = create_session(binary)
        session = json.loads(SESSION_FILE.read_text())
        assert session["sessionId"] == session_id
    else:
        binary = Path(session["binary"])

    info = {
        "sessionId": session["sessionId"],
        "reusedSession": reused_session,
        "binary": str(binary),
        "display": f":{DISPLAY_NUM}",
        "driver": f"http://127.0.0.1:{DRIVER_PORT}",
        "vite": f"http://localhost:{VITE_PORT}",
        "profile": str(PROFILE_DATA_HOME / "glogger.Dev"),
        "daemons": {
            "xvfb": ("reused" if xvfb["reused"] else f"started pid {xvfb['pid']}"),
            "vite": ("reused" if vite["reused"] else f"started pid {vite['pid']}"),
            "driver": (
                "reused" if driver["reused"] else f"started pid {driver['pid']}"
            ),
        },
    }
    print(json.dumps(info, indent=2))


def cmd_stop() -> None:
    closed = delete_current_session()
    for name in ("driver", "vite", "xvfb"):
        kill_pid_file(name)
    time.sleep(0.5)
    kill_port_orphans()
    time.sleep(0.5)
    still = [port for port in (DRIVER_PORT, NATIVE_PORT, VITE_PORT) if port_open(port)]
    print(json.dumps({"closedSession": closed, "stillListening": still}, indent=2))


def cmd_relaunch() -> None:
    delete_current_session()
    time.sleep(0.5)
    driver = ensure_driver()
    if driver["reused"] and not port_open(NATIVE_PORT):
        raise HeadlessError("tauri-driver is not running — run: glogger-headless start")
    session_id = create_session(BINARY)
    print(json.dumps({"sessionId": session_id, "binary": str(BINARY)}, indent=2))


def classify_script(script: str) -> str:
    trimmed = script.strip()
    if trimmed.startswith("return") or ";" in trimmed or "\n" in trimmed:
        return trimmed
    return f"return ({trimmed});"


def cmd_eval(args: list[str], opts: dict) -> None:
    script = " ".join(args)
    if not script:
        raise HeadlessError("usage: glogger-headless eval <js-expression|--raw script>")
    session = require_session()
    body = script if opts["raw"] else classify_script(script)
    print_value(exec_sync(session["sessionId"], body))


def cmd_invoke(args: list[str]) -> None:
    if not args:
        raise HeadlessError("usage: glogger-headless invoke <command> [json-args]")
    command = args[0]
    parsed_args: object = {}
    if len(args) > 1 and args[1]:
        try:
            parsed_args = json.loads(args[1])
        except json.JSONDecodeError as exc:
            raise HeadlessError(f"invalid JSON args: {exc}") from exc
    session = require_session()
    value = wd(
        "POST",
        f"/session/{session['sessionId']}/execute/async",
        {
            "script": (
                "var cb = arguments[arguments.length - 1];\n"
                "Promise.resolve(window.__TAURI_INTERNALS__"
                ".invoke(arguments[0], arguments[1])).then(\n"
                "  function (v) { cb({ ok: true, value: v }); },\n"
                "  function (e) { cb({ ok: false, error: "
                "String((e && e.message) || e) }); }\n"
                ");"
            ),
            "args": [command, parsed_args],
        },
    )
    if not isinstance(value, dict) or not value.get("ok"):
        error = value.get("error") if isinstance(value, dict) else None
        raise HeadlessError(f"invoke {command} failed: {error or 'unknown error'}")
    print_value(value.get("value"))


def cmd_shot(args: list[str]) -> None:
    if shutil.which("import") is None:
        raise HeadlessError(install_hint(["import"]))
    if args:
        out = Path(args[0])
    else:
        stamp = datetime.now(UTC).strftime("%Y%m%dT%H%M%S-%fZ")
        out = STATE_DIR / f"shot-{stamp}.png"
    result = subprocess.run(
        ["import", "-window", "root", str(out)],
        env={**os.environ, "DISPLAY": f":{DISPLAY_NUM}"},
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        detail = result.stderr.strip() or f"exit {result.returncode}"
        raise HeadlessError(f"import failed: {detail}")
    print(str(out))


def cmd_click(args: list[str]) -> None:
    if not args:
        raise HeadlessError("usage: glogger-headless click <css-selector>")
    selector = args[0]
    session = require_session()
    session_id = session["sessionId"]
    element_id = find_element(session_id, selector)
    wd("POST", f"/session/{session_id}/element/{element_id}/click", {})
    print_value({"clicked": selector})


def cmd_clicktext(args: list[str]) -> None:
    text = " ".join(args)
    if not text:
        raise HeadlessError("usage: glogger-headless clicktext <visible-text>")
    session = require_session()
    session_id = session["sessionId"]
    marker = f"data-gh-click-{int(time.time() * 1000)}"
    found = exec_sync(
        session_id,
        "var want = arguments[0].trim();\n"
        'var sel = \'button, a, [role="button"], '
        'input[type="submit"], input[type="button"], label\';\n'
        "var nodes = Array.prototype.slice.call("
        "document.querySelectorAll(sel));\n"
        "var hit = nodes.filter(function (el) {\n"
        "  return (el.innerText || el.value || '').trim() === want "
        "&& !el.disabled;\n"
        "})[0];\n"
        "if (!hit) {\n"
        "  var names = nodes.map(function (el) {\n"
        "    return (el.innerText || el.value || '').trim();\n"
        "  }).filter(function (t) { return t; });\n"
        "  return { found: false, candidates: names };\n"
        "}\n"
        "hit.setAttribute(arguments[1], '1');\n"
        "return { found: true };",
        [text, marker],
    )
    if not isinstance(found, dict) or not found.get("found"):
        candidates = found.get("candidates", []) if isinstance(found, dict) else []
        raise HeadlessError(
            f"no clickable element with exact text {text!r}; "
            f"candidates: {json.dumps(candidates)}"
        )
    element_id = find_element(session_id, f"[{marker}]")
    wd("POST", f"/session/{session_id}/element/{element_id}/click", {})
    try:
        exec_sync(
            session_id,
            "var el = document.querySelector(arguments[0]); "
            "if (el) el.removeAttribute(arguments[0]);",
            [f"[{marker}]"],
        )
    except HeadlessError:
        pass
    print_value({"clickedText": text})


def cmd_type(args: list[str]) -> None:
    if not args:
        raise HeadlessError("usage: glogger-headless type <css-selector> <text>")
    selector = args[0]
    text = " ".join(args[1:])
    session = require_session()
    session_id = session["sessionId"]
    element_id = find_element(session_id, selector)
    # WebKitWebDriver's element/clear returns success but leaves the value
    # intact, so typing into a prefilled input concatenates. Clear through the
    # native value setter and fire an input event so Vue's v-model sees it.
    # Reject non-text controls and disabled/readonly inputs before mutating:
    # the setter would still change state even though the following Send Keys
    # fails (or is ignored), leaving a failed `type` partially applied.
    cleared = exec_sync(
        session_id,
        "var el = document.querySelector(arguments[0]);\n"
        "if (!el) return { ok: false, reason: 'not found' };\n"
        "var tag = el.tagName;\n"
        "if (tag !== 'INPUT' && tag !== 'TEXTAREA') "
        "return { ok: false, reason: 'not an input or textarea: ' + tag };\n"
        "if (tag === 'INPUT') {\n"
        "  var textTypes = ['text', 'search', 'url', 'tel', 'email', "
        "'password', 'number'];\n"
        "  if (textTypes.indexOf(el.type) === -1) "
        "return { ok: false, reason: 'not a text input: type=' + el.type };\n"
        "}\n"
        "if (el.disabled) return { ok: false, reason: 'element is disabled' };\n"
        "if (el.readOnly) return { ok: false, reason: 'element is readonly' };\n"
        "el.focus();\n"
        "if (document.activeElement !== el) "
        "return { ok: false, reason: 'element cannot take focus' };\n"
        "var proto = tag === 'TEXTAREA' "
        "? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;\n"
        "var desc = Object.getOwnPropertyDescriptor(proto, 'value');\n"
        "if (desc && desc.set) desc.set.call(el, ''); "
        "else el.value = '';\n"
        "el.dispatchEvent(new Event('input', { bubbles: true }));\n"
        "return { ok: true };",
        [selector],
    )
    if not isinstance(cleared, dict) or not cleared.get("ok"):
        reason = cleared.get("reason") if isinstance(cleared, dict) else "unknown error"
        raise HeadlessError(f"cannot clear {selector!r}: {reason}")
    wd(
        "POST",
        f"/session/{session_id}/element/{element_id}/value",
        {"text": text},
    )
    print_value({"typed": text, "into": selector})


def cmd_keys(args: list[str]) -> None:
    if not args:
        raise HeadlessError("usage: glogger-headless keys <key> [key...]")
    session = require_session()
    session_id = session["sessionId"]
    for name in args:
        value = SPECIAL_KEYS.get(name)
        if value is None and len(name) == 1:
            value = name
        if value is None:
            known = ", ".join(SPECIAL_KEYS)
            raise HeadlessError(f"unknown key {name}; known: {known}")
        wd(
            "POST",
            f"/session/{session_id}/actions",
            {
                "actions": [
                    {
                        "type": "key",
                        "id": "keyboard",
                        "actions": [
                            {"type": "keyDown", "value": value},
                            {"type": "keyUp", "value": value},
                        ],
                    }
                ]
            },
        )
    print_value({"keys": args})


def cmd_goto(args: list[str]) -> None:
    if not args:
        raise HeadlessError("usage: glogger-headless goto <url|/path>")
    target = args[0]
    url = f"http://localhost:{VITE_PORT}{target}" if target.startswith("/") else target
    session = require_session()
    wd("POST", f"/session/{session['sessionId']}/url", {"url": url})
    print_value({"url": url})


def cmd_logs(args: list[str]) -> None:
    lines = 80
    i = 0
    while i < len(args):
        if args[i] in ("--lines", "-n") and i + 1 < len(args):
            try:
                lines = int(args[i + 1])
            except ValueError:
                pass
            i += 1
        i += 1
    for label, path, count in (
        ("vite", VITE_LOG, lines),
        ("driver", DRIVER_LOG, lines),
        ("xvfb", XVFB_LOG, min(lines, 20)),
    ):
        print(f"--- {label} ({path}) ---")
        print(tail_file(path, count))


def cmd_status() -> None:
    out: dict = {
        "repo": str(REPO),
        "binary": str(BINARY),
        "binaryExists": BINARY.exists(),
        "display": f":{DISPLAY_NUM}",
        "profile": str(PROFILE_DATA_HOME / "glogger.Dev"),
        "daemons": {},
    }
    for name, path in PID_FILES.items():
        pid = read_pid(path)
        out["daemons"][name] = {"pid": pid, "alive": pid_alive(pid)}
    out["ports"] = {
        "vite": port_open(VITE_PORT),
        "driver": port_open(DRIVER_PORT),
        "nativeDriver": port_open(NATIVE_PORT),
    }
    session = load_session()
    out["session"] = (
        {
            "sessionId": session["sessionId"],
            "binary": session.get("binary"),
            "startedAt": session.get("startedAt"),
        }
        if session
        else None
    )
    if session:
        try:
            out["url"] = wd("GET", f"/session/{session['sessionId']}/url")
            out["title"] = wd("GET", f"/session/{session['sessionId']}/title")
        except HeadlessError as exc:
            out["sessionError"] = str(exc)
    print(json.dumps(out, indent=2))


def cmd_build() -> None:
    build_app()
    print(json.dumps({"built": str(BINARY), "exists": BINARY.exists()}, indent=2))


def usage() -> None:
    print(
        f"""glogger-headless — drive glogger headlessly on Linux (Xvfb + WebDriver)

Repo: {REPO}
Profile: {PROFILE_DATA_HOME / "glogger.Dev"}

Lifecycle:
  start [--build] [--binary <path>]   start Xvfb/vite/tauri-driver + app session
  stop                                delete session and stop started daemons
  relaunch                            recreate the app session (after build)
  build                               cargo build the debug binary
  status                              JSON status of pids, ports, session

Inspect / drive:
  eval <expr> | eval --raw <script>   run JS in the app page (main world; IPC works)
  invoke <command> [json-args]        call a Tauri backend command (awaited)
  shot [path]                         screenshot the virtual display (PNG)
  click <css-selector>                WebDriver click
  clicktext <visible-text>            click a button/link by exact visible text
  type <css-selector> <text>          clear + type into an input
  keys <key> [key...]                 send keys (Enter, Tab, Escape, ...)
  goto <url|/path>                    navigate the page (e.g. /dev-panel.html)
  logs [--lines N]                    tail vite/driver/xvfb logs
"""
    )


COMMANDS = {
    "start": lambda args, opts: cmd_start(opts),
    "stop": lambda args, opts: cmd_stop(),
    "relaunch": lambda args, opts: cmd_relaunch(),
    "build": lambda args, opts: cmd_build(),
    "status": lambda args, opts: cmd_status(),
    "eval": cmd_eval,
    "invoke": lambda args, opts: cmd_invoke(args),
    "shot": lambda args, opts: cmd_shot(args),
    "click": lambda args, opts: cmd_click(args),
    "clicktext": lambda args, opts: cmd_clicktext(args),
    "type": lambda args, opts: cmd_type(args),
    "keys": lambda args, opts: cmd_keys(args),
    "goto": lambda args, opts: cmd_goto(args),
    "logs": lambda args, opts: cmd_logs(args),
    "help": lambda args, opts: usage(),
    "--help": lambda args, opts: usage(),
    "-h": lambda args, opts: usage(),
}


def parse_args(argv: list[str]) -> tuple[str, list[str], dict]:
    if not argv:
        return "help", [], {"raw": False, "build": False, "binary": None}
    command = argv[0]
    opts = {"raw": False, "build": False, "binary": None}
    args: list[str] = []
    i = 1
    while i < len(argv):
        arg = argv[i]
        if arg == "--raw":
            opts["raw"] = True
        elif arg == "--build":
            opts["build"] = True
        elif arg == "--binary":
            i += 1
            if i >= len(argv):
                raise HeadlessError("--binary requires a path")
            opts["binary"] = argv[i]
        else:
            args.append(arg)
        i += 1
    return command, args, opts


def main(argv: list[str]) -> int:
    try:
        command, args, opts = parse_args(argv)
        handler = COMMANDS.get(command)
        if handler is None:
            print(f"unknown command: {command}\n", file=sys.stderr)
            usage()
            return 2
        if command not in ("help", "--help", "-h"):
            if sys.platform != "linux":
                raise HeadlessError(
                    "glogger-headless requires Linux (WebKitGTK + Xvfb); "
                    "on Windows use the CDP smoke recipe in skill://glogger-smoke"
                )
            STATE_DIR.mkdir(parents=True, exist_ok=True)
            PROFILE_DATA_HOME.mkdir(parents=True, exist_ok=True)
        handler(args, opts)
        return 0
    except HeadlessError as exc:
        print(str(exc), file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
