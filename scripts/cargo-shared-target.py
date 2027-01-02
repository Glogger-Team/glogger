#!/usr/bin/env python3
"""Guard a shared Cargo target dir for lint/test builds across worktrees.

Fresh worktrees share compiled deps (warm cache) but workspace-root crate
artifacts (glogger) are not safe to reuse across worktrees: Cargo hashes path
packages by workspace-relative path, so different worktrees can produce the same
metadata for different source. This wrapper serializes access and cleans only the
local `glogger` package when the target dir's owner worktree changes.

Usage:
  python scripts/cargo-shared-target.py <cargo args...>
  python scripts/cargo-shared-target.py --self-test

Environment:
- CARGO_TARGET_DIR (non-empty): passthrough. The caller owns isolation (CI
  rust-cache job, benchmark target-bench, explicit user override). Setting it
  to the shared cache path bypasses the lock/owner guard; do not do that from
  multiple worktrees — use `mise run lint:clippy` / `lint:test` (mise runs
  this script from `src-tauri/`, as Cargo expects).
- CARGO_SHARED_TARGET_DIR: test/override for the shared target dir.
- CARGO_SHARED_TARGET_WORKTREE_ROOT: test/override for owner identity.
- GLOGGER_CARGO_BIN: cargo executable (default: cargo), test hook. Accepts a
  shell command string or a JSON string list (safe for paths with spaces).

Cache growth: the shared target dir holds dependency artifacts for all
worktrees. Reclaim space by removing the shared cache dir while no guarded
cargo runs (`~/.cache/glogger/cargo-target` default; no-HOME fallback is the
invoking checkout's `src-tauri/target`). A bare `cargo clean` or
`cargo clean -p` inside one worktree deletes artifacts for every worktree
using that target dir (cold rebuild ~90s), so prefer deleting the directory
explicitly when you mean to reset the shared cache.
"""

from __future__ import annotations

import os
import shlex
import subprocess
import sys
import tempfile
from contextlib import contextmanager
from pathlib import Path

LOCK_NAME = ".glogger-cargo.lock"
OWNER_NAME = ".glogger-cargo-owner"
IGNORE_NAMES = {LOCK_NAME, OWNER_NAME}


def _repo_root() -> Path:
    return Path(__file__).resolve().parent.parent


def _norm_owner(path: str | Path) -> str:
    resolved = str(Path(path).resolve())
    return os.path.normcase(resolved) if os.name == "nt" else resolved


def resolve_shared_target_dir(env: dict[str, str] | None = None) -> Path:
    env = os.environ if env is None else env
    override = env.get("CARGO_SHARED_TARGET_DIR")
    if override:
        return Path(override)
    home = env.get("HOME") or env.get("USERPROFILE")
    if home:
        return Path(home) / ".cache" / "glogger" / "cargo-target"
    return _repo_root() / "src-tauri" / "target"


def resolve_worktree_root(env: dict[str, str] | None = None) -> Path:
    env = os.environ if env is None else env
    override = env.get("CARGO_SHARED_TARGET_WORKTREE_ROOT")
    if override:
        return Path(override)
    return _repo_root()


def has_build_artifacts(target_dir: Path) -> bool:
    if not target_dir.exists():
        return False
    for child in target_dir.iterdir():
        if child.name not in IGNORE_NAMES:
            return True
    return False


def read_owner(target_dir: Path) -> str | None:
    path = target_dir / OWNER_NAME
    try:
        return path.read_text(encoding="utf-8").strip() or None
    except OSError:
        return None


def write_owner(target_dir: Path, owner: str) -> None:
    (target_dir / OWNER_NAME).write_text(owner + "\n", encoding="utf-8")


def should_clean(target_dir: Path, owner: str) -> tuple[bool, str]:
    existing = read_owner(target_dir)
    if existing is None:
        if has_build_artifacts(target_dir):
            return True, "missing-owner-with-artifacts"
        return False, "missing-owner-empty"
    if _norm_owner(existing) != _norm_owner(owner):
        return True, "owner-changed"
    return False, "same-owner"


@contextmanager
def exclusive_lock(target_dir: Path):
    target_dir.mkdir(parents=True, exist_ok=True)
    lock_path = target_dir / LOCK_NAME
    fd = os.open(str(lock_path), os.O_RDWR | os.O_CREAT)
    try:
        if os.name == "nt":
            import msvcrt
            import time

            # LK_LOCK only retries ~10x1s then raises OSError; cargo can run for
            # minutes, so acquire with LK_NBLCK in a retry loop (indefinite).
            acquired = False
            announced = False
            while not acquired:
                try:
                    msvcrt.locking(fd, msvcrt.LK_NBLCK, 1)
                    acquired = True
                except OSError:
                    if not announced:
                        print(
                            "cargo-shared-target: waiting for cargo target lock",
                            file=sys.stderr,
                        )
                        announced = True
                    time.sleep(0.2)
        else:
            import fcntl

            fcntl.flock(fd, fcntl.LOCK_EX)
        yield
    finally:
        try:
            if os.name == "nt":
                import msvcrt

                try:
                    msvcrt.locking(fd, msvcrt.LK_UNLCK, 1)
                except OSError:
                    pass
            else:
                import fcntl

                fcntl.flock(fd, fcntl.LOCK_UN)
        finally:
            os.close(fd)


