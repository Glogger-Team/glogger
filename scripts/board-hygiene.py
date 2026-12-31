#!/usr/bin/env python3
"""Check .scratch/board.md against the newest section and live GitHub PR state.

The herdr-app glogger-board panel renders the orchestration board in
.scratch/board.md. This checker keeps the file honest without editing it
unless asked:

- the title date in the first `# ... (updated YYYY-MM-DD)` heading matches the
  newest `##` section that carries a State/Status table; `--fix-date` rewrites
  the title with the same rule as the panel's Fix button.
- the file's age is reported when the board is stale (default 30 minutes).
- track rows with `PR #NNN` agree with `gh pr view` (state merged vs not), and
  frontier `merged (#NNN)` claims point at merged PRs. `--no-gh` skips the
  network entirely.
- frontier rows whose `Blocked by` cell starts with `done` sit outside the
  Unblocked/ready groups (a done row there is mislabeled work).
- the `<!-- board-sync -->` Live snapshot timestamp is fresh
  (`--snapshot-max-minutes`, default 60; warning only).

Exit 0 when there are no errors (stale is only a warning), 1 otherwise.
"""

from __future__ import annotations

import argparse
import contextlib
import io
import json
import re
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable
from datetime import UTC, datetime
from pathlib import Path
from typing import NamedTuple

REPO = "Glogger-Team/glogger"
UPDATED_RE = re.compile(r"(\bupdated\s+)(\d{4}-\d{2}-\d{2})", re.IGNORECASE)
DATE_RE = re.compile(r"\b(\d{4}-\d{2}-\d{2})\b")
PR_RE = re.compile(r"\bPR\s*#\s*(\d+)\b", re.IGNORECASE)
REF_RE = re.compile(r"#(\d+)\b")
MERGED_CLAIM_RE = re.compile(r"^\s*merged\b", re.IGNORECASE)
DONE_CLAIM_RE = re.compile(r"^\s*done\b", re.IGNORECASE)
READY_GROUP_RE = re.compile(r"\b(?:unblocked|ready)\b", re.IGNORECASE)
BOLD_RE = re.compile(r"\*\*(.+?)\*\*")
SNAPSHOT_TS_RE = re.compile(
    r"Live snapshot \(generated (\d{4}-\d{2}-\d{2} \d{2}:\d{2}) UTC\)"
)
SNAPSHOT_START = "<!-- board-sync:start -->"
SNAPSHOT_END = "<!-- board-sync:end -->"
SEP_ROW_RE = re.compile(r"^:?-{1,}:?$")


class TitleFix(NamedTuple):
    text: str | None
    old: str | None


def _strip(text: str) -> str:
    return text.replace("**", "").replace("`", "").strip()


def _lead_of(cell: str) -> str:
    """Mirror parse.js leadOf: bold group, else the text before ';' or '('."""
    bold = BOLD_RE.search(cell or "")
    if bold:
        raw = _strip(bold.group(1))
    else:
        raw = re.split(r"[;(]", _strip(cell), maxsplit=1)[0].strip()
    return re.sub(r"^[\s:—–-]+", "", raw).strip()


def read_board(path: Path) -> str:
    """Read the board without newline translation (keeps CRLF); strips a BOM."""
    return path.read_bytes().decode("utf-8-sig")


def _split_cells(line: str) -> list[str]:
    return [cell.strip() for cell in line.strip().strip("|").split("|")]


def _is_sep_row(cells: list[str]) -> bool:
    return bool(cells) and all(SEP_ROW_RE.match(cell) for cell in cells)


def _table_models(lines: list[str]) -> list[tuple[list[str], list[dict[str, str]]]]:
    """Parse markdown pipe tables into (headers, rows-as-dicts)."""
    tables: list[tuple[list[str], list[dict[str, str]]]] = []
    run: list[str] = []

    def flush() -> None:
        nonlocal run
        if not run:
            return
        parsed = [_split_cells(line) for line in run]
        clean = [cells for cells in parsed if not _is_sep_row(cells)]
        run = []
        if len(clean) < 2:
            return
        headers = [_strip(cell) for cell in clean[0]]
        rows = []
        for cells in clean[1:]:
            row = {}
            for index, header in enumerate(headers):
                row[header] = cells[index] if index < len(cells) else ""
            rows.append(row)
        tables.append((headers, rows))

    for line in lines:
        if re.match(r"^\s*\|.*\|\s*$", line):
            run.append(line)
        else:
            flush()
    flush()
    return tables


def _sections(lines: list[str]) -> list[tuple[str, list[str]]]:
    out: list[tuple[str, list[str]]] = []
    heading = ""
    body: list[str] = []
    for line in lines:
        if line.startswith("## "):
            if heading or body:
                out.append((heading, body))
            heading = line[3:].strip()
            body = []
        else:
            body.append(line)
    if heading or body:
        out.append((heading, body))
    return out


def _title_line(lines: list[str]) -> str | None:
    for line in lines:
        if line.startswith("# "):
            return line
    return None


