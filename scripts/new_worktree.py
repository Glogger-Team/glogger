#!/usr/bin/env python3
"""Cut a git worktree for a Ticket and install its node_modules.

Usage: mise run worktree <branch> [base] [--path <dir>]
   or: python scripts/new_worktree.py <branch> [base] [--path <dir>]

Defaults: base `main`; path `.herdr/worktrees/glogger/<slug>` where slug
is the branch with `/` replaced by `-` (mirrors the fanout layout).
Runs `mise exec -- npm install` in the new checkout: every worktree needs
its own node_modules (lockfile-pinned, ~10s) or both the A gate and the
pre-push lint:typecheck fail on missing vue-tsc.
"""

import argparse
import hashlib
import os
import subprocess
import sys
from pathlib import Path


def run(cmd, **kw):
    r = subprocess.run(cmd, check=False, capture_output=True, text=True, **kw)
    if r.returncode != 0:
        print(f"Error: {' '.join(cmd)}\n{(r.stderr or r.stdout).strip()}")
        sys.exit(1)
    return r.stdout.strip()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("branch")
    ap.add_argument("base", nargs="?", default="main")
    ap.add_argument("--path", default=None)
    args = ap.parse_args()
    root = Path.cwd()
    slug = args.branch.replace("/", "-")
    # Sibling of the repo root, mirroring the fanout layout — never inside
    # the repo tree (nested worktrees confuse tooling and pollute status).
    path = (
        Path(args.path)
        if args.path
        else root.parent / ".herdr" / "worktrees" / "glogger" / slug
    )

    if run(["git", "branch", "--list", args.branch]):
        print(f"Error: local branch {args.branch} already exists.")
        return 1
    if run(["git", "ls-remote", "--heads", "origin", args.branch]):
        print(f"Error: remote branch {args.branch} already exists.")
        return 1
    if path.exists():
        print(f"Error: {path} already exists.")
        return 1

    run(["git", "worktree", "add", "-b", args.branch, str(path), args.base])
    run(["mise", "exec", "--", "npm", "install"], cwd=str(path))
    base_sha = run(["git", "rev-parse", args.base])
    # Cut-time baseline: setup (npm install) can stamp tracked files
    # (observed: package-lock.json M dirt). Record what the cut owned so a
    # later "dirty tree" triages in one read — setup-owned, preserve never drop.
    manifest = path.parent / f"{slug}.cut-baseline"
    status = run(["git", "status", "--porcelain"], cwd=str(path))
    lock = path / "package-lock.json"
    lock_hash = (
        hashlib.sha256(lock.read_bytes()).hexdigest() if lock.exists() else "absent"
    )
    manifest.write_text(
        f"base: {args.base} {base_sha}\nstatus-at-cut:\n{status}\npackage-lock-sha256: {lock_hash}\n"
    )
    print(f"Baseline: {manifest}")
    explicit_target = os.environ.get("CARGO_TARGET_DIR")
    if explicit_target:
        print(
            "Cargo target (explicit CARGO_TARGET_DIR passthrough; lint/test guard bypassed): "
            f"{explicit_target} (caller owns the target dir; raw cargo/tauri dev use {path / 'src-tauri' / 'target'})"
        )
    else:
        home = os.environ.get("HOME") or os.environ.get("USERPROFILE")
        if home:
            shared_target = str(Path(home) / ".cache" / "glogger" / "cargo-target")
            label = "Cargo target (lint/test guarded shared)"
        else:
            # Mirrors cargo-shared-target.py's no-HOME fallback resolved inside
            # the new worktree (the script lives in the new checkout).
            shared_target = str(path / "src-tauri" / "target")
            label = "Cargo target (lint/test shared fallback; no HOME/USERPROFILE)"
        print(
            f"{label}: {shared_target} (owner-stamp cleans glogger on worktree switch; "
            "raw cargo/tauri dev use src-tauri/target)"
        )
    print(
        "TODO closeout guard: before adding a TODO.md hunk run "
        "`python scripts/todo-fold.py --check-closeout`; if another open PR "
        "touches TODO.md, defer the hunk (single-owner rule in "
        "docs/agents/workflow-contract.md § Ticket and backlog workflow)."
    )
    print(f"Ready: {path} on {args.branch} (node_modules installed).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