def cargo_argv(env: dict[str, str] | None = None) -> list[str]:
    env = os.environ if env is None else env
    raw = env.get("GLOGGER_CARGO_BIN", "cargo")
    if raw.lstrip().startswith("["):
        import json

        parsed = json.loads(raw)
        if isinstance(parsed, list) and all(isinstance(part, str) for part in parsed):
            return parsed
    if os.name == "nt":
        # shlex posix=False keeps quoting characters; strip a matched outer
        # quote pair (list2cmdline output) so paths with spaces stay intact.
        parts = shlex.split(raw, posix=False)
        return [
            part[1:-1] if len(part) >= 2 and part[0] == part[-1] == '"' else part
            for part in parts
        ]
    return shlex.split(raw)


def run_cargo(args: list[str], *, cwd: Path, env: dict[str, str]) -> int:
    return subprocess.call(cargo_argv(env) + args, cwd=str(cwd), env=env)


def clean_glogger(*, cwd: Path, env: dict[str, str]) -> None:
    for extra in ([], ["--release"]):
        rc = run_cargo(["clean", "-p", "glogger", *extra], cwd=cwd, env=env)
        if rc != 0:
            raise SystemExit(rc)


def main(argv: list[str], *, env: dict[str, str] | None = None) -> int:
    env = dict(os.environ if env is None else env)
    if argv and argv[0] == "--self-test":
        return self_test()

    cargo_args = argv
    if not cargo_args:
        print(
            "usage: cargo-shared-target.py <cargo args...> | --self-test",
            file=sys.stderr,
        )
        return 2

    explicit = env.get("CARGO_TARGET_DIR")
    if explicit:
        return run_cargo(cargo_args, cwd=Path.cwd(), env=env)

    shared_target = resolve_shared_target_dir(env)
    owner = _norm_owner(resolve_worktree_root(env))
    env_with_target = {**env, "CARGO_TARGET_DIR": str(shared_target)}

    with exclusive_lock(shared_target):
        clean, reason = should_clean(shared_target, owner)
        if clean:
            print(
                f"cargo-shared-target: {reason}; cleaning glogger in {shared_target} for {owner}",
                file=sys.stderr,
            )
            clean_glogger(cwd=Path.cwd(), env=env_with_target)
        write_owner(shared_target, owner)

        # Hold the lock for the entire cargo invocation so concurrent worktrees
        # serialize (no cross-worktree clean/rebuild race).
        return run_cargo(cargo_args, cwd=Path.cwd(), env=env_with_target)