def with_title_date(text: str, date: str) -> TitleFix:
    """Return text with the title date set to `date`, or None if unchanged."""
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}", date):
        return TitleFix(None, None)
    eol = "\r\n" if "\r\n" in text else "\n"
    lines = text.splitlines()
    for index, line in enumerate(lines):
        if not line.startswith("# "):
            continue
        old_match = UPDATED_RE.search(line)
        old_date = old_match.group(2) if old_match else None
        if old_match:
            new_line = UPDATED_RE.sub(rf"\g<1>{date}", line, count=1)
        else:
            new_line = f"{line.rstrip()} (updated {date})"
        if new_line == line:
            return TitleFix(None, old_date)
        lines[index] = new_line
        trailing = eol if text.endswith(("\n", "\r\n")) else ""
        return TitleFix(eol.join(lines) + trailing, old_date)
    return TitleFix(None, None)


def _strip_fenced_lines(lines: list[str]) -> list[str]:
    """Blank out lines inside fenced code blocks (keeps overall line count)."""
    out: list[str] = []
    fence = ""
    for line in lines:
        stripped = line.strip()
        indent = _indent_cols(line)
        if fence:
            if indent <= 3:
                run = len(stripped) - len(stripped.lstrip(fence[0]))
                if run >= len(fence) and not stripped[run:].strip():
                    fence = ""
            out.append("")
            continue
        if indent <= 3 and stripped.startswith(("```", "~~~")):
            ch = stripped[0]
            fence = ch * (len(stripped) - len(stripped.lstrip(ch)))
            out.append("")
            continue
        out.append(line)
    return out


def newest_state_section(
    lines: list[str],
) -> tuple[str, list[str], list[dict[str, str]]] | None:
    """Newest ## section whose table has a State/Status column."""
    found = None
    lines = _strip_fenced_lines(lines)
    for heading, body in _sections(lines):
        for headers, rows in _table_models(body):
            if any(h.casefold() in ("state", "status") for h in headers):
                found = (heading, headers, rows)
    return found


def frontier_merge_claims(
    lines: list[str],
) -> list[tuple[str, str, list[int]]]:
    """(ticket, state cell, [PR numbers]) for frontier rows claiming merged."""
    claims = []
    lines = _strip_fenced_lines(lines)
    for heading, body in _sections(lines):
        if "frontier" not in heading.casefold():
            continue
        for headers, rows in _table_models(body):
            blocked_col = next(
                (h for h in headers if h.casefold() == "blocked by"), None
            )
            if blocked_col is None:
                continue
            for row in rows:
                blocked = _strip(row.get(blocked_col, ""))
                if not MERGED_CLAIM_RE.match(blocked):
                    continue
                claim = blocked.split(";", 1)[0]
                close = claim.find(")")
                if close != -1:
                    claim = claim[: close + 1]
                prs = [int(n) for n in REF_RE.findall(claim)]
                if prs:
                    ticket = _strip(next(iter(row.values()), ""))
                    claims.append((ticket, blocked, prs))
    return claims


def frontier_done_in_ready(lines: list[str]) -> list[tuple[str, str, str]]:
    """(group label, ticket, blocked cell) for done rows placed in ready groups."""
    out: list[tuple[str, str, str]] = []
    lines = _strip_fenced_lines(lines)
    group = ""
    in_frontier = False
    run: list[str] = []

    def flush() -> None:
        nonlocal run
        if not run:
            return
        tables = _table_models(run)
        run = []
        if not group or not READY_GROUP_RE.search(group):
            return
        for headers, rows in tables:
            blocked_col = next(
                (h for h in headers if h.casefold() == "blocked by"), None
            )
            if blocked_col is None:
                continue
            for row in rows:
                blocked = _strip(row.get(blocked_col, ""))
                if DONE_CLAIM_RE.match(blocked):
                    ticket = _strip(next(iter(row.values()), ""))
                    out.append((group, ticket, blocked))

    for line in lines:
        if line.startswith("## "):
            flush()
            in_frontier = "frontier" in line[3:].casefold()
            group = ""
        elif line.startswith("### "):
            flush()
            group = line[4:].strip()
        elif re.match(r"^\s*\|.*\|\s*$", line):
            if in_frontier:
                run.append(line)
        else:
            flush()
    flush()
    return out


def _indent_cols(line: str) -> int:
    cols = 0
    for ch in line:
        if ch == " ":
            cols += 1
        elif ch == "\t":
            cols += 4
        else:
            break
    return cols


def live_snapshot_age_minutes(text: str, now_ms: int) -> float | str | None:
    """Minutes since the real (unfenced) block's stamp; "malformed"; None if absent."""
    fence = ""
    region: list[str] | None = None
    for line in text.splitlines(keepends=True):
        stripped = line.strip()
        indent = _indent_cols(line)
        if fence:
            if indent <= 3:
                run = len(stripped) - len(stripped.lstrip(fence[0]))
                if run >= len(fence) and not stripped[run:].strip():
                    fence = ""
            if region is not None:
                break
            continue
        if indent <= 3 and stripped.startswith(("```", "~~~")):
            ch = stripped[0]
            fence = ch * (len(stripped) - len(stripped.lstrip(ch)))
            if region is not None:
                break
            continue
        if indent <= 3 and stripped == SNAPSHOT_START and region is None:
            region = [line]
            continue
        if region is not None:
            region.append(line)
            if indent <= 3 and stripped == SNAPSHOT_END:
                break
    if region is None:
        return None
    match = SNAPSHOT_TS_RE.search("".join(region))
    if not match:
        return "malformed"
    try:
        when = datetime.strptime(match.group(1), "%Y-%m-%d %H:%M").replace(tzinfo=UTC)
    except ValueError:
        return "malformed"
    return (now_ms - int(when.timestamp() * 1000)) / 60000


