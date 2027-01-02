#!/usr/bin/env python3
"""Build the shipped glogger.Personal-free release flavour (identifier glogger.Release).

Python port of scripts/release-build.sh (stdlib only).
"""

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def _explicit_cargo_target_dir() -> str | None:
    explicit = os.environ.get("CARGO_TARGET_DIR")
    if not explicit:
        return None
    p = Path(explicit)
    if not p.is_absolute():
        # Cargo runs from src-tauri; resolve relative paths to that cwd.
        p = (ROOT / "src-tauri" / p).resolve()
    return str(p)


def main(argv: list[str]) -> int:
    configs = ["--config", "src-tauri/tauri.release.conf.json"]
    if not os.environ.get("TAURI_SIGNING_PRIVATE_KEY", ""):
        print(
            "note: TAURI_SIGNING_PRIVATE_KEY unset -> "
            "building without updater artifacts (local install only)"
        )
        configs += ["--config", '{"bundle":{"createUpdaterArtifacts":false}}']
    target_dir = _explicit_cargo_target_dir()
    env = os.environ.copy()
    if target_dir:
        env["CARGO_TARGET_DIR"] = target_dir
        print(f"note: CARGO_TARGET_DIR={target_dir}")
    else:
        # An empty inherited CARGO_TARGET_DIR must behave like unset so tauri
        # build keeps the per-worktree default.
        env.pop("CARGO_TARGET_DIR", None)
        # Per-worktree default (src-tauri/target) — keep release builds isolated.
        print(
            f"note: CARGO_TARGET_DIR={ROOT / 'src-tauri' / 'target'} (per-worktree default)"
        )
    cmd = ["node", "node_modules/@tauri-apps/cli/tauri.js", "build", *configs, *argv]
    proc = subprocess.run(cmd, check=False, cwd=ROOT, env=env)
    return proc.returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
