#!/usr/bin/env python3
"""Diff-scoped pre-push gate: skip heavy push slices when their scopes are inactive.

Reads the CI path-filter scopes from `.github/workflows/lint.yml` (via
`scripts/lint-scoped.py`) so the push gate and Stage A agree on scope
mapping. Any pushed diff touching the heavy scopes (`rust`, `frontend`, or
`runall`), an empty diff, an unresolvable base, or an unknown scope fails
closed to the full push set (`lint:typecheck` + `lint:clippy` alongside
`lint:fast`, `lint:markdown-push`, and `lint:parity-push`); docs-only,
`.omp/config.yml`, and script-only diffs skip the two heavy slices.

In pre-push hook runs the range comes from pre-commit's
`PRE_COMMIT_FROM_REF`/`PRE_COMMIT_TO_REF` (new-branch zero base falls back
to `origin/main`); manual runs diff `HEAD` against its upstream, the
matching `origin/<branch>`, or `origin/main`.
"""

from __future__ import annotations

import argparse
import importlib.util
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LINT_SCOPED_PATH = Path(__file__).resolve().parent / "lint-scoped.py"

_spec = importlib.util.spec_from_file_location("lint_scoped", LINT_SCOPED_PATH)
lint_scoped = importlib.util.module_from_spec(_spec)
assert _spec.loader is not None
_spec.loader.exec_module(lint_scoped)

parse_ci_filters = lint_scoped.parse_ci_filters
compute_active_scopes = lint_scoped.compute_active_scopes
WORKFLOW = lint_scoped.WORKFLOW
EXPECTED_SCOPES = lint_scoped.EXPECTED_SCOPES
parse_nul_paths = lint_scoped.parse_nul_paths


def _git(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["git", *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )


def resolve_base_ref() -> str | None:
    """Return a base ref candidate, or None if none resolves."""
    proc = _git("rev-parse", "--verify", "--quiet", "@{upstream}")
    if proc.returncode == 0 and proc.stdout.strip():
        return "@{upstream}"
    proc = _git("symbolic-ref", "--short", "HEAD")
    branch = proc.stdout.strip() if proc.returncode == 0 else ""
    if branch:
        ref = f"origin/{branch}"
        proc = _git("rev-parse", "--verify", "--quiet", ref)
        if proc.returncode == 0:
            return ref
    proc = _git("rev-parse", "--verify", "--quiet", "origin/main")
    if proc.returncode == 0:
        return "origin/main"
    return None


def changed_files(base_ref: str, target_ref: str = "HEAD") -> tuple[str, list[str]]:
    status = _git("status", "--porcelain", "--untracked-files=no")
    if status.returncode != 0:
        raise RuntimeError(f"git status failed: {status.stderr.strip()}")
    if status.stdout.strip():
        raise RuntimeError(
            "tracked worktree changes present; commit or stash first "
            "(push gate needs the committed diff)"
        )
    merge_base = _git("merge-base", base_ref, target_ref)
    if merge_base.returncode != 0:
        raise RuntimeError(
            f"cannot resolve merge-base with {base_ref}: {merge_base.stderr.strip()}"
        )
    base_sha = merge_base.stdout.strip()
    diff = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", "-z", base_sha, target_ref],
        cwd=ROOT,
        capture_output=True,
        check=False,
    )
    if diff.returncode != 0:
        detail = diff.stderr.decode("utf-8", "replace").strip()
        raise RuntimeError(f"git diff failed: {detail}")
    files = parse_nul_paths(diff.stdout)
    return base_sha, files


def _is_zero_sha(ref: str) -> bool:
    ref = ref.strip()
    return len(ref) >= 7 and ref.strip("0") == ""


def _commit_sha(ref: str) -> str | None:
    proc = _git("rev-parse", "--verify", "--quiet", f"{ref}^{{commit}}")
    if proc.returncode == 0 and proc.stdout.strip():
        return proc.stdout.strip()
    return None