def _ci_of(rollup: object) -> str:
    if not isinstance(rollup, list) or not rollup:
        return "none"
    pending = False
    bad = {
        "FAILURE",
        "ERROR",
        "TIMED_OUT",
        "CANCELLED",
        "ACTION_REQUIRED",
        "STARTUP_FAILURE",
    }
    wait = {"PENDING", "IN_PROGRESS", "QUEUED", "EXPECTED", "WAITING"}
    for check in rollup:
        if not isinstance(check, dict):
            continue
        state = str(
            check.get("conclusion") or check.get("state") or check.get("status") or ""
        ).upper()
        if not state:
            continue
        if state in bad:
            return "fail"
        if state in wait:
            pending = True
    return "pending" if pending else "pass"


class PrResult(NamedTuple):
    state: str
    merge: str
    ci: str


def gh_lookup(
    number: int,
    repo: str,
    runner: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
) -> tuple[PrResult | None, str | None]:
    """Return (PrResult, None) or (None, error)."""
    try:
        proc = runner(
            [
                "gh",
                "pr",
                "view",
                str(number),
                "--repo",
                repo,
                "--json",
                "state,mergeStateStatus,statusCheckRollup",
            ],
            capture_output=True,
            text=True,
            timeout=20,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        return None, str(exc)
    if proc.returncode != 0:
        msg = (proc.stderr or proc.stdout or f"exit {proc.returncode}").strip()
        first = msg.splitlines()[0][:160] if msg else f"exit {proc.returncode}"
        return None, first
    try:
        payload = json.loads(proc.stdout or "{}")
    except ValueError as exc:
        return None, f"bad JSON: {exc}"
    if not isinstance(payload, dict):
        return None, "bad JSON: expected object"
    return (
        PrResult(
            state=str(payload.get("state") or "?").upper(),
            merge=str(payload.get("mergeStateStatus") or "").upper(),
            ci=_ci_of(payload.get("statusCheckRollup")),
        ),
        None,
    )


def _format_age(ms: int) -> str:
    minutes = max(0, ms // 60000)
    if minutes < 1:
        return "<1m"
    if minutes < 60:
        return f"{minutes}m"
    hours = minutes // 60
    if hours < 24:
        return f"{hours}h"
    return f"{hours // 24}d"


def inspect(
    text: str,
    *,
    stale_minutes: int = 30,
    snapshot_max_minutes: int = 60,
    mtime_ms: int | None = None,
    now_ms: int | None = None,
    pr_lookup: Callable[[int], tuple[PrResult | None, str | None]] | None = None,
) -> tuple[list[str], list[str]]:
    """Return (errors, warnings) for the board text."""
    errors: list[str] = []
    warnings: list[str] = []
    lines = text.splitlines()
    for group, ticket, blocked in frontier_done_in_ready(lines):
        errors.append(
            f"frontier row '{ticket}' is '{blocked}' inside the '{group}' group; "
            "move done rows out of the ready group (or drop them)"
        )
    for ticket, blocked, prs in frontier_merge_claims(lines):
        for number in prs:
            if pr_lookup is None:
                continue
            result, error = pr_lookup(number)
            if result is None:
                warnings.append(f"frontier PR #{number}: gh unavailable: {error}")
                continue
            if result.state != "MERGED":
                errors.append(
                    f"frontier row '{ticket}' says '{blocked}' but "
                    f"PR #{number} is {result.state}"
                )
    if now_ms is not None:
        snap_age = live_snapshot_age_minutes(text, now_ms)
        if snap_age == "malformed":
            warnings.append("Live snapshot block has no parseable generated timestamp")
        elif isinstance(snap_age, (int, float)) and snap_age < 0:
            warnings.append(
                "Live snapshot generated timestamp is in the future — "
                "check the stamp/clock"
            )
        elif isinstance(snap_age, (int, float)) and snap_age > snapshot_max_minutes:
            warnings.append(
                f"Live snapshot generated {_format_age(int(snap_age * 60000))} ago "
                f"(stale > {snapshot_max_minutes}m; run scripts/board-sync.py)"
            )
    if mtime_ms is not None and now_ms is not None:
        age_ms = now_ms - mtime_ms
        if age_ms > stale_minutes * 60000:
            warnings.append(
                f"board.md edited {_format_age(age_ms)} ago (stale > {stale_minutes}m)"
            )
    title = _title_line(lines)
    title_match = UPDATED_RE.search(title) if title else None
    title_date = title_match.group(2) if title_match else None
    state = newest_state_section(lines)
    if state is None:
        warnings.append("no ## section carries a State/Status table")
        return errors, warnings
    heading, headers, rows = state
    section_match = DATE_RE.search(heading)
    section_date = section_match.group(1) if section_match else None
    if title_date and section_date and title_date != section_date:
        errors.append(
            f"title date {title_date} != newest section date {section_date} "
            "(run --fix-date or click Fix in the board panel)"
        )
    elif not title_date and section_date:
        warnings.append(
            f"title has no (updated YYYY-MM-DD); newest section is {section_date}"
        )
    elif title_date and not section_date:
        warnings.append("newest state section heading has no date")
    state_col = next(h for h in headers if h.casefold() in ("state", "status"))
    title_seen = False
    for row in rows:
        cell = row.get(state_col, "")
        lead_cf = _lead_of(cell).casefold()
        neg_merged = re.search(
            r"\b(?:not|never|non|isn['’]?t|wasn['’]?t|hasn['’]?t|haven['’]?t"
            r"|aren['’]?t|weren['’]?t|couldn['’]?t|won['’]?t|cannot|can['’]?t)"
            r"(?:[- ]+(?:yet|been|be|fully|quite|actually|being|all|completely)){0,3}"
            r"[- ]+merged\b",
            lead_cf,
        )
        claims_merged = bool(re.search(r"\bmerged\b", lead_cf) and not neg_merged)
        lead = _lead_of(cell)
        if PR_RE.search(lead):
            scope = lead
        else:
            base = cell.split(";", 1)[0]
            first_pr = PR_RE.search(base)
            paren = base.find("(", first_pr.end()) if first_pr else -1
            scope = base[:paren] if paren != -1 else base
        prs = sorted({int(n) for n in PR_RE.findall(scope)})
        for number in prs:
            if pr_lookup is None:
                continue
            result, error = pr_lookup(number)
            if result is None:
                warnings.append(f"PR #{number}: gh unavailable: {error}")
                continue
            is_merged = result.state == "MERGED"
            if claims_merged and not is_merged:
                errors.append(
                    f"track row says merged but PR #{number} is {result.state}"
                )
            elif not claims_merged and is_merged:
                errors.append(
                    f"track row is not merged but PR #{number} is MERGED "
                    f"(update the State cell?)"
                )
        title_seen = True
    if not title_seen:
        warnings.append("newest state table has no rows")
    return errors, warnings


def self_test() -> int:
    checks: list[tuple[str, bool]] = []

    def check(name: str, condition: bool) -> None:
        checks.append((name, condition))

    base = "# Board (updated 2026-01-01)\n\n## 2026-01-02 work\n"
    fixed = with_title_date(base, "2026-01-02")
    check("replaces title date", fixed.text == base.replace("2026-01-01", "2026-01-02"))
    check("reports old date", fixed.old == "2026-01-01")
    check("idempotent", with_title_date(fixed.text, "2026-01-02").text is None)
    added = with_title_date("# Board\n## 2026-01-02 work\n", "2026-01-02")
    check(
        "appends date",
        added.text == "# Board (updated 2026-01-02)\n## 2026-01-02 work\n",
    )
    crlf = "# Board (updated 2026-01-01)\r\n## 2026-01-02 work\r\n"
    check(
        "keeps CRLF",
        with_title_date(crlf, "2026-01-02").text
        == crlf.replace("2026-01-01", "2026-01-02"),
    )
    check("bad date", with_title_date(base, "nope").text is None)
    check("no heading", with_title_date("just text", "2026-01-02").text is None)

    clean_board = (
        "# Board (updated 2026-01-02)\n\n"
        "## 2026-01-02 work\n\n"
        "| Track | State |\n|---|---|\n"
        "| ticket 01 | **MERGED PR #10** (done) |\n"
        "| ticket 02 | worker in flight PR #11 |\n\n"
        "## Refreshed ticket frontier\n\n"
        "### ready\n\n"
        "| Ticket | Backlog | Blocked by |\n|---|---|---|\n"
        "| feature/issues/01-x.md | x | merged (#10) |\n"
    )
    states = {
        10: PrResult("MERGED", "UNKNOWN", "pass"),
        11: PrResult("OPEN", "CLEAN", "pending"),
    }

    def lookup(number: int) -> tuple[PrResult | None, str | None]:
        return states.get(number), None

    errors, warnings = inspect(clean_board, pr_lookup=lookup)
    check("clean board has no errors", errors == [])
    check("clean board has no warnings", warnings == [])

    class _Proc:
        def __init__(self, returncode: int = 0, stdout: str = "", stderr: str = ""):
            self.returncode = returncode
            self.stdout = stdout
            self.stderr = stderr

    def timeout_runner(cmd, **kwargs):
        raise subprocess.TimeoutExpired(cmd=cmd, timeout=1)

    raw, gh_error = gh_lookup(1, REPO, runner=timeout_runner)
    check("gh_lookup timeout returns error", raw is None and bool(gh_error))
    raw, gh_error = gh_lookup(
        1, REPO, runner=lambda cmd, **k: _Proc(returncode=1, stderr="auth failed")
    )
    check(
        "gh_lookup non-zero exit returns stderr",
        raw is None and gh_error == "auth failed",
    )
    raw, gh_error = gh_lookup(
        1, REPO, runner=lambda cmd, **k: _Proc(returncode=0, stdout="not json")
    )
    check(
        "gh_lookup bad JSON returns error",
        raw is None and bool(gh_error) and "bad JSON" in gh_error,
    )
    raw, gh_error = gh_lookup(
        1,
        REPO,
        runner=lambda cmd, **k: _Proc(
            returncode=0,
            stdout='{"state":"OPEN","mergeStateStatus":"CLEAN","statusCheckRollup":[]}',
        ),
    )
    check(
        "gh_lookup parses valid payload",
        raw == PrResult("OPEN", "CLEAN", "none") and gh_error is None,
    )
    for bad_payload in ("[]", "null"):
        raw, gh_error = gh_lookup(
            1,
            REPO,
            runner=lambda cmd, payload=bad_payload, **k: _Proc(
                returncode=0, stdout=payload
            ),
        )
        check(
            f"gh_lookup {bad_payload} JSON returns object error",
            raw is None and bool(gh_error) and "expected object" in gh_error,
        )

    stale_title = clean_board.replace("updated 2026-01-02", "updated 2026-01-01")
    errors, _ = inspect(stale_title, pr_lookup=lookup)
    check("title mismatch errors", any("title date" in e for e in errors))

    bad_track = clean_board.replace(
        "| ticket 02 | worker in flight PR #11 |",
        "| ticket 02 | **MERGED PR #11** (done) |",
    )
    errors, _ = inspect(bad_track, pr_lookup=lookup)
    check("merged claim vs OPEN PR errors", any("merged" in e.lower() for e in errors))

    detail_mentions_merged = clean_board.replace(
        "| ticket 02 | worker in flight PR #11 |",
        "| ticket 02 | **PR #11 PR-ready**; rebased on merged main |",
    )
    errors, _ = inspect(detail_mentions_merged, pr_lookup=lookup)
    check(
        "merged word in detail after lead is not a merged claim",
        not any("track row says merged" in e for e in errors),
    )
    unmerged_lead = clean_board.replace(
        "| ticket 02 | worker in flight PR #11 |",
        "| ticket 02 | PR #11 unmerged |",
    )
    errors, _ = inspect(unmerged_lead, pr_lookup=lookup)
    check(
        "unmerged lead is not a merged claim",
        not any("track row says merged" in e for e in errors),
    )

    with tempfile.TemporaryDirectory() as tmp:
        crlf_path = Path(tmp) / "crlf.md"
        crlf_path.write_bytes(b"# B (updated 2026-01-01)\r\n\r\n## 2026-01-02 work\r\n")
        crlf_text = read_board(crlf_path)
        check("read_board preserves CRLF", "\r\n" in crlf_text)
        fixed = with_title_date(crlf_text, "2026-01-02")
        check(
            "fix-date style rewrite keeps CRLF",
            fixed.text is not None
            and fixed.text == crlf_text.replace("2026-01-01", "2026-01-02"),
        )

    bad_frontier = clean_board.replace("merged (#10)", "merged (#11)")
    errors, _ = inspect(bad_frontier, pr_lookup=lookup)
    check("frontier merged claim errors", any("frontier" in e for e in errors))

    extra_ref_board = clean_board.replace(
        "| feature/issues/01-x.md | x | merged (#10) |",
        "| feature/issues/01-x.md | x | merged (#10); follow-up PR #99 |",
    )
    seen_refs: list[int] = []

    def ref_lookup(number: int) -> tuple[PrResult | None, str | None]:
        seen_refs.append(number)
        return lookup(number)

    errors, _ = inspect(extra_ref_board, pr_lookup=ref_lookup)
    check(
        "frontier merged claim checks only its own PR ref",
        errors == [] and 99 not in seen_refs and 10 in seen_refs,
    )

    not_merged_lead = clean_board.replace(
        "| ticket 02 | worker in flight PR #11 |",
        "| ticket 02 | PR #11 not merged |",
    )
    errors, _ = inspect(not_merged_lead, pr_lookup=lookup)
    check(
        "negated merged wording is not a merged claim",
        not any("track row says merged" in e for e in errors),
    )
    not_yet_lead = clean_board.replace(
        "| ticket 02 | worker in flight PR #11 |",
        "| ticket 02 | PR #11 not yet merged |",
    )
    errors, _ = inspect(not_yet_lead, pr_lookup=lookup)
    check(
        "not-yet-merged wording is not a merged claim",
        not any("track row says merged" in e for e in errors),
    )
    not_yet_been_lead = clean_board.replace(
        "| ticket 02 | worker in flight PR #11 |",
        "| ticket 02 | PR #11 not yet been merged |",
    )
    errors, _ = inspect(not_yet_been_lead, pr_lookup=lookup)
    check(
        "not-yet-been-merged wording is not a merged claim",
        not any("track row says merged" in e for e in errors),
    )
    detail_pr_board = clean_board.replace(
        "| ticket 02 | worker in flight PR #11 |",
        "| ticket 02 | **PR #11 PR-ready**; rebased on merged PR #10 |",
    )
    errors, _ = inspect(detail_pr_board, pr_lookup=lookup)
    check(
        "detail PR refs outside the lead are not checked",
        errors == [],
    )
    mixed_claim_board = clean_board.replace(
        "| ticket 02 | worker in flight PR #11 |",
        "| ticket 02 | **MERGED** PR #10 (follow-up PR #11) |",
    )
    seen_mixed: list[int] = []

    def mixed_lookup(number: int) -> tuple[PrResult | None, str | None]:
        seen_mixed.append(number)
        return lookup(number)

    errors, _ = inspect(mixed_claim_board, pr_lookup=mixed_lookup)
    check(
        "follow-up PR in parenthetical is not part of merged claim",
        errors == [] and 10 in seen_mixed and 11 not in seen_mixed,
    )
    for wording in (
        "PR #11 cannot be merged",
        "PR #11 can't be merged",
        "PR #11 not fully merged",
        "PR #11 haven't been merged",
    ):
        board = clean_board.replace(
            "| ticket 02 | worker in flight PR #11 |",
            f"| ticket 02 | {wording} |",
        )
        errors, _ = inspect(board, pr_lookup=lookup)
        check(
            f"negated wording '{wording}' is not a merged claim",
            not any("track row says merged" in e for e in errors),
        )

    fenced_state = clean_board.rstrip("\n") + (
        "\n\n```md\n## 2026-01-03 template\n\n"
        "| Track | State |\n|---|---|\n| fake | **MERGED PR #10** |\n```\n"
    )
    errors, warnings = inspect(fenced_state, pr_lookup=lookup)
    check(
        "fenced state table ignored by section scan",
        errors == [] and warnings == [],
    )
    undated_section = clean_board.replace("## 2026-01-02 work", "## Current work")
    errors, warnings = inspect(undated_section, pr_lookup=lookup)
    check(
        "undated state section heading warns",
        any("newest state section heading has no date" in w for w in warnings),
    )

    errors, warnings = inspect(
        clean_board,
        mtime_ms=0,
        now_ms=31 * 60000,
        pr_lookup=lookup,
    )
    check(
        "stale board warns only", errors == [] and any("stale" in w for w in warnings)
    )

    errors, warnings = inspect(clean_board, pr_lookup=lambda _n: (None, "gh missing"))
    check(
        "gh outage warns only",
        errors == [] and any("gh unavailable" in w for w in warnings),
    )

    done_ready = clean_board.replace(
        "| feature/issues/01-x.md | x | merged (#10) |",
        "| feature/issues/01-x.md | x | merged (#10) |\n"
        "| feature/issues/02-y.md | y | done — report at retired/r.md |",
    )
    errors, _ = inspect(done_ready, pr_lookup=lookup)
    check(
        "done row in ready group errors",
        any(
            "02-y.md" in e and "inside the 'ready' group" in e and "done —" in e
            for e in errors
        ),
    )
    done_blocked = done_ready.replace("### ready", "### Blocked by dependency")
    errors, _ = inspect(done_blocked, pr_lookup=lookup)
    check(
        "done row outside ready group is fine",
        not any("ready group" in e for e in errors),
    )

    snap_ms = int(datetime(2026, 1, 2, 0, 0, tzinfo=UTC).timestamp() * 1000)
    snap_board = (
        clean_board.rstrip("\n")
        + "\n\n<!-- board-sync:start -->\n"
        + "## Live snapshot (generated 2026-01-02 00:00 UTC)\n\n"
        + "**Worktrees (0)**\n- none\n"
        + "<!-- board-sync:end -->\n"
    )
    errors, warnings = inspect(
        snap_board, now_ms=snap_ms + 30 * 60000, pr_lookup=lookup
    )
    check(
        "fresh live snapshot has no warning",
        not any("Live snapshot" in w for w in warnings),
    )
    errors, warnings = inspect(
        snap_board, now_ms=snap_ms + 90 * 60000, pr_lookup=lookup
    )
    check(
        "stale live snapshot warns",
        any("Live snapshot generated" in w for w in warnings),
    )
    errors, warnings = inspect(
        snap_board,
        now_ms=snap_ms + 15 * 60000,
        snapshot_max_minutes=10,
        pr_lookup=lookup,
    )
    check(
        "custom snapshot threshold warns",
        any("stale > 10m" in w for w in warnings),
    )
    errors, warnings = inspect(
        snap_board,
        now_ms=snap_ms + 90 * 60000,
        snapshot_max_minutes=120,
        pr_lookup=lookup,
    )
    check(
        "higher snapshot threshold stays quiet",
        not any("Live snapshot" in w for w in warnings),
    )
    malformed = snap_board.replace(
        "## Live snapshot (generated 2026-01-02 00:00 UTC)", "## Live snapshot"
    )
    errors, warnings = inspect(malformed, now_ms=snap_ms, pr_lookup=lookup)
    check(
        "malformed live snapshot warns",
        any("parseable" in w for w in warnings),
    )
    impossible = snap_board.replace("2026-01-02 00:00 UTC", "2026-02-30 00:00 UTC")
    errors, warnings = inspect(impossible, now_ms=snap_ms, pr_lookup=lookup)
    check(
        "impossible snapshot date warns as malformed",
        any("parseable" in w for w in warnings),
    )
    errors, warnings = inspect(clean_board, now_ms=snap_ms, pr_lookup=lookup)
    check(
        "absent board-sync block emits no snapshot warning",
        not any("Live snapshot" in w for w in warnings),
    )
    example = (
        "```md\n"
        f"{SNAPSHOT_START}\n"
        "## Live snapshot (generated 2020-01-01 00:00 UTC)\n"
        f"{SNAPSHOT_END}\n"
        "```\n"
    )
    fenced_only = clean_board.rstrip("\n") + "\n\n" + example
    errors, warnings = inspect(fenced_only, now_ms=snap_ms, pr_lookup=lookup)
    check(
        "fenced snapshot example emits no snapshot warning",
        not any("Live snapshot" in w for w in warnings),
    )
    real_block = (
        f"{SNAPSHOT_START}\n"
        "## Live snapshot (generated 2026-01-02 00:00 UTC)\n"
        f"{SNAPSHOT_END}\n"
    )
    example_then_real = clean_board.rstrip("\n") + "\n\n" + example + "\n" + real_block
    errors, warnings = inspect(
        example_then_real, now_ms=snap_ms + 30 * 60000, pr_lookup=lookup
    )
    real_age = live_snapshot_age_minutes(example_then_real, snap_ms + 30 * 60000)
    check(
        "real snapshot after fenced example uses real timestamp",
        not any("Live snapshot" in w for w in warnings)
        and isinstance(real_age, (int, float))
        and abs(real_age - 30.0) < 0.01,
    )
    errors, warnings = inspect(
        example_then_real, now_ms=snap_ms + 90 * 60000, pr_lookup=lookup
    )
    check(
        "real snapshot after fenced example goes stale with real age",
        any("Live snapshot generated 1h ago" in w for w in warnings),
    )
    indented_example = (
        f"    {SNAPSHOT_START}\n"
        "    ## Live snapshot (generated 2020-01-01 00:00 UTC)\n"
        f"    {SNAPSHOT_END}\n"
    )
    indented_then_real = (
        clean_board.rstrip("\n") + "\n\n" + indented_example + "\n" + real_block
    )
    errors, warnings = inspect(
        indented_then_real, now_ms=snap_ms + 30 * 60000, pr_lookup=lookup
    )
    check(
        "indented snapshot example ignored, real block used",
        not any("Live snapshot" in w for w in warnings),
    )
    errors, warnings = inspect(snap_board, now_ms=snap_ms - 60000, pr_lookup=lookup)
    check(
        "future snapshot timestamp warns",
        any("in the future" in w for w in warnings),
    )

    canonical_ready = clean_board.replace(
        "### ready", "### Unblocked / ready (file-disjoint where noted)"
    ).replace(
        "| feature/issues/01-x.md | x | merged (#10) |",
        "| feature/issues/01-x.md | x | merged (#10) |\n"
        "| feature/issues/03-z.md | z | Done — report at retired/z.md |",
    )
    errors, _ = inspect(canonical_ready, pr_lookup=lookup)
    check(
        "canonical Unblocked / ready group and Done case match",
        any(
            "03-z.md" in e and "Unblocked / ready" in e and "Done —" in e
            for e in errors
        ),
    )
    non_frontier = clean_board + (
        "\n## Notes\n\n### ready\n\n"
        "| Ticket | Backlog | Blocked by |\n|---|---|---|\n"
        "| x | y | done — not frontier |\n"
    )
    errors, _ = inspect(non_frontier, pr_lookup=lookup)
    check(
        "non-frontier ready table is not flagged",
        not any("ready group" in e for e in errors),
    )

    stateless = (
        "# Board (updated 2026-01-02)\n\n"
        "## Refreshed ticket frontier\n\n"
        "### Unblocked / ready\n\n"
        "| Ticket | Backlog | Blocked by |\n|---|---|---|\n"
        "| feature/issues/04-w.md | w | done — report at retired/w.md |\n\n"
        "<!-- board-sync:start -->\n"
        "## Live snapshot (generated 2026-02-30 00:00 UTC)\n"
        "<!-- board-sync:end -->\n"
    )
    errors, warnings = inspect(stateless, now_ms=snap_ms, pr_lookup=lookup)
    check(
        "new checks survive a state-less board",
        any("04-w.md" in e for e in errors)
        and any("no ## section carries a State/Status table" in w for w in warnings)
        and any("parseable" in w for w in warnings),
    )
    errors, warnings = inspect(
        stateless,
        mtime_ms=snap_ms - 90 * 60000,
        now_ms=snap_ms,
        pr_lookup=lookup,
    )
    check(
        "stale-mtime warning emitted on a state-less board",
        any("board.md edited" in w and "stale" in w for w in warnings)
        and any("no ## section carries a State/Status table" in w for w in warnings),
    )
    stateless_merged = stateless.replace(
        "| feature/issues/04-w.md | w | done — report at retired/w.md |",
        "| feature/issues/04-w.md | w | done — report at retired/w.md |\n"
        "| feature/issues/05-b.md | b | merged (#11) |",
    )
    errors, _ = inspect(stateless_merged, now_ms=snap_ms, pr_lookup=lookup)
    check(
        "frontier merged claim checked on a state-less board",
        any("05-b.md" in e and "PR #11 is OPEN" in e for e in errors),
    )

    non_frontier_merged = clean_board + (
        "\n## Notes\n\n"
        "| Ticket | Backlog | Blocked by |\n|---|---|---|\n"
        "| n1 | x | merged (#11) |\n"
    )
    errors, _ = inspect(non_frontier_merged, pr_lookup=lookup)
    check(
        "merged claim in a non-frontier Blocked by table is not flagged",
        not any("n1" in e for e in errors),
    )

    bogus_ref_board = clean_board.replace(
        "| ticket 02 | worker in flight PR #11 |",
        "| ticket 02 | unblocked per Cargo #12516 (PR #11 work in flight) |",
    )
    seen: list[int] = []

    def counting_lookup(number: int) -> tuple[PrResult | None, str | None]:
        seen.append(number)
        return lookup(number)

    errors, _ = inspect(bogus_ref_board, pr_lookup=counting_lookup)
    check(
        "bare #NNN in track state is not treated as a PR ref",
        12516 not in seen and 11 in seen and errors == [],
    )

    with tempfile.TemporaryDirectory() as tmp:
        no_title = Path(tmp) / "no-title.md"
        no_title.write_text(
            "## 2026-01-02 work\n\n| Track | State |\n|---|---|\n| t | queued |\n",
            encoding="utf-8",
        )
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = main(["--board", str(no_title), "--fix-date", "--no-gh"])
        check(
            "--fix-date without title heading reports and exits 1",
            rc == 1
            and "title heading" in out.getvalue()
            and no_title.read_text(encoding="utf-8").startswith("## 2026-01-02 work"),
        )

        bad_board = Path(tmp) / "utf16.md"
        bad_board.write_bytes("# Board\n".encode("utf-16"))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = main(["--board", str(bad_board), "--no-gh"])
        check(
            "non-UTF-8 board reports clean error",
            rc == 1 and "cannot read" in out.getvalue(),
        )

        bom_path = Path(tmp) / "bom.md"
        bom_body = (
            "# Board (updated 2026-01-01)\n\n## 2026-01-02 work\n\n"
            "| Track | State |\n|---|---|\n| t | **MERGED PR #10** |\n"
        )
        bom_path.write_bytes(b"\xef\xbb\xbf" + bom_body.encode("utf-8"))
        bom_text = read_board(bom_path)
        errors, _ = inspect(bom_text, pr_lookup=lookup)
        check(
            "BOM board title date mismatch detected",
            any("title date" in e for e in errors),
        )
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = main(["--board", str(bom_path), "--fix-date", "--no-gh"])
        fixed_bytes = bom_path.read_bytes()
        check(
            "--fix-date preserves UTF-8 BOM",
            rc == 0
            and fixed_bytes.startswith(b"\xef\xbb\xbf")
            and b"updated 2026-01-02" in fixed_bytes,
        )

    passed = sum(1 for _, ok in checks if ok)
    for name, ok in checks:
        if not ok:
            print(f"self-test FAIL: {name}")
    print(f"board-hygiene self-test: {passed}/{len(checks)} passed")
    return 0 if passed == len(checks) else 1


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--board", default=".scratch/board.md")
    parser.add_argument("--repo", default=REPO)
    parser.add_argument("--fix-date", action="store_true")
    parser.add_argument("--no-gh", action="store_true")
    parser.add_argument("--stale-minutes", type=int, default=30)
    parser.add_argument("--snapshot-max-minutes", type=int, default=60)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    path = Path(args.board)
    try:
        text = read_board(path)
    except (OSError, UnicodeDecodeError) as exc:
        print(f"board-hygiene: cannot read {path}: {exc}")
        return 1
    if args.fix_date:
        has_bom = False
        try:
            has_bom = path.read_bytes()[:3] == b"\xef\xbb\xbf"
        except OSError:
            pass
        state = newest_state_section(text.splitlines())
        section_date = (
            DATE_RE.search(state[0]).group(1)
            if state and DATE_RE.search(state[0])
            else None
        )
        if section_date:
            fixed = with_title_date(text, section_date)
            if fixed.text is not None:
                with open(path, "w", encoding="utf-8", newline="") as handle:
                    handle.write(("\ufeff" if has_bom else "") + fixed.text)
                text = fixed.text
                print(f"fixed title date: {fixed.old or '(none)'} -> {section_date}")
            elif _title_line(text.splitlines()):
                print(f"title date already {section_date}")
            else:
                print("no '# ' title heading to add the date to")
                return 1
        else:
            print("no dated ## section heading to copy")
    mtime_ms = None
    try:
        mtime_ms = int(path.stat().st_mtime * 1000)
    except OSError:
        pass
    cache: dict[int, tuple[PrResult | None, str | None]] = {}

    def lookup(number: int) -> tuple[PrResult | None, str | None]:
        if number not in cache:
            cache[number] = gh_lookup(number, args.repo)
        return cache[number]

    errors, warnings = inspect(
        text,
        stale_minutes=args.stale_minutes,
        snapshot_max_minutes=args.snapshot_max_minutes,
        mtime_ms=mtime_ms,
        now_ms=int(time.time() * 1000),
        pr_lookup=None if args.no_gh else lookup,
    )
    print(f"board-hygiene: {path}")
    if not errors and not warnings:
        print("  clean")
    for message in errors:
        print(f"  FAIL {message}")
    for message in warnings:
        print(f"  WARN {message}")
    print(
        f"summary: {len(errors)} error(s), {len(warnings)} warning(s)"
        f" (gh checks: {'skipped' if args.no_gh else len(cache)})"
    )
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