def self_test() -> int:
    import json

    failures: list[str] = []

    def ok(name: str, cond: bool, detail: str = "") -> None:
        if cond:
            print(f"ok - {name}")
        else:
            failures.append(name)
            print(f"not ok - {name}{(': ' + detail) if detail else ''}")

    with tempfile.TemporaryDirectory(prefix="cargo-shared-target-test-") as tmp_s:
        tmp = Path(tmp_s)
        shim_dir = tmp / "dir with space"
        shim_dir.mkdir()
        shim = shim_dir / "shim.py"
        shim.write_text(
            "import json, os, sys, pathlib\n"
            "log = pathlib.Path(os.environ['SHIM_LOG'])\n"
            "rows = json.loads(log.read_text()) if log.exists() else []\n"
            "rows.append({'argv': sys.argv[1:], 'cwd': os.getcwd(), 'ctd': os.environ.get('CARGO_TARGET_DIR')})\n"
            "log.write_text(json.dumps(rows))\n"
            "raise SystemExit(int(os.environ.get('SHIM_EXIT', '0')))\n",
            encoding="utf-8",
        )
        log = tmp / "log.json"

        def run_case(args: list[str], **extra_env: str) -> tuple[int, list[dict]]:
            if log.exists():
                log.unlink()
            env = os.environ.copy()
            cargo_bin = [sys.executable, str(shim)]
            env["GLOGGER_CARGO_BIN"] = json.dumps(cargo_bin)
            env["SHIM_LOG"] = str(log)
            env.pop("CARGO_TARGET_DIR", None)
            env.update(extra_env)
            rc = main(args, env=env)
            rows = json.loads(log.read_text()) if log.exists() else []
            return rc, rows

        # passthrough on explicit CARGO_TARGET_DIR (shared override must stay unused)
        passthrough_shared = tmp / "passthrough-shared"
        rc, rows = run_case(
            ["test", "--lib"],
            CARGO_TARGET_DIR="/explicit/target",
            CARGO_SHARED_TARGET_DIR=str(passthrough_shared),
        )
        ok("passthrough exit", rc == 0)
        ok("passthrough invokes cargo once", len(rows) == 1, str(rows))
        ok("passthrough keeps args", rows[0]["argv"] == ["test", "--lib"], str(rows))
        ok(
            "passthrough keeps explicit CARGO_TARGET_DIR",
            rows[0]["ctd"] == "/explicit/target",
            str(rows),
        )
        ok(
            "passthrough does not touch shared target or owner stamp",
            not passthrough_shared.exists(),
            str(list(tmp.iterdir())),
        )

        # shared mode: missing owner + empty dir => no clean
        shared = tmp / "shared"
        wt_a = tmp / "wt-a"
        wt_b = tmp / "wt-b"
        wt_a.mkdir()
        wt_b.mkdir()
        rc, rows = run_case(
            ["test", "--lib"],
            CARGO_SHARED_TARGET_DIR=str(shared),
            CARGO_SHARED_TARGET_WORKTREE_ROOT=str(wt_a),
        )
        ok("empty shared exits 0", rc == 0)
        ok(
            "empty shared no clean",
            [r["argv"] for r in rows] == [["test", "--lib"]],
            str(rows),
        )
        ok(
            "empty shared sets CARGO_TARGET_DIR",
            rows[0]["ctd"] == str(shared),
            str(rows),
        )
        ok(
            "empty shared writes owner",
            read_owner(shared) == _norm_owner(wt_a),
            str(read_owner(shared)),
        )

        # same owner => no clean
        (shared / "debug").mkdir(exist_ok=True)
        rc, rows = run_case(
            ["clippy", "--all-targets"],
            CARGO_SHARED_TARGET_DIR=str(shared),
            CARGO_SHARED_TARGET_WORKTREE_ROOT=str(wt_a),
        )
        ok(
            "same owner no clean",
            [r["argv"] for r in rows] == [["clippy", "--all-targets"]],
            str(rows),
        )

        # owner switch => clean dev+release then cargo
        rc, rows = run_case(
            ["test", "--lib"],
            CARGO_SHARED_TARGET_DIR=str(shared),
            CARGO_SHARED_TARGET_WORKTREE_ROOT=str(wt_b),
        )
        ok(
            "owner switch cleans then runs",
            [r["argv"] for r in rows]
            == [
                ["clean", "-p", "glogger"],
                ["clean", "-p", "glogger", "--release"],
                ["test", "--lib"],
            ],
            str(rows),
        )
        ok(
            "owner switch updates owner",
            read_owner(shared) == _norm_owner(wt_b),
            str(read_owner(shared)),
        )
        ok(
            "owner switch uses shared target",
            all(r["ctd"] == str(shared) for r in rows),
            str(rows),
        )

        # missing owner but existing artifacts => clean
        shared2 = tmp / "shared2"
        (shared2 / "release").mkdir(parents=True)
        rc, rows = run_case(
            ["test", "--lib"],
            CARGO_SHARED_TARGET_DIR=str(shared2),
            CARGO_SHARED_TARGET_WORKTREE_ROOT=str(wt_a),
        )
        ok(
            "missing owner with artifacts cleans",
            [r["argv"] for r in rows]
            == [
                ["clean", "-p", "glogger"],
                ["clean", "-p", "glogger", "--release"],
                ["test", "--lib"],
            ],
            str(rows),
        )
        ok(
            "missing owner with artifacts writes owner",
            read_owner(shared2) == _norm_owner(wt_a),
        )

        # resolve_shared_target_dir respects HOME empty as unset
        env = {"HOME": "", "USERPROFILE": "C:/Users/test"}
        ok(
            "empty HOME falls back to USERPROFILE",
            str(resolve_shared_target_dir(env))
            .replace("\\", "/")
            .endswith("C:/Users/test/.cache/glogger/cargo-target"),
            str(resolve_shared_target_dir(env)),
        )
        env = {"HOME": "", "USERPROFILE": ""}
        ok(
            "empty HOME+USERPROFILE falls back to config_root/src-tauri/target",
            resolve_shared_target_dir(env) == _repo_root() / "src-tauri" / "target",
            str(resolve_shared_target_dir(env)),
        )

    if failures:
        print(f"\n{len(failures)} failure(s): {failures}", file=sys.stderr)
        return 1
    print("all cargo-shared-target self-tests passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