def pushed_range() -> tuple[str, list[str], str] | None:
    """Resolve the range pre-commit is pushing via its exported ref env vars.

    Returns (base_label, changed_files, base_sha), or None when the hook env
    is absent (manual invocation — caller falls back to HEAD/upstream).
    Raises RuntimeError on unresolvable pushed refs (fail closed).
    """
    from_raw = (
        os.environ.get("PRE_COMMIT_FROM_REF")
        or os.environ.get("PRE_COMMIT_ORIGIN")
        or ""
    ).strip()
    to_raw = (
        os.environ.get("PRE_COMMIT_TO_REF") or os.environ.get("PRE_COMMIT_SOURCE") or ""
    ).strip()
    if not from_raw and not to_raw:
        return None
    if not to_raw:
        raise RuntimeError("pre-push TO_REF is missing")
    to_sha = _commit_sha(to_raw)
    if to_sha is None:
        raise RuntimeError(f"cannot resolve pushed ref {to_raw!r}")
    if not from_raw or _is_zero_sha(from_raw):
        # New-branch push (remote sha is all zeros): diff against origin/main
        # so the whole branch is scoped; fail closed if that base is absent.
        if _commit_sha("origin/main") is None:
            raise RuntimeError("new-branch push without resolvable origin/main base")
        base_label = "origin/main"
    else:
        if _commit_sha(from_raw) is None:
            raise RuntimeError(f"cannot resolve pushed base ref {from_raw!r}")
        base_label = from_raw
    base_sha, files = changed_files(base_label, to_sha)
    return base_label, files, base_sha


def push_slices(active_scopes: set[str]) -> tuple[bool, bool]:
    """Return (run_clippy, run_typecheck)."""
    if not active_scopes.issubset(EXPECTED_SCOPES):
        return True, True
    if active_scopes & {"rust", "frontend", "runall"}:
        return True, True
    return False, False


