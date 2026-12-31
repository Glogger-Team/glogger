#!/usr/bin/env python3
"""Python bridge to the single JS board parser (tools/herdr-board/parse.js).

Python tooling (board-hygiene) consumes the same parseBoard()/withTitleDate()
results the herdr-app glogger-board panel uses, via
tools/herdr-board/parse-cli.mjs. No Python re-implementation of the markdown
parser exists (one parser, one test suite).

`--self-test` pins the bridge: model fields (title/dates/rows/ownPrs/frontier
kind+claimRefs) and fix_title (replace/append/idempotent/no-title/bad date).
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from functools import lru_cache
from pathlib import Path
from typing import Any, NamedTuple

ROOT = Path(__file__).resolve().parent.parent
CLI = ROOT / "tools" / "herdr-board" / "parse-cli.mjs"
TIMEOUT_S = 30


class BoardModelError(RuntimeError):
    """The JS parser could not be run or returned invalid output."""


class TitleFix(NamedTuple):
    text: str
    old: str


def _run_cli(text: str, *args: str) -> Any:
    try:
        proc = subprocess.run(
            ["node", str(CLI), *args],
            input=text.encode("utf-8"),
            capture_output=True,
            timeout=TIMEOUT_S,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise BoardModelError(f"board parser unavailable: {exc}") from exc
    if proc.returncode != 0:
        lines = (
            (proc.stderr or proc.stdout or b"")
            .decode("utf-8", errors="replace")
            .strip()
            .splitlines()
        )
        tail = lines[-1] if lines else f"exit {proc.returncode}"
        raise BoardModelError(f"board parser failed: {tail}")
    try:
        return json.loads((proc.stdout or b"null").decode("utf-8", errors="replace"))
    except ValueError as exc:
        raise BoardModelError(f"board parser returned bad JSON: {exc}") from exc


@lru_cache(maxsize=64)
def _parse_cached(text: str) -> dict[str, Any]:
    model = _run_cli(text)
    if not isinstance(model, dict):
        raise BoardModelError("board parser returned a non-object model")
    return model


def parse_model(text: str) -> dict[str, Any]:
    """parseBoard() result for the board text (cached per exact text)."""
    return _parse_cached(str(text))


def fix_title(text: str, date: str) -> TitleFix | None:
    """Rewrite the title date via parse.js withTitleDate; None when unchanged."""
    result = _run_cli(text, "--fix", str(date))
    fixed = result.get("text") if isinstance(result, dict) else None
    if not isinstance(fixed, str) or fixed == text:
        return None
    old = str(parse_model(text).get("updated") or "")
    return TitleFix(text=fixed, old=old)


def _self_test() -> int:
    checks: list[tuple[str, bool]] = []

    def check(name: str, ok: bool) -> None:
        checks.append((name, ok))

    board = (
        "# Board (updated 2026-01-01)\n\n"
        "## 2026-01-02 work\n\n"
        "| Track | Worktree | Agent | State |\n|---|---|---|---|\n"
        "| ticket 02 two | feature-a | worker | worker in flight PR #11 |\n"
        "| ticket 03 three | — | — | **PR #11 PR-ready**; rebased on merged PR #10 |\n"
        "| ticket 04 done | — | — | **MERGED PR #12** (done) |\n\n"
        "## Refreshed ticket frontier\n\n"
        "### Unblocked / ready\n\n"
        "| Ticket | Backlog | Blocked by |\n|---|---|---|\n"
        "| f.md | f | none |\n\n"
        "### Blocked by dependency\n\n"
        "| Ticket | Backlog | Blocked by |\n|---|---|---|\n"
        "| g.md | g | merged (#12); follow-up PR #99 |\n"
        "| h.md | h | done — report at retired/r.md |\n\n"
        "## Next action\n\nGo.\n"
    )
    model = parse_model(board)
    check("title date", model.get("updated") == "2026-01-01")
    check("section date", model.get("sectionDate") == "2026-01-02")
    rows = model.get("rows") or []
    check("three track rows", len(rows) == 3)
    check("worker row own PR", rows[0].get("ownPrs") == ["11"])
    check(
        "detail PR outside lead ignored",
        rows[1].get("ownPrs") == ["11"] and rows[1].get("kind") == "blocked",
    )
    check("merged row kind done", rows[2].get("kind") == "done")
    frontier = model.get("frontier") or []
    check(
        "frontier groups",
        [g.get("label") for g in frontier]
        == ["Unblocked / ready", "Blocked by dependency"],
    )
    blocked_rows = frontier[1]["rows"]
    check(
        "frontier kinds",
        frontier[0]["rows"][0].get("kind") == "ready"
        and blocked_rows[0].get("kind") == "merged"
        and blocked_rows[1].get("kind") == "complete",
    )
    check(
        "frontier claim refs ignore trailing follow-up",
        blocked_rows[0].get("claimRefs") == ["12"],
    )
    check("done row has no claim refs", blocked_rows[1].get("claimRefs") == [])

    fixed = fix_title(board, "2026-01-02")
    check(
        "fix_title replaces date",
        fixed is not None
        and fixed.text.startswith("# Board (updated 2026-01-02)")
        and "2026-01-01" not in fixed.text,
    )
    check("fix_title reports old date", fixed is not None and fixed.old == "2026-01-01")
    check(
        "fix_title idempotent",
        fixed is not None and fix_title(fixed.text, "2026-01-02") is None,
    )
    appended = fix_title("# Board\n\n## 2026-01-02 work\n", "2026-01-02")
    check(
        "fix_title appends to undated title",
        appended is not None
        and appended.text.startswith("# Board (updated 2026-01-02)"),
    )
    crlf_fixed = fix_title(board.replace("\n", "\r\n"), "2026-01-02")
    check(
        "fix_title keeps CRLF",
        crlf_fixed is not None and crlf_fixed.text.count("\r\n") > 1,
    )
    check("fix_title rejects bad date", fix_title(board, "nope") is None)
    check("fix_title without heading", fix_title("just text", "2026-01-02") is None)

    import os

    original = CLI
    globals()["CLI"] = Path(os.devnull)
    try:
        parse_model("x")
        check("missing CLI raises BoardModelError", False)
    except BoardModelError:
        check("missing CLI raises BoardModelError", True)
    finally:
        globals()["CLI"] = original

    passed = sum(1 for _, ok in checks if ok)
    for name, ok in checks:
        if not ok:
            print(f"self-test FAIL: {name}")
    print(f"board-model self-test: {passed}/{len(checks)} passed")
    return 0 if passed == len(checks) else 1


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)
    if args.self_test:
        return _self_test()
    parser.print_help()
    return 0


if __name__ == "__main__":
    sys.exit(main())
