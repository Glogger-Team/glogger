#!/usr/bin/env python3
"""Diff-scoped pre-push gate: skip heavy push slices when their scopes are inactive.

Reads the CI path-filter scopes from `.github/workflows/lint.yml` (via
`scripts/lint-scoped.py`) so the push gate and Stage A agree on scope
mapping. Except for comment-only diffs (below), any pushed diff touching
the heavy scopes (`rust`, `frontend`, or `runall`), an empty diff, an
unresolvable base, an unknown scope, or a classifier error fails closed to
the full push set (`lint:typecheck` + `lint:clippy` alongside `lint:fast`,
`lint:markdown-push`, and `lint:parity-push`); docs-only,
`.omp/config.yml`, and script-only diffs skip the two heavy slices.

Comment-only diffs reuse `scripts/lint-scoped.py`'s classifier: when every
changed file matching an active `rust`/`frontend` heavy scope is
comment-only (diff only comments/doc comments; no executable tokens,
attributes, item signatures, or user-facing string literal changes), both
heavy push slices are skipped together (`lint:typecheck` + `lint:clippy`);
if any heavy file is not comment-only or `runall` is active, both heavy
slices run. Unknown scope, empty diff, unresolvable base/refs, or
classifier error fails closed to the full push set. `--files` synthetic
mode disables comment-only classification, so any active heavy scope runs
the full push set.

In pre-push hook runs the range comes from pre-commit's
`PRE_COMMIT_FROM_REF`/`PRE_COMMIT_TO_REF` (new-branch zero base falls back
to `origin/main`); manual runs diff `HEAD` against its upstream, the
matching `origin/<branch>`, or `origin/main`.

Known limitation: pre-commit exposes only the first pushed ref, so a
multi-ref push (`git push --all` or several refspecs) with mixed branch
scopes is scoped from that first ref; push one branch/ref at a time or pass
`--base` explicitly when scopes differ.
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
exempted_heavy_scopes = lint_scoped.exempted_heavy_scopes
comment_only_files = lint_scoped.comment_only_files
glob_to_regex = lint_scoped.glob_to_regex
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


def pushed_range() -> tuple[str, list[str], str, str] | None:
    """Resolve the range pre-commit is pushing via its exported ref env vars.

    Returns (base_label, changed_files, base_sha, target_sha), or None when
    the hook env is absent (manual invocation — caller falls back to
    HEAD/upstream). Raises RuntimeError on unresolvable pushed refs (fail
    closed).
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
    return base_label, files, base_sha, to_sha


def comment_only_for_range(
    files: list[str],
    base_sha: str,
    head_rev: str,
    *,
    git_bytes=None,
) -> frozenset[str]:
    """Comment-only paths between base_sha and head_rev (shared classifier)."""
    if git_bytes is None:
        return comment_only_files(files, base_sha, head_rev=head_rev)
    return comment_only_files(files, base_sha, head_rev=head_rev, git_bytes=git_bytes)


def push_slices(
    active_scopes: set[str], *, exempted: frozenset[str] = frozenset()
) -> tuple[bool, bool]:
    """Return (run_clippy, run_typecheck).

    Any unknown/unmapped scope or `runall` forces the full push set; heavy
    slices are skipped only when every active heavy scope is comment-only
    exempted.
    """
    if not active_scopes.issubset(EXPECTED_SCOPES):
        return True, True
    heavy = active_scopes & {"rust", "frontend", "runall"}
    if not heavy:
        return False, False
    if "runall" in heavy or (heavy - exempted):
        return True, True
    return False, False


def applied_exemptions(
    clippy: bool, typecheck: bool, exempted: frozenset[str]
) -> frozenset[str]:
    """Exempted scopes actually skipped by the push gate.

    An exemption only applies when the full push set is not forced: if any
    heavy slice still runs, no scope is reported as skipped.
    """
    if clippy or typecheck:
        return frozenset()
    return exempted