def classify(files: list[str], *, base_ok: bool = True) -> tuple[bool, bool, bool]:
    """Return (run_clippy, run_typecheck, fail_closed)."""
    fail_closed = (not base_ok) or (len(files) == 0)
    if fail_closed:
        return True, True, True
    try:
        filters = parse_ci_filters(WORKFLOW.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return True, True, True
    active = compute_active_scopes(filters, files)
    clippy, typecheck = push_slices(active)
    return clippy, typecheck, False


def build_commands(clippy: bool, typecheck: bool) -> list[list[str]]:
    """Return the exact mise commands for the diff-scoped push gate."""
    commands: list[list[str]] = [
        ["mise", "run", "lint:fast"],
        ["mise", "run", "lint:markdown-push"],
        ["mise", "run", "lint:parity-push"],
    ]
    if typecheck:
        commands.append(["mise", "run", "lint:typecheck"])
    if clippy:
        commands.append(["mise", "run", "lint:clippy"])
    return commands


def self_test() -> int:
    passed = 0
    total = 0

    def check(name: str, ok: bool, detail: str = "") -> None:
        nonlocal passed, total
        total += 1
        if ok:
            passed += 1
        else:
            print(f"self-test FAIL: {name} {detail}")

    # Scope-group mapping: docs/.omp/scripts skip both; heavy scopes run both.
    cases: list[tuple[list[str], tuple[bool, bool]]] = [
        (["docs/README.md"], (False, False)),
        ([".omp/config.yml"], (False, False)),
        (["scripts/lint-push.py"], (False, False)),
        (["src/foo.ts"], (True, True)),
        (["src/foo.vue"], (True, True)),
        (["src-tauri/src/lib.rs"], (True, True)),
        (["mise.toml"], (True, True)),
        ([".pre-commit-config.yaml"], (True, True)),
        ([".github/workflows/lint.yml"], (True, True)),
        (["src/foo.ts", "src-tauri/src/lib.rs"], (True, True)),
    ]
    for files, expected in cases:
        clippy, typecheck, _ = classify(files, base_ok=True)
        check(
            f"mapping {files}",
            (clippy, typecheck) == expected,
            f"got={(clippy, typecheck)} expected={expected}",
        )

    # Scope-level: any heavy scope (or runall) runs the full push set;
    # non-heavy/unmatched scopes skip both; empty diff/base failure/unknown
    # fail closed.
    for scopes in ({"rust"}, {"frontend"}, {"rust", "actions"}, {"runall"}):
        check(
            f"heavy scope set {sorted(scopes)}",
            push_slices(scopes) == (True, True),
        )
    check("docs/actions scopes skip both", push_slices({"actions"}) == (False, False))
    check("unmatched paths skip both", push_slices(set()) == (False, False))

    # Empty diff and base-resolution failure fail closed.
    clippy, typecheck, fc = classify([], base_ok=True)
    check("empty diff fails closed", (clippy, typecheck, fc) == (True, True, True))
    clippy, typecheck, fc = classify(["src/foo.ts"], base_ok=False)
    check("base failure fails closed", (clippy, typecheck, fc) == (True, True, True))

    # runall scope forces both.
    clippy, typecheck = push_slices({"runall"})
    check("runall forces both", (clippy, typecheck) == (True, True))

    # Unknown scope forces both.
    clippy, typecheck = push_slices({"not-a-scope"})
    check("unknown scope forces both", (clippy, typecheck) == (True, True))

    check("zero sha detection", _is_zero_sha("0" * 40) and not _is_zero_sha("abc1234"))

    # Exact command assembly (pins main's emitted command list).
    light_cmds = [
        ["mise", "run", "lint:fast"],
        ["mise", "run", "lint:markdown-push"],
        ["mise", "run", "lint:parity-push"],
    ]
    heavy_cmds = light_cmds + [
        ["mise", "run", "lint:typecheck"],
        ["mise", "run", "lint:clippy"],
    ]
    for files, expect_heavy in (
        (["docs/README.md"], False),
        ([".omp/config.yml"], False),
        (["src/foo.ts"], True),
        (["src-tauri/src/lib.rs"], True),
    ):
        clippy, typecheck, _ = classify(files, base_ok=True)
        expected_cmds = heavy_cmds if expect_heavy else light_cmds
        check(
            f"command list {files}",
            build_commands(clippy, typecheck) == expected_cmds,
        )
    check(
        "fail-closed command list runs both",
        build_commands(True, True) == heavy_cmds,
    )

    print(f"lint-push self-test: {passed}/{total} passed")
    return 0 if passed == total else 1


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    if args == ["--self-test"]:
        return self_test()

    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", default=None)
    parser.add_argument("--plan", action="store_true")
    parser.add_argument("--files", nargs="*", default=None)
    try:
        opts = parser.parse_args(args)
    except SystemExit as exc:
        return int(exc.code or 0)

    fail_closed = False
    files: list[str] = []
    base_label = "n/a"
    if opts.files is not None:
        base_label = opts.base or "explicit"
        files = list(opts.files)
    else:
        try:
            pushed = None if opts.base else pushed_range()
            if pushed is not None:
                base_label, files, _ = pushed
            else:
                base_ref = opts.base or resolve_base_ref()
                if base_ref is None:
                    fail_closed = True
                else:
                    _, files = changed_files(base_ref)
                    base_label = base_ref
        except RuntimeError as exc:
            print(f"lint-push: {exc}", file=sys.stderr)
            fail_closed = True

    clippy, typecheck, fc = classify(files, base_ok=not fail_closed)
    if fail_closed:
        clippy, typecheck, fc = True, True, True

    filters = None
    try:
        filters = parse_ci_filters(WORKFLOW.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        filters = {}
    active: set[str] = set()
    if not fail_closed and files:
        active = compute_active_scopes(filters, files)

    commands = build_commands(clippy, typecheck)

    if opts.plan:
        print("lint-push plan")
        print(f"base: {base_label}")
        print(f"files: {len(files)}")
        print(f"active scopes: {', '.join(sorted(active)) or '(none)'}")
        print(f"fail-closed: {fc}")
        print(f"clippy: {'run' if clippy else 'skip'}")
        print(f"typecheck: {'run' if typecheck else 'skip'}")
        for cmd in commands:
            print(f"lint-push: command: {' '.join(cmd)}")
        return 0

    for cmd in commands:
        print(f"lint-push: running {' '.join(cmd)}", flush=True)
        proc = subprocess.run(cmd, cwd=ROOT, check=False)
        if proc.returncode != 0:
            return proc.returncode
    return 0


if __name__ == "__main__":
    sys.exit(main())