def _plan_details(
    files: list[str], comment_only: frozenset[str]
) -> tuple[set[str], set[str]] | None:
    try:
        filters = parse_ci_filters(WORKFLOW.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    active = compute_active_scopes(filters, files)
    exempted = exempted_heavy_scopes(filters, files, active, comment_only)
    return active, exempted


def classify(
    files: list[str],
    *,
    base_ok: bool = True,
    comment_only: frozenset[str] = frozenset(),
) -> tuple[bool, bool, bool]:
    """Return (run_clippy, run_typecheck, fail_closed)."""
    fail_closed = (not base_ok) or (len(files) == 0)
    if fail_closed:
        return True, True, True
    details = _plan_details(files, comment_only)
    if details is None:
        return True, True, True
    active, exempted = details
    clippy, typecheck = push_slices(active, exempted=exempted)
    return clippy, typecheck, False


def classify_with_comment_only(
    files: list[str],
    base_sha: str,
    head_rev: str,
    *,
    base_ok: bool = True,
    git_bytes=None,
) -> tuple[bool, bool, bool, frozenset[str]]:
    """Classify a committed range with comment-only heavy-scope exemption.

    Returns (run_clippy, run_typecheck, fail_closed, comment_only). Classifier
    errors fail closed to the full push set.
    """
    comment_only: frozenset[str] = frozenset()
    if base_ok and files and base_sha and head_rev:
        try:
            filters = parse_ci_filters(WORKFLOW.read_text(encoding="utf-8"))
            active = compute_active_scopes(filters, files)
            heavy_scopes = active & {"rust", "frontend"}
            # Only files matching an exemptable heavy scope can affect the
            # exemption; skip blob classification when nothing is exemptable
            # (no heavy scope, runall, or unknown scope already forces full).
            if (
                heavy_scopes
                and "runall" not in active
                and active.issubset(EXPECTED_SCOPES)
            ):
                heavy_res = [
                    glob_to_regex(pattern)
                    for scope in heavy_scopes
                    for pattern in filters.get(scope, [])
                ]
                candidates = [
                    path for path in files if any(r.match(path) for r in heavy_res)
                ]
                if candidates:
                    comment_only = comment_only_for_range(
                        candidates, base_sha, head_rev, git_bytes=git_bytes
                    )
        except Exception:  # noqa: BLE001 — classifier failure must fail closed
            return True, True, True, frozenset()
    clippy, typecheck, fail_closed = classify(
        files, base_ok=base_ok, comment_only=comment_only
    )
    return clippy, typecheck, fail_closed, comment_only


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

    # Comment-only exemption: per-scope exemption vs remaining heavy/runall.
    check(
        "all active heavy scopes exempted skips both",
        push_slices({"rust", "frontend"}, exempted=frozenset({"rust", "frontend"}))
        == (False, False),
    )
    check(
        "one remaining heavy scope runs full push set",
        push_slices({"rust", "frontend"}, exempted=frozenset({"rust"})) == (True, True),
    )
    check(
        "runall is never exempted",
        push_slices({"runall"}, exempted=frozenset({"runall", "rust"})) == (True, True),
    )
    check(
        "unknown scope is never exempted",
        push_slices({"not-a-scope", "rust"}, exempted=frozenset({"rust"}))
        == (True, True),
    )

    def _blob_map(blobs: dict[str, bytes]):
        def fake_git_bytes(args: list[str]) -> subprocess.CompletedProcess[bytes]:
            if args[0] == "show":
                key = args[1]
                if key in blobs:
                    return subprocess.CompletedProcess(args, 0, blobs[key], b"")
                return subprocess.CompletedProcess(args, 128, b"", b"missing")
            raise AssertionError(args)

        return fake_git_bytes

    rust_risk = "src-tauri/src/chat_status_dispatch.rs"
    ts_path = "src/utils/format.ts"
    vue_path = "src/components/DataBrowser/KnownIssuesTab.vue"
    check(
        "comment-only rust diff classify skips both heavy slices",
        classify([rust_risk], comment_only=frozenset([rust_risk]))
        == (False, False, False),
    )
    check(
        "comment-only frontend .ts diff classify skips both heavy slices",
        classify([ts_path], comment_only=frozenset([ts_path])) == (False, False, False),
    )
    check(
        "runall scope runs full push set even when files comment-only",
        classify(["mise.toml"], comment_only=frozenset(["mise.toml"]))
        == (True, True, False),
    )
    check(
        "explicit --files synthetic heavy path runs full push set",
        classify([rust_risk]) == (True, True, False),
    )

    rust_base = b"fn dispatch() {\n    // old note\n}\n"
    rust_comment = b"fn dispatch() {\n    // new note\n}\n"
    rust_code = b"fn dispatch() {\n    // new note\n    let value = 1;\n}\n"
    clippy, typecheck, fc, comment_only = classify_with_comment_only(
        [rust_risk],
        "BASE",
        "TARGET",
        git_bytes=_blob_map(
            {
                f"BASE:{rust_risk}": rust_base,
                f"TARGET:{rust_risk}": rust_comment,
            }
        ),
    )
    check(
        "fixture comment-only risk-class rust diff stays scoped",
        (clippy, typecheck, fc) == (False, False, False)
        and comment_only == frozenset([rust_risk]),
        f"got={(clippy, typecheck, fc)} comment_only={sorted(comment_only)}",
    )
    check(
        "fixture comment-only risk-class rust diff emits light commands",
        build_commands(clippy, typecheck) == light_cmds,
    )

    clippy, typecheck, fc, comment_only = classify_with_comment_only(
        [rust_risk],
        "BASE",
        "TARGET",
        git_bytes=_blob_map(
            {
                f"BASE:{rust_risk}": rust_base,
                f"TARGET:{rust_risk}": rust_code,
            }
        ),
    )
    check(
        "fixture code+comment rust diff runs full push set",
        (clippy, typecheck, fc) == (True, True, False) and comment_only == frozenset(),
    )
    check(
        "fixture code+comment rust diff emits heavy commands",
        build_commands(clippy, typecheck) == heavy_cmds,
    )

    ts_base = b"export function f() {\n  // old\n  return 1;\n}\n"
    ts_comment = b"export function f() {\n  // new\n  return 1;\n}\n"
    clippy, typecheck, fc, comment_only = classify_with_comment_only(
        [ts_path],
        "BASE",
        "TARGET",
        git_bytes=_blob_map(
            {f"BASE:{ts_path}": ts_base, f"TARGET:{ts_path}": ts_comment}
        ),
    )
    check(
        "fixture comment-only frontend .ts diff skips both heavy slices",
        (clippy, typecheck, fc) == (False, False, False)
        and comment_only == frozenset([ts_path]),
    )

    vue_base = (
        b"<template>\n  <div>Known Issues</div>\n</template>\n"
        b'<script setup lang="ts">\n// old\nconst label = "Known Issues";\n</script>\n'
    )
    vue_copy = (
        b"<template>\n  <div>Known issues</div>\n</template>\n"
        b'<script setup lang="ts">\n// new\nconst label = "Known issues";\n</script>\n'
    )
    clippy, typecheck, fc, comment_only = classify_with_comment_only(
        [vue_path],
        "BASE",
        "TARGET",
        git_bytes=_blob_map(
            {f"BASE:{vue_path}": vue_base, f"TARGET:{vue_path}": vue_copy}
        ),
    )
    check(
        "fixture UI string-literal .vue change is not comment-only",
        (clippy, typecheck, fc) == (True, True, False) and comment_only == frozenset(),
        f"got={(clippy, typecheck, fc)} comment_only={sorted(comment_only)}",
    )
    check(
        "fixture UI string-literal .vue change emits heavy commands",
        build_commands(clippy, typecheck) == heavy_cmds,
    )

    # Mixed heavy scopes: a comment-only rust scope plus a code-changed
    # frontend scope still runs the full push set, and no exemption is
    # reported as skipped.
    clippy, typecheck, fc, comment_only = classify_with_comment_only(
        [rust_risk, vue_path],
        "BASE",
        "TARGET",
        git_bytes=_blob_map(
            {
                f"BASE:{rust_risk}": rust_base,
                f"TARGET:{rust_risk}": rust_comment,
                f"BASE:{vue_path}": vue_base,
                f"TARGET:{vue_path}": vue_copy,
            }
        ),
    )
    check(
        "mixed comment-only rust + code frontend runs full push set",
        (clippy, typecheck, fc) == (True, True, False)
        and comment_only == frozenset([rust_risk]),
    )
    check(
        "mixed heavy scopes report no applied exemption",
        applied_exemptions(clippy, typecheck, comment_only) == frozenset(),
    )
    skipped_clippy, skipped_typecheck = push_slices({"rust"}, exempted={"rust"})
    check(
        "all-heavy-exempted reports applied exemption",
        applied_exemptions(skipped_clippy, skipped_typecheck, {"rust"})
        == frozenset({"rust"}),
    )

    def _failing_git_bytes(args: list[str]) -> subprocess.CompletedProcess[bytes]:
        raise OSError("git unavailable")

    clippy, typecheck, fc, comment_only = classify_with_comment_only(
        ["docs/README.md"], "BASE", "TARGET", git_bytes=_failing_git_bytes
    )
    check(
        "non-heavy diff skips classifier (no blob reads)",
        (clippy, typecheck, fc, comment_only) == (False, False, False, frozenset()),
    )
    clippy, typecheck, fc, comment_only = classify_with_comment_only(
        ["mise.toml"], "BASE", "TARGET", git_bytes=_failing_git_bytes
    )
    check(
        "runall diff skips classifier and runs full push set",
        (clippy, typecheck, fc, comment_only) == (True, True, False, frozenset()),
    )

    clippy, typecheck, fc, comment_only = classify_with_comment_only(
        [rust_risk, "mise.toml"],
        "BASE",
        "TARGET",
        git_bytes=_failing_git_bytes,
    )
    check(
        "runall+heavy diff skips classifier and runs full push set",
        (clippy, typecheck, fc, comment_only) == (True, True, False, frozenset()),
    )

    seen_blob_keys: list[str] = []
    base_blob_map = _blob_map(
        {
            f"BASE:{rust_risk}": rust_base,
            f"TARGET:{rust_risk}": rust_comment,
        }
    )

    def _recording_git_bytes(args: list[str]) -> subprocess.CompletedProcess[bytes]:
        seen_blob_keys.append(args[1])
        return base_blob_map(args)

    clippy, typecheck, fc, comment_only = classify_with_comment_only(
        [rust_risk, "docs/README.md"],
        "BASE",
        "TARGET",
        git_bytes=_recording_git_bytes,
    )
    check(
        "mixed heavy+docs classifier reads only heavy blobs",
        (clippy, typecheck, fc) == (False, False, False)
        and comment_only == frozenset([rust_risk])
        and seen_blob_keys == [f"BASE:{rust_risk}", f"TARGET:{rust_risk}"],
        f"got={(clippy, typecheck, fc)} comment_only={sorted(comment_only)} seen={seen_blob_keys}",
    )

    clippy, typecheck, fc, comment_only = classify_with_comment_only(
        [rust_risk], "BASE", "TARGET", git_bytes=_failing_git_bytes
    )
    check(
        "classifier error fails closed to full push set",
        (clippy, typecheck, fc) == (True, True, True) and comment_only == frozenset(),
    )
    check(
        "classifier error emits heavy commands",
        build_commands(clippy, typecheck) == heavy_cmds,
    )

    # pushed_range() env handling pins (legacy aliases, zero-base fallback,
    # unresolvable refs) and --base precedence over pushed-ref env.
    import contextlib
    import io

    saved_env = os.environ.copy()
    saved_commit_sha = globals()["_commit_sha"]
    saved_changed_files = globals()["changed_files"]
    saved_classify = globals()["classify_with_comment_only"]

    def _clear_push_env() -> None:
        for key in (
            "PRE_COMMIT_FROM_REF",
            "PRE_COMMIT_TO_REF",
            "PRE_COMMIT_ORIGIN",
            "PRE_COMMIT_SOURCE",
        ):
            os.environ.pop(key, None)

    try:
        _clear_push_env()
        commits = {"OLD": "oldsha", "NEW": "newsha", "origin/main": "mainsha"}
        globals()["_commit_sha"] = lambda ref: commits.get(ref)
        globals()["changed_files"] = lambda base, target="HEAD": (
            f"base-{base}",
            ["src/foo.ts"],
        )

        os.environ["PRE_COMMIT_ORIGIN"] = "OLD"
        os.environ["PRE_COMMIT_SOURCE"] = "NEW"
        check(
            "pushed_range legacy PRE_COMMIT_ORIGIN/SOURCE aliases",
            pushed_range() == ("OLD", ["src/foo.ts"], "base-OLD", "newsha"),
            repr(pushed_range()),
        )

        _clear_push_env()
        os.environ["PRE_COMMIT_FROM_REF"] = "0" * 40
        os.environ["PRE_COMMIT_TO_REF"] = "NEW"
        check(
            "pushed_range zero from-ref falls back to origin/main",
            pushed_range()
            == ("origin/main", ["src/foo.ts"], "base-origin/main", "newsha"),
            repr(pushed_range()),
        )

        _clear_push_env()
        os.environ["PRE_COMMIT_FROM_REF"] = "MISSING"
        os.environ["PRE_COMMIT_TO_REF"] = "NEW"
        try:
            pushed_range()
            failed_closed = False
        except RuntimeError as exc:
            failed_closed = "cannot resolve pushed base ref" in str(exc)
        check("pushed_range unresolvable from-ref fails closed", failed_closed)

        os.environ["PRE_COMMIT_FROM_REF"] = "OLD"
        os.environ["PRE_COMMIT_TO_REF"] = "MISSING"
        try:
            pushed_range()
            failed_closed = False
        except RuntimeError as exc:
            failed_closed = "cannot resolve pushed ref" in str(exc)
        check("pushed_range unresolvable to-ref fails closed", failed_closed)

        commits_no_main = {"NEW": "newsha"}
        globals()["_commit_sha"] = lambda ref: commits_no_main.get(ref)
        os.environ["PRE_COMMIT_FROM_REF"] = "0" * 40
        os.environ["PRE_COMMIT_TO_REF"] = "NEW"
        try:
            pushed_range()
            failed_closed = False
        except RuntimeError as exc:
            failed_closed = "without resolvable origin/main" in str(exc)
        check("pushed_range zero base without origin/main fails closed", failed_closed)

        # --base overrides pushed-ref env (invalid env must be ignored) and
        # mixed heavy plan reports no applied exemption when slices still run.
        commits["HEAD"] = "headsha"
        globals()["_commit_sha"] = lambda ref: commits.get(ref)
        globals()["changed_files"] = lambda base, target="HEAD": (
            "basesha",
            [rust_risk, vue_path],
        )
        _clear_push_env()
        os.environ["PRE_COMMIT_FROM_REF"] = "MISSING"
        os.environ["PRE_COMMIT_TO_REF"] = "MISSING"
        globals()["classify_with_comment_only"] = lambda *a, **k: (
            True,
            True,
            False,
            frozenset([rust_risk]),
        )
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = main(["--plan", "--base", "BASE"])
        plan_text = out.getvalue()
        check(
            "--base overrides pushed-ref env",
            rc == 0
            and "base: BASE" in plan_text
            and "files: 2" in plan_text
            and "fail-closed: False" in plan_text,
            plan_text,
        )
        check(
            "mixed heavy plan reports no applied exemption",
            "exempted scopes: (none)" in plan_text
            and "comment-only heavy push slices skipped" not in plan_text
            and "clippy: run" in plan_text
            and "typecheck: run" in plan_text,
            plan_text,
        )
    finally:
        os.environ.clear()
        os.environ.update(saved_env)
        globals()["_commit_sha"] = saved_commit_sha
        globals()["changed_files"] = saved_changed_files
        globals()["classify_with_comment_only"] = saved_classify

    print(f"lint-push self-test: {passed}/{total} passed")
    return 0 if passed == total else 1


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    if args == ["--self-test"]:
        return self_test()

    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--base",
        default=None,
        help="diff against this base ref instead of resolving the upstream",
    )
    parser.add_argument(
        "--plan",
        action="store_true",
        help="print the plan and command list without running anything",
    )
    parser.add_argument(
        "--files",
        nargs="*",
        default=None,
        help=(
            "synthetic changed-file list (no diff content: comment-only "
            "classification is off, so heavy scopes run the full push set)"
        ),
    )
    try:
        opts = parser.parse_args(args)
    except SystemExit as exc:
        return int(exc.code or 0)

    fail_closed = False
    files: list[str] = []
    base_label = "n/a"
    base_sha = ""
    target_rev = ""
    if opts.files is not None:
        base_label = opts.base or "explicit"
        files = list(opts.files)
    else:
        try:
            pushed = None if opts.base else pushed_range()
            if pushed is not None:
                base_label, files, base_sha, target_rev = pushed
            else:
                base_ref = opts.base or resolve_base_ref()
                if base_ref is None:
                    fail_closed = True
                else:
                    target_rev = _commit_sha("HEAD") or ""
                    if not target_rev:
                        raise RuntimeError("cannot resolve HEAD")
                    base_sha, files = changed_files(base_ref, target_rev)
                    base_label = base_ref
        except RuntimeError as exc:
            print(f"lint-push: {exc}", file=sys.stderr)
            fail_closed = True

    comment_only: frozenset[str] = frozenset()
    if opts.files is not None:
        clippy, typecheck, fc = classify(files, base_ok=not fail_closed)
    else:
        clippy, typecheck, fc, comment_only = classify_with_comment_only(
            files,
            base_sha,
            target_rev,
            base_ok=not fail_closed,
        )

    active: set[str] = set()
    exempted: set[str] = set()
    if not fc and files:
        details = _plan_details(files, comment_only)
        if details is not None:
            active, exempted = details

    commands = build_commands(clippy, typecheck)

    if opts.plan:
        print("lint-push plan")
        print(f"base: {base_label}")
        print(f"files: {len(files)}")
        print(f"active scopes: {', '.join(sorted(active)) or '(none)'}")
        exempted_applied = applied_exemptions(clippy, typecheck, frozenset(exempted))
        exempted_text = ", ".join(sorted(exempted_applied)) or "(none)"
        if exempted_applied:
            exempted_text += " (comment-only heavy push slices skipped)"
        print(f"exempted scopes: {exempted_text}")
        if opts.files is not None:
            print(
                "comment-only: unavailable (--files synthetic mode; "
                "heavy scopes fail closed)"
            )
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
