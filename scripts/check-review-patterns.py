#!/usr/bin/env python3
"""Gate: mechanically-checkable defect shapes from frozen-review/CodeRabbit rounds."""

import atexit
import contextlib
import io
import json
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

_STR_RE = re.compile(r'"(?:[^"\\]|\\.)*"')
_BLOCK_COMMENT_RE = re.compile(r"/\*.*?\*/")
_CHAR_RE = re.compile(
    r"'(?:[^'\\\n]|\\(?:[nrt\\0'\x22]|x[0-9A-Fa-f]{2}|u\{[0-9A-Fa-f]{1,6}\}))'"
)
_RAW_STR_RE = re.compile(r"(?:br|cr|r)(#+)?\"")


def _code_only(
    line: str, in_block: bool, raw_closer: str | None, keep_strings: bool = False
) -> tuple[str, bool, str | None]:
    """Blank comments (threading multi-line state) with string awareness.

    Same shape as check-doc-orphans `code_only` (#293 precedent): `//`
    starts a comment only outside strings/blocks, `/*` opens only outside
    strings, quotes inside blocks never open strings. `keep_strings`
    preserves double-quoted/raw spans but blanks comments (char literals
    stay blanked so `'"'` cannot forge a quote). An unterminated `"`
    runs to EOL (backslash-newline continuation) so braces in the tail
    never skew depth. Lifetimes survive via `_CHAR_RE` (needs closing
    `'`, handles `\\u{...}`).
    """
    out: list[str] = []
    i, n = 0, len(line)
    while i < n:
        if raw_closer is not None:
            end = line.find(raw_closer, i)
            if end == -1:
                if keep_strings:
                    out.append(line[i:])
                return "".join(out), in_block, raw_closer
            if keep_strings:
                out.append(line[i : end + len(raw_closer)])
            i = end + len(raw_closer)
            raw_closer = None
            continue
        if in_block:
            end = line.find("*/", i)
            if end == -1:
                return "".join(out), True, None
            i = end + 2
            in_block = False
            continue
        if line.startswith("//", i):
            break
        if line.startswith("/*", i):
            in_block = True
            i += 2
            continue
        m = _STR_RE.match(line, i)
        if m:
            if keep_strings:
                out.append(line[i : m.end()])
            i = m.end()
            continue
        if line[i] == '"':
            if keep_strings:
                out.append(line[i:])
            return "".join(out), in_block, raw_closer
        m = _RAW_STR_RE.match(line, i)
        if m and (i == 0 or not (line[i - 1].isalnum() or line[i - 1] == "_")):
            hashes = m.group(1) or ""
            raw_closer = '"' + "#" * len(hashes)
            if keep_strings:
                out.append(line[i : m.end()])
            i = m.end()
            continue
        m = _CHAR_RE.match(line, i)
        if m:
            i = m.end()
            continue
        out.append(line[i])
        i += 1
    return "".join(out), in_block, raw_closer


def code_braces(line: str) -> tuple[int, int]:
    """(opens, closes) ignoring string/char literals, /*...*/ and // comments."""
    # Single-line view (callers thread `in_block`/`raw_closer` across lines
    # via `_code_only` for multi-line `/*...*/`/raw spans — #279).
    blanked, _, _ = _code_only(line, False, None, False)
    return blanked.count("{"), blanked.count("}")


FILTER_MAP_RE = re.compile(
    r"filter_map\(\s*Result::ok\s*\)"
    r"|filter_map\(\s*\|\s*[A-Za-z_][A-Za-z0-9_]*\s*\|\s*[A-Za-z_][A-Za-z0-9_]*\.ok\(\)\s*\)"
    r"|filter_map\(\s*\|\s*[A-Za-z_][A-Za-z0-9_]*\s*\|\s*\{[^}]*\.ok\(\)[^}]*\}\s*\)",
    re.DOTALL,
)
LET_DISCARD_RE = re.compile(
    r"let _\s*=\s*(conn|tx|stmt)\.(execute|execute_batch|query_row|query_map)",
    re.DOTALL,
)

FINDING_FILTER_MAP = (
    "review-patterns: filter_map(|x| x.ok()) row-read discard in migrations.rs body"
    " \u2014 collect::<Result<..>>()? instead"
)
FINDING_LET_DISCARD = (
    "review-patterns: discarded migration write/row-read (let _ = ...)"
    " \u2014 propagate with ? (v81 lesson)"
)
# A silenced DB Result outside migrations: `let _ =` on any call whose
# method name is a SQL op (execute/.../commit) — those only exist on
# rusqlite types, so a discarded call is a DB silence by definition (any
# receiver, incl. pool.get_write().unwrap()); on a db-verb helper
# (insert_/record_/link_/...); or on any call taking `conn`/`tx` as an arg
# (the class rule — AGENTS documents `conn`/`tx`/`stmt` handles, so `tx`-only
# args trip branch 3 too). Read-verb callees (get/fetch/...) are excluded.
# Multi-line rustfmt-wrapped writes are joined (cap 5) before matching. Test modules
# (`mod \w*tests?`, cfg(test) mod blocks) are skipped. Matching runs on
# discard_match_text(joined) — string contents blanked and /*...*/ removed —
# so a handle word inside a literal or comment never counts as an arg; the
# ROLLBACK guard runs on the discarded call's own SQL text instead
# (is_rollback_cleanup: a ROLLBACK word as a data arg to a non-SQL helper
# is not compensation, so the gate still fires there).
# Drops write/link
# failures with no log and no retry (kill-loot link lesson, PR #202).
# Emits, fs ops, and test cleanup are deliberately out of scope.
# Sanctioned shape (like the migration gate's EXISTS guards): ROLLBACK
# cleanup in an already-failing path — the real error is propagated
# either way, so only the compensation can fail silently.
DB_SILENCE_RE = re.compile(
    r"let\s+_\s*=\s*(?!.*\bROLLBACK\b)(?!.*\?\s*;?\s*$)"
    r"(?:"
    r".*\.\s*(?:execute|execute_batch|query_row|query_map|query|transaction|prepare|commit)\b"
    r"|(?:::)?(?:(?:crate|super|self|db|[a-z_][a-z0-9_]*)::)*"
    r"(?:link|insert|record|persist|upsert|import|delete|update|backfill|"
    r"reconcile|claim|attach|tag|add|set|tighten)"
    r"_[a-z0-9_]*\s*\("
    r"|\b(?:[a-z_][a-z0-9_]*::)*+"
    r"(?!(?:get|fetch|load|read|find|search|list|check|exists|count|lookup|validate)(?:_|\b))"
    r"[a-z_][a-z0-9_]*\s*\(.*\b(?:conn|tx)\b.*\)"
    r")"
)
MOD_TESTS_RE = re.compile(r"^\s*(?:pub\s+)?mod\s+\w*tests?\b")
FINDING_DB_SILENCE = (
    "review-patterns: silenced DB write/link ({path}:{lineno})"
    " \u2014 propagate with ? or log like the receipt side (PR #202 link lesson)"
)


# A discarded UPDATE with a same-table INSERT sibling in one function: the
# twin-claim hole (PR #202 full-review round) — `conn.execute("UPDATE ...")`
# `.ok()` fell through to a fallback INSERT of the same row on a broken
# connection. Best-effort `.ok()` writes with NO fallback (wisdom/roulette/
# currency accrual) stay silent, as does the fail-closed `if let Err`
# shape that reports and returns. INSERT-side `.is_ok()` guards are a
# different (boolean-flag) shape, out of scope here.
UPDATE_OK_TABLE_RE = re.compile(r'"UPDATE\s+([A-Za-z_][A-Za-z0-9_]*)', re.IGNORECASE)
FINDING_UPDATE_OK_FALLBACK = (
    "review-patterns: discarded UPDATE on {table} with same-table INSERT"
    " sibling ({path}:{lineno}) — fail closed (report + return) like the"
    " twin-claim fix, don't fall through to insert"
)
# A wholesale overwrite of the shared `source_details` JSON blob:
# `SET source_details = ?N` drops keys other writers rely on (the survey
# tagger dropped the `json_twin` provenance marker — PR #202 full-review
# round). Merge with `json_set(COALESCE(source_details,'{}'),...)` instead.
FINDING_BLOB_OVERWRITE = (
    "review-patterns: wholesale source_details overwrite ({path}:{lineno})"
    " — merge via json_set so other writers' keys survive"
)
# A machine-local absolute path in a Rust string literal: a committed test
# may never read a file by a path that only exists on the author's machine
# (the scratch repro that read the live Chat.log by its absolute game-dir
# path is the worked example). Drive roots, Unix home roots, and
# pasted-Explorer backslash paths with a known-root context flag — unless
# the user-or-root segment is synthetic by convention (`TestUser`, `Test`,
# `u`, `books`, `Games`, `...`). Bare `word:\x` shapes do NOT flag: fixture
# JSON unavoidably contains them (`Consumed:\n...`), identical at the value
# level to a real `C:\...` path. Escapes resolve before matching, so
# `Status:` + newline and JSON `\"` never read as drive roots. Raw lines
# (test modules included — scratch tests live there).
TEST_PATH_LITERAL_RE = re.compile(r'"(?:[^"\\]|\\.)*"')
TEST_PATH_DRIVE_RE = re.compile(r"[A-Za-z]:/")
TEST_PATH_HOME_RE = re.compile(r"/(?:Users|home)/")
TEST_PATH_BACKSLASH_CTX_RE = re.compile(
    r"[A-Za-z]:\\(?:Users|home|AppData|Program Files|ProgramData|Windows|Temp|tmp)"
)
TEST_PATH_ALLOW_FIRST = ("books", "Games", "...", "TestUser", "Test", "u")
TEST_PATH_ESCAPES = {
    "n": "\n",
    "t": "\t",
    "r": "\r",
    "0": "\0",
    "\\": "\\",
    '"': '"',
    "'": "'",
}
FINDING_TEST_PATH = (
    "review-patterns: machine-local absolute path {literal} ({path}:{lineno})"
    " — use a test_data fixture or a synthetic TestUser path"
)
# Frontend silence shapes (TS/Vue): console-only promise `.catch` handlers and
# console-only/empty `try/catch` blocks are found by a TypeScript compiler-API
# AST helper (scripts/check-review-patterns-ast.mjs). The AST anchors the real
# invoke() command inside function-type generic arguments (retiring the lazy
# generic-span regex failure, PR #509 delta low) and sees try/catch blocks
# (PR #509 adversarial low). Pre-existing graceful-degradation catches are
# allowlisted in the helper with categories and occurrence counts; new catches
# must surface the failure (banner/toast/error state).
FINDING_CONSOLE_ONLY_INVOKE_CATCH = (
    "review-patterns: console-only catch in {path}:{lineno}"
    " — surface the failure (banner/toast/error state) instead of logging only"
)
# Direct identity-field mutation outside settingsStore: identity changes
# must arrive via install* of a backend snapshot so revision monotonicity
# can order them (PR #509 adversarial F2). Comparisons (==/===/=>) excluded.
FINDING_IDENTITY_ASSIGNMENT = (
    "review-patterns: direct identity assignment in {path}:{lineno}"
    " — install backend snapshots via settingsStore.install* instead of"
    " mutating activeCharacterName/activeServerName"
)
IDENTITY_ASSIGN_RE = re.compile(r"\.(activeCharacterName|activeServerName)\s*=(?![=>])")
_AST_HELPER = Path(__file__).resolve().parent / "check-review-patterns-ast.mjs"


class _AstSilenceClient:
    """One persistent Node/TypeScript-AST process per gate run."""

    def __init__(self) -> None:
        self._proc: subprocess.Popen[str] | None = None

    def _start(self) -> subprocess.Popen[str]:
        node = shutil.which("node")
        if node is None:
            print(
                "review-patterns: node not found on PATH (AST silence gate needs"
                " Node + vendored typescript; run via mise)",
                file=sys.stderr,
            )
            raise SystemExit(2)
        if not _AST_HELPER.is_file():
            print(
                f"review-patterns: missing AST helper {_AST_HELPER}",
                file=sys.stderr,
            )
            raise SystemExit(2)
        try:
            self._proc = subprocess.Popen(
                [node, str(_AST_HELPER)],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                encoding="utf-8",
                cwd=_AST_HELPER.parent.parent,
            )
        except OSError as exc:
            print(
                f"review-patterns: failed to start AST helper: {exc}",
                file=sys.stderr,
            )
            raise SystemExit(2)
        return self._proc

    def findings(self, label: str, text: str) -> list[dict]:
        proc = self._proc if self._proc is not None else self._start()
        if proc.stdin is None or proc.stdout is None:
            print(
                "review-patterns: AST helper pipes unavailable",
                file=sys.stderr,
            )
            raise SystemExit(2)
        try:
            proc.stdin.write(json.dumps({"label": label, "text": text}) + "\n")
            proc.stdin.flush()
            line = proc.stdout.readline()
        except (BrokenPipeError, OSError) as exc:
            print(
                f"review-patterns: AST helper I/O failed for {label}: {exc}",
                file=sys.stderr,
            )
            raise SystemExit(2)
        if not line:
            stderr = ""
            if proc.stderr is not None:
                try:
                    stderr = proc.stderr.read()
                except OSError:
                    stderr = ""
            print(
                "review-patterns: AST helper exited before responding for"
                f" {label}: {stderr.strip()}",
                file=sys.stderr,
            )
            raise SystemExit(2)
        try:
            response = json.loads(line)
        except json.JSONDecodeError as exc:
            print(
                f"review-patterns: AST helper returned invalid JSON for {label}: {exc}",
                file=sys.stderr,
            )
            raise SystemExit(2)
        if "error" in response:
            print(
                f"review-patterns: AST helper failed for {label}: {response['error']}",
                file=sys.stderr,
            )
            raise SystemExit(2)
        return response["findings"]

    def close(self) -> None:
        proc, self._proc = self._proc, None
        if proc is None:
            return
        try:
            if proc.stdin is not None:
                proc.stdin.close()
            proc.wait(timeout=5)
        except (OSError, subprocess.TimeoutExpired):
            proc.kill()
            proc.wait()


_AST_CLIENT = _AstSilenceClient()
atexit.register(_AST_CLIENT.close)


def console_only_catch_findings(text: str, label: str) -> list[str]:
    findings: list[str] = []
    for item in _AST_CLIENT.findings(label, text):
        findings.append(
            FINDING_CONSOLE_ONLY_INVOKE_CATCH.format(path=label, lineno=item["line"])
        )
    return findings


def identity_assignment_findings(text: str, label: str) -> list[str]:
    return [
        FINDING_IDENTITY_ASSIGNMENT.format(
            path=label, lineno=text.count("\n", 0, m.start()) + 1
        )
        for m in IDENTITY_ASSIGN_RE.finditer(text)
    ]


def test_path_decoded(literal: str) -> str:
    """Value the Rust literal denotes, resolved for path detection."""
    body = literal[1:-1]
    out: list[str] = []
    i = 0
    while i < len(body):
        char = body[i]
        if char == "\\" and i + 1 < len(body):
            out.append(TEST_PATH_ESCAPES.get(body[i + 1], "\\" + body[i + 1]))
            i += 2
        else:
            out.append(char)
            i += 1
    return "".join(out)


def test_path_first_segment(path: str) -> str:
    """User-or-root segment of an absolute local path."""
    match = re.search(
        r"(?:[A-Za-z]:)?[/\\](?:Users|home)[/\\]([^/\\]+)|[A-Za-z]:[\\/]([^/\\]+)",
        path,
    )
    if not match:
        return ""
    return match.group(1) or match.group(2) or ""


def test_path_is_local(literal: str) -> bool:
    body = test_path_decoded(literal)
    if "://" in body:
        return False
    if not (
        TEST_PATH_DRIVE_RE.search(body)
        or TEST_PATH_HOME_RE.search(body)
        or TEST_PATH_BACKSLASH_CTX_RE.search(body)
    ):
        return False
    return test_path_first_segment(body) not in TEST_PATH_ALLOW_FIRST


def read_body(root: Path) -> str:
    path = root / "src-tauri" / "src" / "db" / "migrations.rs"
    # migrations.rs is CRLF: strip \r too or the ^...$ anchor never matches
    # and the gate scans the test module the awk excludes (latent until a
    # test-module shape trips a pattern — fixture at 4371 lives pre-anchor).
    lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
    out = []
    for line in lines:
        if re.match(r"^mod \w*tests?\b", line.rstrip("\r\n")):
            break
        out.append(line)
    return "".join(out)


def code_lines(path: Path) -> list[tuple[int, str]]:
    """(lineno, line) outside `mod tests` blocks (brace-depth tracked)."""
    out: list[tuple[int, str]] = []
    skip_depth = 0
    prev_sig = ""
    in_block = False
    raw_closer: str | None = None
    for i, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        blanked, in_block, raw_closer = _code_only(raw, in_block, raw_closer, False)
        opens, closes = blanked.count("{"), blanked.count("}")
        if skip_depth:
            skip_depth = max(0, skip_depth + opens - closes)
            continue
        stripped = raw.strip()
        is_test_mod = (
            MOD_TESTS_RE.match(raw) is not None
            or (
                re.match(r"^\s*(?:pub\s+)?mod\s+\w+\s*\{", raw) is not None
                and prev_sig == "#[cfg(test)]"
            )
            or (
                re.search(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]", raw) is not None
                and re.search(r"\bmod\b\s+\w+\s*\{", raw) is not None
            )
        )
        if is_test_mod:
            skip_depth = opens - closes
            if stripped:
                prev_sig = stripped
            continue
        if stripped:
            prev_sig = stripped
        out.append((i, raw))
    return out


FN_RE = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+[A-Za-z_][A-Za-z0-9_]*\s*\("
)


def split_statements(text: str) -> list[str]:
    """Split Rust text into `;`-terminated statements, ignoring `;` inside
    double-quoted strings (SQL text) and inside nested `()[]{}` groups
    (closure bodies like `|| { ...; ... }`, call args, `[x; N]` repeats).
    Callers pass a whole `fn` item, so the outer `{` puts body-level `;`
    at depth 1 — split there, suppress deeper."""
    out: list[str] = []
    cur: list[str] = []
    in_str = False
    esc = False
    depth = 0
    for ch in text:
        if in_str:
            cur.append(ch)
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
            continue
        if ch == '"':
            in_str = True
            cur.append(ch)
            continue
        if ch in "({[":
            depth += 1
        elif ch in ")}]":
            depth = max(0, depth - 1)
        if ch == ";" and depth <= 1:
            cur.append(ch)
            out.append("".join(cur))
            cur = []
            continue
        cur.append(ch)
    if "".join(cur).strip():
        out.append("".join(cur))
    return out


def first_stmt(text: str) -> str:
    """The first `;`-terminated statement of joined Rust text, ignoring `;`
    inside double-quoted strings (SQL text) and inside balanced `()[]{}` groups
    (closure bodies like `|| { ...; ... }`). The DB-silence continuation join
    must not consume past the first complete statement: a later ROLLBACK (or
    trailing `?`) belongs to the next statement, not this discard."""
    in_str = False
    esc = False
    depth = 0
    for idx, ch in enumerate(text):
        if in_str:
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
        elif ch == '"':
            in_str = True
        elif ch in "({[":
            depth += 1
        elif ch in ")}]":
            depth = max(0, depth - 1)
        elif ch == ";" and depth == 0:
            return text[: idx + 1]
    return text


def discard_match_text(joined: str) -> str:
    """joined with string contents blanked and /*...*/ comments removed —
    DB-silence shape matching runs on this (string-aware, like first_stmt),
    so handle words inside literals or comments never count as args."""
    return _BLOCK_COMMENT_RE.sub("", _STR_RE.sub('""', joined))


def execute_call_end(text: str, open_idx: int) -> int | None:
    """Index just past the `)` matching the `(` at open_idx, skipping
    double-quoted regions (SQL parens like MIN(rowid) must not count).
    Single quotes are NOT strings here: SQL literals never hold parens in
    this tree, and Rust lifetimes would misread as string starts."""
    depth = 0
    in_str = False
    esc = False
    i = open_idx
    while i < len(text):
        ch = text[i]
        if in_str:
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == '"':
                in_str = False
        elif ch == '"':
            in_str = True
        elif ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return None


def _strip_comments(text: str) -> str:
    """Blank `//`/`/*...*/` (string-aware, multi-line state threaded).

    Shared by `sql_text_of` (#281) and the update-ok matchers (B review on
    b07bf71e): matching runs on code + live string contents, never on
    comment prose — `//` inside a string (`"http://x"`) stays intact.
    Idempotent (blanked text strips to itself).
    """
    kept: list[str] = []
    in_block = False
    raw_closer: str | None = None
    for line in text.splitlines() or [text]:
        code, in_block, raw_closer = _code_only(line, in_block, raw_closer, True)
        kept.append(code)
    return "\n".join(kept)


def update_ok_tables(fn_text: str) -> list[str]:
    """Tables of UPDATE statements executed with a discarded `.ok()`."""
    # Comment prose never matches (B review on b07bf71e): a commented-out
    # twin or a trailing `// INSERT INTO t` must not implicate live code.
    fn_text = _strip_comments(fn_text)
    tables: list[str] = []
    for m in re.finditer(r"\.\s*execute\s*\(", fn_text):
        end = execute_call_end(fn_text, m.end() - 1)
        if end is None:
            continue
        if not re.match(r"\s*\.\s*ok\s*\(\s*\)", fn_text[end:]):
            continue
        sql = UPDATE_OK_TABLE_RE.search(fn_text[m.start() : end])
        if sql:
            tables.append(sql.group(1))
    return tables


def set_clause(stmt: str) -> str:
    """The SET assignment region of an UPDATE statement (SET..top-level WHERE
    or end): WHERE-predicate comparisons must not trip the overwrite rule."""
    depth = 0
    quote: str | None = None
    esc = False
    i, n = 0, len(stmt)
    start = -1
    while i < n:
        ch = stmt[i]
        if quote is not None:
            if esc:
                esc = False
            elif ch == "\\":
                esc = True
            elif ch == quote:
                if quote == "'" and i + 1 < n and stmt[i + 1] == "'":
                    i += 1
                else:
                    quote = None
            i += 1
            continue
        if ch in ("'", '"'):
            quote = ch
            i += 1
            continue
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth = max(0, depth - 1)
        elif depth == 0:
            if start < 0 and re.match(r"SET\b", stmt[i:], re.IGNORECASE):
                start = i + 3
            elif start >= 0 and re.match(r"WHERE\b", stmt[i:], re.IGNORECASE):
                return stmt[start:i]
        i += 1
    return stmt[start:] if start >= 0 else ""


SQL_STR_RE = re.compile(r'"((?:[^"\\]|\\.)*)"', re.DOTALL)


def sql_text_of(stmt: str) -> str:
    """Concatenated string-literal contents of a Rust statement (the SQL),
    with Rust backslash-newline continuations removed per language semantics.
    Keyword/column matching runs on this, never on Rust code — `SET`/`WHERE`
    live at SQL depth 0 here while the literals sat inside `execute(` parens."""
    # Commented-out SQL never yields literals — #281 (shared helper also
    # used by the update-ok matchers). `//` inside `"http://x"` intact.
    cleaned = _strip_comments(stmt)
    parts: list[str] = []
    for m in SQL_STR_RE.finditer(cleaned):
        content = m.group(1)
        content = re.sub(r"\\\r?\n[ \t]*", "", content)
        parts.append(content)
    return "\n".join(parts)


_ROLLBACK_SQL_RE = re.compile(r"\bROLLBACK\b")
_EXEC_METHOD_RE = re.compile(
    r"\.\s*(?:execute|execute_batch|query_row|query_map|query|transaction|prepare|commit)\b"
)


def is_rollback_cleanup(joined: str) -> bool:
    """Same-statement ROLLBACK compensation: the discarded call is itself an
    execute-family call whose SQL text says ROLLBACK (the sanctioned
    `let _ = conn.execute_batch("ROLLBACK")` in an already-failing path).
    A ROLLBACK word as a data arg to a non-SQL helper (`stash_backup(tx,
    "ROLLBACK")`) is not compensation — the gate fires there."""
    if _ROLLBACK_SQL_RE.search(sql_text_of(joined)) is None:
        return False
    return _EXEC_METHOD_RE.search(discard_match_text(joined)) is not None


def has_blob_overwrite(fn_text: str) -> bool:
    """An UPDATE statement assigning `source_details = ?N` in its SET clause
    instead of merging with `json_set` (WHERE-predicate comparisons are
    scoped out — SET-slice of the SQL text, not line-scoped)."""
    for stmt in split_statements(fn_text):
        sql = sql_text_of(stmt)
        if not re.search(r"\bUPDATE\b", sql, re.IGNORECASE):
            continue
        for m in re.finditer(
            r"\bsource_details\s*=\s*(\?\d*|json_set\s*\()", set_clause(sql)
        ):
            if m.group(1).startswith("?"):
                return True
    return False


def functions(cl: list[tuple[int, str]]) -> list[tuple[int, str]]:
    """(start lineno, joined body) per `fn` item, brace-depth segmented
    against the depth where the `fn` opened (methods live inside impl). The
    body must open before a close can end the item — a multiline signature
    has no brace on its first line, so emitting there would drop the body
    the rules need to see."""
    out: list[tuple[int, str]] = []
    depth = 0
    cur: list[str] | None = None
    start = 0
    base = 0
    opened = False
    in_block = False
    raw_closer: str | None = None
    for lineno, line in cl:
        blanked, in_block, raw_closer = _code_only(line, in_block, raw_closer, False)
        opens, closes = blanked.count("{"), blanked.count("}")
        if cur is None and FN_RE.match(blanked):
            cur = []
            start = lineno
            base = depth
            opened = False
        if cur is not None:
            cur.append(line)
        depth += opens - closes
        if depth > base:
            opened = True
        if cur is not None and opened and depth <= base:
            out.append((start, "\n".join(cur)))
            cur = None
    return out


def update_ok_findings(fn_text: str) -> list[str]:
    """Tables with a discarded UPDATE *and* a same-table INSERT sibling —
    the fall-through-to-duplicate shape (detection alone is not a finding:
    best-effort UPDATE-ok writes with no fallback stay silent)."""
    # Same comment-blindness as `update_ok_tables` (B review): the sibling
    # search runs on stripped text so a `// INSERT INTO t` tail cannot
    # implicate a live UPDATE-ok. (`update_ok_tables` strips again —
    # idempotent.)
    fn_text = _strip_comments(fn_text)
    out: list[str] = []
    for table in update_ok_tables(fn_text):
        if re.search(
            rf"\bINSERT\s+INTO\s+{re.escape(table)}\b", fn_text, re.IGNORECASE
        ):
            out.append(table)
    return out


def findings_for_tree(root: Path) -> list[str]:
    findings: list[str] = []
    src = root / "src-tauri" / "src"
    for path in sorted(src.rglob("*.rs")):
        cl = code_lines(path)
        # Comment-stripped view (strings preserved) threaded in file order
        # so `//` inside `"http://x"` stays and `/*...*/` multi-lines stay
        # hidden — #279/#281. `discard_match_text`/`sql_text_of` strip the
        # rest; paren joining stays naive (pre-existing).
        kept_lines: list[str] = []
        _ib = False
        _rc: str | None = None
        for _, _ln in cl:
            _kc, _ib, _rc = _code_only(_ln, _ib, _rc, True)
            kept_lines.append(_kc)
        i = 0
        n = len(cl)
        while i < n:
            lineno, line = cl[i]
            code = kept_lines[i]
            joined = code
            consumed = 1
            if "let _" in code and "=" in code:
                opens = code.count("(") - code.count(")")
                # rustfmt may wrap before the call's opening paren
                # (`let _ =` / `call(` on separate lines): join the
                # continuation in that case too.
                if opens <= 0 and code.rstrip().endswith("="):
                    opens = 1
                if opens > 0:
                    cur = code
                    while opens > 0 and consumed < 5 and i + consumed < n:
                        _nlineno, _nline = cl[i + consumed]
                        ncode = kept_lines[i + consumed]
                        cur = cur + " " + ncode
                        opens += ncode.count("(") - ncode.count(")")
                        consumed += 1
                        if opens <= 0 and first_stmt(cur) != cur:
                            break
                    joined = first_stmt(cur)
                else:
                    joined = first_stmt(code)
            stripped = discard_match_text(joined)
            if not is_rollback_cleanup(joined) and DB_SILENCE_RE.search(stripped):
                findings.append(
                    FINDING_DB_SILENCE.format(
                        path=path.relative_to(root), lineno=lineno
                    )
                )
            i += consumed
        for start, fn_text in functions(cl):
            for table in update_ok_findings(fn_text):
                findings.append(
                    FINDING_UPDATE_OK_FALLBACK.format(
                        table=table,
                        path=path.relative_to(root),
                        lineno=start,
                    )
                )
            if has_blob_overwrite(fn_text):
                findings.append(
                    FINDING_BLOB_OVERWRITE.format(
                        path=path.relative_to(root), lineno=start
                    )
                )
        # Machine-local paths: raw lines (test modules included — the
        # silence rules above skip `mod tests`, scratch tests live there).
        for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            for match in TEST_PATH_LITERAL_RE.finditer(line):
                if test_path_is_local(match.group(0)):
                    findings.append(
                        FINDING_TEST_PATH.format(
                            literal=match.group(0),
                            path=path.relative_to(root),
                            lineno=lineno,
                        )
                    )
    # Frontend silence shapes (TS/Vue): console-only invoke catches fire
    # everywhere; direct identity assignment is banned outside the store
    # that owns installs.
    fe_root = root / "src"
    if fe_root.is_dir():
        for path in sorted([*fe_root.rglob("*.ts"), *fe_root.rglob("*.vue")]):
            text = path.read_text(encoding="utf-8")
            rel = path.relative_to(root).as_posix()
            findings += console_only_catch_findings(text, rel)
            if rel != "src/stores/settingsStore.ts":
                findings += identity_assignment_findings(text, rel)
    return findings


def findings_for(body: str) -> list[str]:
    findings: list[str] = []
    try:
        m1 = FILTER_MAP_RE.search(body)
    except re.error:
        print("review-patterns: filter_map search failed", file=sys.stderr)
        sys.exit(2)
    else:
        if m1:
            findings.append(FINDING_FILTER_MAP)
    try:
        m2 = LET_DISCARD_RE.search(body)
    except re.error:
        print("review-patterns: let-discard search failed", file=sys.stderr)
        sys.exit(2)
    else:
        if m2:
            findings.append(FINDING_LET_DISCARD)
    return findings


_REVIEW_GATE_PATHS = (
    "src-tauri/src/**/*.rs",
    "src/**/*.ts",
    "src/**/*.vue",
    "scripts/check-review-patterns.py",
    "scripts/check-review-patterns-ast.mjs",
)
_YAML_KEY_RE = re.compile(r"^([A-Za-z0-9_.-]+):(?:\s*(.*))?$")


class _YamlUnsupportedSyntax(ValueError):
    """Workflow syntax outside the small YAML subset the parity checker reads."""


def _yaml_indent(line: str) -> int:
    return len(line) - len(line.lstrip(" "))


def _yaml_strip_comment(raw: str) -> str:
    """Strip an unquoted trailing YAML comment while preserving quoted `#`s.

    A `#` starts a comment only at line start or after whitespace; quoted
    scalars may contain literal `#` characters."""
    quote: str | None = None
    i = 0
    while i < len(raw):
        ch = raw[i]
        if quote == "'":
            if ch == "'":
                if i + 1 < len(raw) and raw[i + 1] == "'":
                    i += 2
                    continue
                quote = None
        elif quote == '"':
            if ch == "\\":
                i += 2
                continue
            if ch == '"':
                quote = None
        elif ch in "'\"":
            quote = ch
        elif ch == "#" and (i == 0 or raw[i - 1].isspace()):
            return raw[:i].rstrip()
        i += 1
    return raw.rstrip()


def _yaml_unquote(raw: str) -> str:
    value = _yaml_strip_comment(raw).strip()
    if len(value) >= 2 and value[0] == value[-1] and value[0] in "'\"":
        return value[1:-1]
    return value


def _brace_glob_unescaped_braces(pattern: str) -> list[tuple[int, str]]:
    """Positions of unescaped `{`/`}` in a path filter, rejecting dangling escapes."""
    out: list[tuple[int, str]] = []
    index = 0
    while index < len(pattern):
        char = pattern[index]
        if char == "\\":
            if index + 1 >= len(pattern):
                raise _YamlUnsupportedSyntax(
                    f"dangling escape in path filter {pattern!r}"
                )
            index += 2
            continue
        if char in "{}":
            out.append((index, char))
        index += 1
    return out


def _expand_brace_glob(pattern: str) -> set[str]:
    """Expand simple `{a,b}` path-filter alternatives; reject nested/unbalanced
    braces loudly instead of silently missing required review paths. Escaped
    characters are honored: `\\,` is a literal comma, not an alternative
    separator, so `{ts\\,vue}` fails closed instead of falsely covering `vue`."""
    braces = _brace_glob_unescaped_braces(pattern)
    start = next((index for index, char in braces if char == "{"), -1)
    if start == -1:
        if any(char == "}" for _, char in braces):
            raise _YamlUnsupportedSyntax(
                f"unbalanced closing brace in path filter {pattern!r}"
            )
        return {pattern}
    if any(index < start and char == "}" for index, char in braces):
        raise _YamlUnsupportedSyntax(
            f"unbalanced closing brace in path filter {pattern!r}"
        )
    depth = 0
    end = -1
    for index, char in braces:
        if index < start:
            continue
        if char == "{":
            depth += 1
        else:
            depth -= 1
            if depth == 0:
                end = index
                break
    if end == -1:
        raise _YamlUnsupportedSyntax(
            f"unbalanced opening brace in path filter {pattern!r}"
        )
    inner = pattern[start + 1 : end]
    if any(char in "{}" for _, char in _brace_glob_unescaped_braces(inner)):
        raise _YamlUnsupportedSyntax(f"nested braces in path filter {pattern!r}")
    alternatives: list[str] = []
    buf: list[str] = []
    index = 0
    while index < len(inner):
        char = inner[index]
        if char == "\\":
            buf.append(inner[index : index + 2])
            index += 2
            continue
        if char == ",":
            alternatives.append("".join(buf))
            buf = []
            index += 1
            continue
        buf.append(char)
        index += 1
    alternatives.append("".join(buf))
    if len(alternatives) < 2 or any(not alternative for alternative in alternatives):
        raise _YamlUnsupportedSyntax(
            f"brace expansion needs comma alternatives in path filter {pattern!r}"
        )
    expanded: set[str] = set()
    prefix = pattern[:start]
    suffix = pattern[end + 1 :]
    for alternative in alternatives:
        expanded |= _expand_brace_glob(prefix + alternative + suffix)
    return expanded


def _yaml_parse_flow_scalar(raw: str) -> object:
    value = raw.strip()
    if not value:
        raise _YamlUnsupportedSyntax("empty flow-style sequence item")
    if value.startswith("{"):
        raise _YamlUnsupportedSyntax("flow-style mappings are not supported")
    if value.startswith("["):
        return _yaml_parse_flow_sequence(value)
    return _yaml_unquote(value)


def _yaml_parse_flow_sequence(raw: str) -> list[object]:
    text = _yaml_strip_comment(raw).strip()
    if not text.startswith("["):
        raise _YamlUnsupportedSyntax("expected flow-style sequence")
    items: list[object] = []
    buf: list[str] = []
    quote: str | None = None
    square = 0
    curly = 0
    i = 1
    closed = False
    while i < len(text):
        ch = text[i]
        if quote == "'":
            buf.append(ch)
            if ch == "'":
                if i + 1 < len(text) and text[i + 1] == "'":
                    buf.append("'")
                    i += 2
                    continue
                quote = None
            i += 1
            continue
        if quote == '"':
            buf.append(ch)
            if ch == "\\" and i + 1 < len(text):
                buf.append(text[i + 1])
                i += 2
                continue
            if ch == '"':
                quote = None
            i += 1
            continue
        if ch in "'\"":
            quote = ch
            buf.append(ch)
            i += 1
            continue
        if ch == "[":
            square += 1
            buf.append(ch)
            i += 1
            continue
        if ch == "]":
            if square == 0:
                if curly != 0:
                    raise _YamlUnsupportedSyntax(
                        "unbalanced braces in flow-style sequence"
                    )
                item = "".join(buf).strip()
                if item:
                    items.append(_yaml_parse_flow_scalar(item))
                # An empty slot at `]` is valid for `[ ]` and a trailing comma
                # (`['a', 'b',]`); empty items between commas already raise in
                # the comma branch below.
                closed = True
                i += 1
                break
            square -= 1
            buf.append(ch)
            i += 1
            continue
        if ch == "{":
            curly += 1
            buf.append(ch)
            i += 1
            continue
        if ch == "}":
            if curly == 0:
                raise _YamlUnsupportedSyntax("unbalanced braces in flow-style sequence")
            curly -= 1
            buf.append(ch)
            i += 1
            continue
        if ch == "," and square == 0 and curly == 0:
            item = "".join(buf).strip()
            if not item:
                raise _YamlUnsupportedSyntax("empty flow-style sequence item")
            items.append(_yaml_parse_flow_scalar(item))
            buf = []
            i += 1
            continue
        buf.append(ch)
        i += 1
    if not closed:
        raise _YamlUnsupportedSyntax("unterminated flow-style sequence")
    if quote is not None or square != 0 or curly != 0:
        raise _YamlUnsupportedSyntax("unterminated flow-style sequence")
    if text[i:].strip():
        raise _YamlUnsupportedSyntax("trailing content after flow-style sequence")
    return items


def _yaml_dedent(block: list[str]) -> str:
    nonblank = [line for line in block if line.strip()]
    if not nonblank:
        return ""
    margin = min(_yaml_indent(line) for line in nonblank)
    return "\n".join(line[margin:] if line.strip() else "" for line in block)


def _yaml_ignored(line: str) -> bool:
    stripped = line.strip()
    return not stripped or stripped.startswith("#")


def _yaml_parse_block(
    lines: list[str], start: int, end: int, indent: int
) -> tuple[dict[str, object], int]:
    """Minimal indentation parser for the mapping subset lint.yml uses."""
    out: dict[str, object] = {}
    i = start
    while i < end:
        line = lines[i]
        if _yaml_ignored(line):
            i += 1
            continue
        current = _yaml_indent(line)
        if current < indent:
            break
        if current > indent:
            i += 1
            continue
        stripped = line.strip()
        if stripped.startswith("- "):
            break
        match = _YAML_KEY_RE.match(stripped)
        if match is None:
            i += 1
            continue
        key = match.group(1)
        rest = _yaml_strip_comment(match.group(2) or "").rstrip()
        if rest in ("|", "|-", "|+", ">", ">-", ">+"):
            j = i + 1
            while j < end:
                nxt = lines[j]
                if nxt.strip() and _yaml_indent(nxt) <= indent:
                    break
                j += 1
            out[key] = _yaml_dedent(lines[i + 1 : j])
            i = j
            continue
        if not rest:
            j = i + 1
            while j < end and _yaml_ignored(lines[j]):
                j += 1
            if j < end and _yaml_indent(lines[j]) > indent:
                child_indent = _yaml_indent(lines[j])
                if lines[j].strip().startswith("-"):
                    value, i = _yaml_parse_sequence(lines, j, end, child_indent)
                else:
                    value, i = _yaml_parse_block(lines, j, end, child_indent)
                out[key] = value
                continue
            out[key] = None
            i += 1
            continue
        if rest.startswith("["):
            out[key] = _yaml_parse_flow_sequence(rest)
            i += 1
            continue
        if rest.startswith("{"):
            if rest == "{}":
                out[key] = {}
                i += 1
                continue
            raise _YamlUnsupportedSyntax(
                f"flow-style mapping for {key!r} is not supported"
            )
        out[key] = _yaml_unquote(rest)
        i += 1
    return out, i


def _yaml_parse_sequence(
    lines: list[str], start: int, end: int, indent: int
) -> tuple[list[object], int]:
    out: list[object] = []
    i = start
    while i < end:
        line = lines[i]
        if _yaml_ignored(line):
            i += 1
            continue
        current = _yaml_indent(line)
        if current < indent:
            break
        if current > indent:
            i += 1
            continue
        stripped = line.strip()
        if stripped == "-" or not stripped.startswith("- "):
            break
        content = _yaml_strip_comment(stripped[2:]).strip()
        if content.startswith("["):
            out.append(_yaml_parse_flow_sequence(content))
            i += 1
            continue
        if content.startswith("{"):
            if content == "{}":
                out.append({})
                i += 1
                continue
            raise _YamlUnsupportedSyntax(
                "flow-style mapping sequence item is not supported"
            )
        if _YAML_KEY_RE.match(content):
            item_indent = indent + 2
            j = i + 1
            while j < end:
                if _yaml_ignored(lines[j]):
                    j += 1
                    continue
                if _yaml_indent(lines[j]) <= indent:
                    break
                j += 1
            virtual = [" " * item_indent + content] + lines[i + 1 : j]
            value, _ = _yaml_parse_block(virtual, 0, len(virtual), item_indent)
            out.append(value)
            i = j
            continue
        out.append(_yaml_unquote(content))
        i += 1
    return out, i


def _yaml_parse(text: str) -> dict[str, object]:
    lines = text.splitlines()
    start = 0
    while start < len(lines) and _yaml_ignored(lines[start]):
        start += 1
    if start >= len(lines):
        return {}
    root_indent = _yaml_indent(lines[start])
    value, _ = _yaml_parse_block(lines, start, len(lines), root_indent)
    return value


def _split_condition_top_level(expr: str, operator: str) -> list[str]:
    parts: list[str] = []
    buf: list[str] = []
    quote: str | None = None
    depth = 0
    i = 0
    while i < len(expr):
        ch = expr[i]
        if quote == "'":
            buf.append(ch)
            if ch == "'":
                if i + 1 < len(expr) and expr[i + 1] == "'":
                    buf.append("'")
                    i += 2
                    continue
                quote = None
            i += 1
            continue
        if quote == '"':
            buf.append(ch)
            if ch == "\\" and i + 1 < len(expr):
                buf.append(expr[i + 1])
                i += 2
                continue
            if ch == '"':
                quote = None
            i += 1
            continue
        if ch in "'\"":
            quote = ch
            buf.append(ch)
            i += 1
            continue
        if ch in "([":
            depth += 1
            buf.append(ch)
            i += 1
            continue
        if ch in ")]":
            if depth == 0:
                raise _YamlUnsupportedSyntax(
                    "unbalanced parentheses in workflow condition"
                )
            depth -= 1
            buf.append(ch)
            i += 1
            continue
        if depth == 0 and expr.startswith(operator, i):
            parts.append("".join(buf).strip())
            buf = []
            i += len(operator)
            continue
        buf.append(ch)
        i += 1
    if quote is not None or depth != 0:
        raise _YamlUnsupportedSyntax("unbalanced syntax in workflow condition")
    parts.append("".join(buf).strip())
    return parts


def _strip_wrapping_parens(branch: str) -> str:
    value = branch.strip()
    while value.startswith("(") and value.endswith(")"):
        depth = 0
        quote: str | None = None
        closes_at_end = False
        for index, ch in enumerate(value):
            if quote == "'":
                if ch == "'":
                    quote = None
            elif quote == '"':
                if ch == '"':
                    quote = None
            elif ch in "'\"":
                quote = ch
            elif ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
                if depth == 0:
                    closes_at_end = index == len(value) - 1
                    break
        if not closes_at_end:
            break
        value = value[1:-1].strip()
    return value


def _flatten_or_branches(expr: str) -> list[str]:
    """Top-level `||` branches with nested parenthesized OR groups flattened."""
    branches = _split_condition_top_level(_strip_wrapping_parens(expr), "||")
    if len(branches) == 1:
        return branches
    flattened: list[str] = []
    for branch in branches:
        flattened.extend(_flatten_or_branches(branch))
    return flattened


def _has_review_gate_condition(value: object) -> bool:
    """Require the review-true predicate as a standalone top-level `||` branch;
    a narrowed `&&` condition does not count as review coverage."""
    if not isinstance(value, str):
        return False
    expr = _yaml_strip_comment(value).strip()
    if expr.startswith("${{") and expr.endswith("}}"):
        expr = expr[3:-2].strip()
    branches = _flatten_or_branches(expr)
    predicates = {
        "needs.changes.outputs.review=='true'",
        'needs.changes.outputs.review=="true"',
    }
    return any(
        re.sub(r"\s+", "", _strip_wrapping_parens(branch)) in predicates
        for branch in branches
    )


def workflow_parity_findings(workflow_text: str) -> list[str]:
    try:
        return _workflow_parity_findings(workflow_text)
    except _YamlUnsupportedSyntax as exc:
        return [f"lint.yml: unsupported syntax: {exc}"]


def _workflow_parity_findings(workflow_text: str) -> list[str]:
    """Review-gate CI parity: lint.yml's paths-filter, outputs, npm ci
    install condition, review gate step and scope note must cover every
    scope the AST gate scans."""
    findings: list[str] = []
    workflow = _yaml_parse(workflow_text)
    jobs = workflow.get("jobs")
    if not isinstance(jobs, dict):
        return ["lint.yml: missing jobs mapping"]
    changes = jobs.get("changes")
    if not isinstance(changes, dict):
        findings.append("lint.yml: missing changes job")
    else:
        outputs = changes.get("outputs")
        review_output = outputs.get("review") if isinstance(outputs, dict) else None
        if (
            not isinstance(review_output, str)
            or "steps.filter.outputs.review" not in review_output
        ):
            findings.append("lint.yml: changes outputs missing review")
        steps = changes.get("steps")
        filter_step: dict[str, object] | None = None
        if isinstance(steps, list):
            for step in steps:
                if not isinstance(step, dict):
                    continue
                uses = step.get("uses")
                if step.get("id") == "filter" or (
                    isinstance(uses, str) and "dorny/paths-filter" in uses
                ):
                    filter_step = step
                    break
        if filter_step is None:
            findings.append("lint.yml: missing paths-filter step")
        else:
            with_block = filter_step.get("with")
            filters_text = (
                with_block.get("filters") if isinstance(with_block, dict) else None
            )
            if not isinstance(filters_text, str):
                findings.append("lint.yml: paths-filter missing filters block")
            else:
                filters = _yaml_parse(filters_text)
                review_paths = filters.get("review")
                if not isinstance(review_paths, list):
                    findings.append("lint.yml: paths-filter missing review scope")
                else:
                    normalized: set[str] = set()
                    for path in review_paths:
                        if not isinstance(path, str):
                            raise _YamlUnsupportedSyntax(
                                "non-string entry in review path filter"
                            )
                        normalized |= _expand_brace_glob(_yaml_unquote(path).strip())
                    for required in _REVIEW_GATE_PATHS:
                        if required not in normalized:
                            findings.append(
                                f"lint.yml: review filter missing {required}"
                            )
    frontend = jobs.get("frontend")
    if not isinstance(frontend, dict):
        findings.append("lint.yml: missing frontend job")
        return findings
    steps = frontend.get("steps")
    if not isinstance(steps, list):
        findings.append("lint.yml: frontend steps missing")
        return findings
    install_seen = False
    gate_seen = False
    note_seen = False
    for step in steps:
        if not isinstance(step, dict):
            continue
        run = step.get("run")
        name = step.get("name")
        if isinstance(run, str) and re.match(r"^\s*npm ci(?:\s|$)", run):
            install_seen = True
            if not _has_review_gate_condition(step.get("if")):
                findings.append("lint.yml: npm ci condition missing review scope")
        if isinstance(run, str) and "lint:review" in run:
            gate_seen = True
            if not _has_review_gate_condition(step.get("if")):
                findings.append(
                    "lint.yml: review-patterns gate missing review scope condition"
                )
        if isinstance(name, str) and "Review scope note" in name:
            note_seen = True
            env = step.get("env")
            env_values = (
                " ".join(str(value) for value in env.values())
                if isinstance(env, dict)
                else ""
            )
            if "needs.changes.outputs.review" not in env_values:
                findings.append(
                    "lint.yml: review scope note missing review scope wiring"
                )
    if not install_seen:
        findings.append("lint.yml: frontend npm ci step missing")
    if not gate_seen:
        findings.append("lint.yml: frontend review-patterns gate step missing")
    if not note_seen:
        findings.append("lint.yml: frontend review scope note missing")
    return findings


def self_test() -> int:
    """Adversarial fixtures for the function-scope rules (the twin-claim +
    tagger lessons — gates ship with their own probes, version-sync precedent)."""
    failures = 0

    def check(name: str, cond: bool) -> None:
        nonlocal failures
        print(("PASS " if cond else "FAIL ") + name)
        if not cond:
            failures += 1

    pos_update_ok = """
fn claim_receipt(conn: &Connection) {
    let exact = conn.query_row("SELECT 1", [], |r| r.get::<_, i64>(0)).is_ok();
    if !exact {
        conn.execute(
            "UPDATE item_transactions SET from_name = ?1 WHERE rowid = (SELECT MIN(rowid) FROM t)",
            params![name],
        )
        .ok();
    }
    conn.execute(
        "INSERT INTO item_transactions (a) VALUES (?1)",
        params![a],
    )
    .is_ok();
}
"""
    neg_update_ok_alone = """
fn accrue(conn: &Connection) {
    conn.execute(
        "UPDATE currency_estimate SET delta_since = delta_since + ?1 WHERE id = 1",
        params![d],
    )
    .ok();
}
"""
    neg_update_fail_closed = """
fn claim_fixed(conn: &Connection) {
    if let Err(e) = conn.execute(
        "UPDATE item_transactions SET from_name = ?1 WHERE rowid = 3",
        params![name],
    ) {
        eprintln!("{e}");
        return;
    }
    conn.execute("INSERT INTO item_transactions (a) VALUES (1)", []).is_ok();
}
"""
    check(
        "update-ok+insert fires",
        update_ok_findings(pos_update_ok) == ["item_transactions"],
    )
    check(
        "update-ok detected",
        update_ok_tables(neg_update_ok_alone) == ["currency_estimate"],
    )
    check("update-ok alone silent", update_ok_findings(neg_update_ok_alone) == [])
    check("fail-closed update silent", update_ok_findings(neg_update_fail_closed) == [])

    pos_blob = """
fn tag(conn: &Connection) {
    tx.execute(
        "UPDATE item_transactions SET source_kind = 'x', source_details = ?1 WHERE rowid = 2",
        params![blob],
    ).unwrap();
}
"""
    neg_blob_merge = """
fn tag_fixed(conn: &Connection) {
    tx.execute(
        "UPDATE item_transactions SET source_details = json_set(COALESCE(source_details, '{}'), '$.k', ?1) WHERE rowid = 2",
        params![v],
    ).unwrap();
}
"""
    neg_blob_select = """
fn read_it(conn: &Connection) {
    conn.query_row("SELECT a FROM t WHERE source_details = ?1", params![v], |r| r.get(0)).unwrap();
}
"""
    neg_blob_where = """
fn tag_where(conn: &Connection) {
    tx.execute(
        "UPDATE item_transactions SET source_kind = ?1 WHERE source_details = ?2",
        params![kind, blob],
    ).unwrap();
}
"""
    multi_sig = """
fn claim_receipt(
    conn: &Connection,
    item: &str,
) -> bool {
    conn.execute("UPDATE t SET a = 1", []).ok();
    conn.execute("INSERT INTO t (a) VALUES (1)", []).is_ok()
}
"""
    check("bare blob overwrite fires", has_blob_overwrite(pos_blob))
    check("json_set merge silent", not has_blob_overwrite(neg_blob_merge))
    check("select filter silent", not has_blob_overwrite(neg_blob_select))
    check("where predicate silent", not has_blob_overwrite(neg_blob_where))

    fns = functions([(i + 1, ln) for i, ln in enumerate(pos_update_ok.splitlines())])
    check("fn segmentation finds claim", len(fns) == 1 and fns[0][0] == 2)
    fns_multi = functions([(i + 1, ln) for i, ln in enumerate(multi_sig.splitlines())])
    check(
        "multiline signature keeps body",
        len(fns_multi) == 1
        and "INSERT INTO t" in fns_multi[0][1]
        and update_ok_findings(fns_multi[0][1]) == ["t"],
    )
    check(
        "lifetime pair keeps braces",
        code_braces("impl<'a, 'b> Foo<'a, 'b> {") == (1, 0),
    )
    check(
        "lifetime plus close-char keeps opens",
        code_braces("fn f(x: &'a str) { if c == '}' {") == (2, 0),
    )
    check(
        "lifetime plus open-char keeps opens",
        code_braces("fn f(x: &'a str, c: char) { if c == '{' {") == (2, 0),
    )
    check("open-char ignored", code_braces("if c == '{' {") == (1, 0))
    check("close-char ignored", code_braces("if c == '}' {") == (1, 0))
    check("escaped char ignored", code_braces("let c = '\\n'; {") == (1, 0))
    check(
        "string-position prefix-brace stripped first",
        code_braces("    let q = \"SELECT 'prefix {'\"; {") == (1, 0),
    )
    check(
        "continuation string tail stripped",
        code_braces("        let sql = \"LIKE 'prefix {}%' \\") == (0, 0),
    )
    check(
        "unbalanced brace in continuation stays hidden",
        code_braces('        let sql = "SELECT { \\') == (0, 0),
    )
    check(
        "trailing-backslash tail stripped",
        code_braces('    let s = "tail { brace \\') == (0, 0),
    )
    check(
        "escaped-quote span preserved to end of line",
        code_braces('    let s = "a \\" { b') == (0, 0),
    )
    import time as _time

    _evil = '"' + "\\" * 30 + "{"
    _t0 = _time.monotonic()
    _evil_res = code_braces(_evil)
    _evil_dt = _time.monotonic() - _t0
    check("pathological quote-backslash returns instantly", _evil_dt < 1.0)
    check("pathological tail still stripped", _evil_res == (0, 0))
    check(
        "unicode escape char ignored",
        code_braces("let c = '\\u{1F600}'; {") == (1, 0),
    )
    check(
        "nested-call tx arg fires",
        DB_SILENCE_RE.search("let _ = stash_backup(tx, build_rows());") is not None,
    )
    check(
        "rollback past first statement no longer suppresses",
        DB_SILENCE_RE.search(
            first_stmt(
                "let _ = stash_backup( tx, build_rows() );"
                ' conn.execute("ROLLBACK", [])?;'
            )
        )
        is not None,
    )
    check(
        "trailing ? propagation stays silent",
        DB_SILENCE_RE.search("let _ = stash_backup(tx)?;") is None,
    )
    check(
        "top-level string arg still fires",
        DB_SILENCE_RE.search(discard_match_text('let _ = stash_backup(tx, "label");'))
        is not None,
    )
    check(
        "trailing block comment keeps ? silent",
        DB_SILENCE_RE.search(discard_match_text("let _ = stash_backup(tx)?; /* ok */"))
        is None,
    )
    # Block-comment braces (2026-11-23 probe: code_braces counted `}`/`{`
    # inside /*...*/, so `/* } */` closed the fn early and truncated the
    # body the update-ok/blob rules needed to see).
    check(
        "block-comment close-brace ignored",
        code_braces("/* } */ {") == (1, 0),
    )
    check(
        "block-comment open-brace ignored",
        code_braces("let x = 1; /* { */") == (0, 0),
    )
    check(
        "block-comment close does not end fn early",
        functions([(1, "fn foo() {"), (2, "/* } */"), (3, "}")])
        == [(1, "fn foo() {\n/* } */\n}")],
    )
    # String-contained ROLLBACK (2026-11-23 probe: the raw-joined guard
    # suppressed `stash_backup(tx, "ROLLBACK")` though no compensation
    # exists; the sanctioned `execute_batch("ROLLBACK")` cleanup stays silent).
    check(
        "rollback string arg is not compensation",
        not is_rollback_cleanup('let _ = stash_backup(tx, "ROLLBACK");')
        and DB_SILENCE_RE.search(
            discard_match_text('let _ = stash_backup(tx, "ROLLBACK");')
        )
        is not None,
    )
    check(
        "own-SQL rollback stays sanctioned",
        is_rollback_cleanup('let _ = conn.execute_batch("ROLLBACK");'),
    )
    # A1 mutant-killing (pre-fix FAIL 2026-11-23 probe: single-level unwrap
    # kept tx at the top arg level only — `f(g(tx))`, `f(g(h(tx)))` both
    # silent pre-fix, fire post-fix; `f(g(h(x)))` silent both).
    check(
        "A1 mutant-killing: depth-1 tx fires",
        DB_SILENCE_RE.search(discard_match_text("let _ = f(g(tx));")) is not None,
    )
    check(
        "A1 mutant-killing: depth-2 tx fires",
        DB_SILENCE_RE.search(discard_match_text("let _ = f(g(h(tx)));")) is not None,
    )
    check(
        "A1 mutant-killing: depth-2 without handle stays silent",
        DB_SILENCE_RE.search(discard_match_text("let _ = f(g(h(x)));")) is None,
    )
    check(
        "A1 mutant-killing: read-verb outer stays silent at depth",
        DB_SILENCE_RE.search(discard_match_text("let _ = get_data(wrap(tx));")) is None,
    )
    _deep = "let _ = f(" * 50 + "tx" + ")" * 50 + ";"
    _t1 = _time.monotonic()
    _deep_hit = DB_SILENCE_RE.search(discard_match_text(_deep)) is not None
    _deep_dt = _time.monotonic() - _t1
    check("A1 mutant-killing: depth-50 tx fires", _deep_hit)
    check("A1 mutant-killing: depth-50 returns instantly", _deep_dt < 1.0)
    # A3 mutant-killing (pre-fix FAIL 2026-11-23 probe: first_stmt cut at the
    # closure-internal `;` → `let _ = foo(|| { bar();` missed tx downstream;
    # split_statements fragmented the closure into 4 pieces).
    _closure = "let _ = foo(|| { bar(); baz(tx) });"
    check(
        "A3 mutant-killing: closure semicolon does not truncate",
        first_stmt(_closure + ' conn.execute("ROLLBACK", [])?;') == _closure,
    )
    check(
        "A3 mutant-killing: closure tx fires end to end",
        DB_SILENCE_RE.search(discard_match_text(first_stmt(_closure))) is not None,
    )
    _split = split_statements("fn f(){ foo(|| { bar(); }); baz(); }")
    check(
        "A3 mutant-killing: split keeps closure together",
        len(_split) == 3 and "bar();" in _split[0] and "baz();" in _split[1],
    )
    _many = "fn f(){ foo(|| { " + "bar(); " * 200 + "}); baz(); }"
    _t2 = _time.monotonic()
    _many_split = split_statements(_many)
    _many_dt = _time.monotonic() - _t2
    check("A3 mutant-killing: many-closure semis stay grouped", len(_many_split) == 3)
    check("A3 mutant-killing: many-closure split returns instantly", _many_dt < 1.0)
    # 279 mutant-killing (pre-fix FAIL 2026-11-24 probe: per-line `code_braces`
    # counted braces inside multi-line `/*...*/`, so `}` in the comment
    # closed the fn early and `{` swallowed the next fn — live UPDATE after
    # the comment invisible pre-fix).
    _ml_close = [
        (1, "fn foo() {"),
        (2, "/* start"),
        (3, "} still in comment"),
        (4, "*/"),
        (
            5,
            '    tx.execute("UPDATE t SET source_details = ?1 WHERE x=1", []).unwrap();',
        ),
        (6, "}"),
    ]
    _ml_fns = functions(_ml_close)
    check(
        "279 mutant-killing: close in multi-line comment does not end fn",
        len(_ml_fns) == 1 and has_blob_overwrite(_ml_fns[0][1]),
    )
    _ml_open = [
        (1, "fn foo() {"),
        (2, "/* start"),
        (3, " { still comment"),
        (4, "*/"),
        (5, "}"),
        (6, "fn bar() {"),
        (
            7,
            '    tx.execute("UPDATE t SET source_details = ?1 WHERE x=1", []).unwrap();',
        ),
        (8, "}"),
    ]
    _ml_fns2 = functions(_ml_open)
    check(
        "279 mutant-killing: open in multi-line comment does not swallow next fn",
        len(_ml_fns2) == 2 and has_blob_overwrite(_ml_fns2[1][1]),
    )
    check(
        "279 http preserved: // inside string is not a comment",
        functions([(1, "fn foo() {"), (2, '    let u = "http://x";'), (3, "}")])
        == [(1, 'fn foo() {\n    let u = "http://x";\n}')],
    )
    # 281 mutant-killing (pre-fix FAIL 2026-11-24 probe: `sql_text_of`
    # extracted literals from commented-out SQL, so a commented
    # `source_details = ?1` tripped `has_blob_overwrite`).
    check(
        "281 mutant-killing: block-commented SQL silent",
        not has_blob_overwrite(
            'fn foo() {\n/* tx.execute("UPDATE t SET source_details = ?1 WHERE x=1", []) */\n}'
        ),
    )
    check(
        "281 mutant-killing: line-commented SQL silent",
        not has_blob_overwrite(
            'fn foo() {\n// tx.execute("UPDATE t SET source_details = ?1 WHERE x=1", [])\n}'
        ),
    )
    check(
        "281 preservation: live SQL still fires",
        has_blob_overwrite(
            'fn foo() {\n tx.execute("UPDATE t SET source_details = ?1 WHERE x=1", []).unwrap();\n}'
        ),
    )
    # P2 mutant-killing (B review on b07bf71e: `functions()` preserves raw
    # bodies incl. `//` tails, but update-ok matching ran on raw text — a
    # commented-out twin or a trailing `// INSERT INTO t` fired
    # UPDATE_OK_FALLBACK where pre-patch stayed silent).
    check(
        "P2 mutant-killing: commented-out twin silent",
        update_ok_findings(
            'fn foo() {\n// conn.execute("UPDATE t SET a = 1 WHERE x=1", []).ok();\n// conn.execute("INSERT INTO t (a) VALUES (1)", []);\n}'
        )
        == [],
    )
    check(
        "P2 mutant-killing: trailing comment INSERT does not implicate live UPDATE-ok",
        update_ok_findings(
            'fn foo() {\n    conn.execute("UPDATE t SET a = 1 WHERE x=1", []).ok(); // INSERT INTO t\n}'
        )
        == [],
    )
    check(
        "P2 mutant-killing: block-commented twin silent",
        update_ok_findings(
            'fn foo() {\n/* conn.execute("UPDATE t SET a = 1 WHERE x=1", []).ok();\nconn.execute("INSERT INTO t (a) VALUES (1)", []); */\n}'
        )
        == [],
    )
    check(
        "P2 preservation: live twin still fires",
        update_ok_findings(
            'fn foo() {\n    conn.execute("UPDATE t SET a = 1 WHERE x=1", []).ok();\n    conn.execute("INSERT INTO t (a) VALUES (1)", []);\n}'
        )
        == ["t"],
    )
    # Raw-string braces (Sim-C concession on b07bf71e/8bf2a25c: the
    # `_code_only` port handles `br#` spans but had zero pins in this file
    # — doc-orphans B1/T1 pin the other lexer. Pre-fix FAIL shown against
    # the b07bf71e^ per-line shape (no raw opener/closer threading): the
    # closer-line `}` closed the fn early and the bare-quote tail swallowed
    # the trailing `{` — old `functions()` truncated at line 4, closer line
    # read (0, 1), bare-quote line read (0, 0).
    _ml_raw = [
        (1, "fn foo() {"),
        (2, '    let s = br#"{'),
        (3, "    } { still raw"),
        (4, '    }"#;'),
        (5, "}"),
    ]
    _ml_raw_fns = functions(_ml_raw)
    check(
        "raw-string mutant-killing: multi-line br# braces do not move depth",
        len(_ml_raw_fns) == 1
        and _ml_raw_fns[0][1] == "\n".join(line for _, line in _ml_raw),
    )
    _rc_blanked, _rc_ib, _rc_rc = _code_only('    }"#;', False, '"#', False)
    check(
        "raw-string mutant-killing: closer threading hides leading brace",
        (_rc_blanked, _rc_ib, _rc_rc) == (";", False, None),
    )
    check(
        "raw-string mutant-killing: single-line br# bare quote keeps trailing brace",
        code_braces('    let s = br#"a"b"#; {') == (1, 0),
    )

    for literal in [
        '"C:/Users/TestUser/AppData/Reports/x.json"',
        '"C:/Users/Test/ChatLogs/Chat-26-03-06.log"',
        '"com.example.glogger|/home/u/.local/share/glogger"',
        '"C:/books/SkillReport_1.txt"',
        '"C:/Games/Reports/Character_Alice.json"',
        '"Saved report to C:/.../Reports/Character_Foo.json"',
        '"Teleportation Status:\\n\\nPrimary Bind Location: Serbule"',
        '"{\\"Title\\":\\"Skill Info\\"}"',
        '"https://cdn.projectgorgon.com/v1/data/x.json"',
    ]:
        check(f"synthetic path silent: {literal[:40]}", not test_path_is_local(literal))
    for literal in [
        '"C:/Users/cprivitere/AppData/LocalLow/Elder Game/Project Gorgon/ChatLogs/Chat-26-11-19.log"',
        '"D:/data/glogger.db"',
        '"C:\\\\Users\\\\cprivitere\\\\glogger.db"',
        '"/Users/cprivitere/Library/Logs/x.log"',
        '"/home/dev/.local/share/glogger.db"',
    ]:
        check(f"machine path fires: {literal[:40]}", test_path_is_local(literal))
    # Tree-scope probe: the real entry point on synthetic trees, never the
    # repo. Red on a decided source_details overwrite, green on its fix.
    red_body = (
        "fn tag(conn: &Connection) {\n"
        "    tx.execute(\n"
        '        "UPDATE item_transactions SET source_details = ?1 WHERE rowid = 2",\n'
        "        params![blob],\n"
        "    ).unwrap();\n"
        "}\n"
    )
    clean_body = (
        "fn tag(conn: &Connection) {\n"
        "    tx.execute(\n"
        '        "UPDATE item_transactions SET source_details = '
        "json_set(COALESCE(source_details, '{}'), '$.k', ?1) WHERE rowid = 2\",\n"
        "        params![v],\n"
        "    ).unwrap();\n"
        "}\n"
    )
    with (
        tempfile.TemporaryDirectory() as red_dir,
        tempfile.TemporaryDirectory() as clean_dir,
    ):
        for root, body in ((Path(red_dir), red_body), (Path(clean_dir), clean_body)):
            source = root / "src-tauri" / "src" / "db"
            source.mkdir(parents=True)
            (source / "migrations.rs").write_text(body, encoding="utf-8")
        red_hits = findings_for_tree(Path(red_dir))
        clean_hits = findings_for_tree(Path(clean_dir))
    check(
        "tree probe fires on source_details overwrite",
        len(red_hits) == 1 and "migrations.rs:1" in red_hits[0],
    )
    check("tree probe silent on clean sibling", clean_hits == [])
    # Frontend silence shapes: pure-function probes + tree probe.
    check(
        "console-only invoke catch fires",
        console_only_catch_findings(
            'await invoke("x").catch((e) => console.error("x", e));', "t.ts"
        )
        != [],
    )
    check(
        "bannered invoke catch silent",
        console_only_catch_findings(
            'await invoke("x").catch((e) => { saveError.value = String(e); });',
            "t.ts",
        )
        == [],
    )
    check(
        "updateViewPrefs receiver catch silent",
        console_only_catch_findings(
            "settingsStore.updateViewPrefs(k, v).catch((e) => console.error(e));",
            "t.ts",
        )
        == [],
    )
    check(
        "empty invoke catch fires",
        console_only_catch_findings('void invoke("x").catch(() => {});', "t.ts") != [],
    )
    check(
        "log_startup catch silent",
        console_only_catch_findings(
            'invoke("log_startup", { message }).catch(() => {});', "t.ts"
        )
        == [],
    )
    check(
        "if-prefixed invoke catch fires",
        console_only_catch_findings(
            'if (charName && serverName) { invoke("x").catch((e) => console.error(e)); }',
            "t.ts",
        )
        != [],
    )
    check(
        "chained log_startup does not exempt real invoke",
        console_only_catch_findings(
            'invoke("x").then(() => invoke("log_startup", {})).catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "banner method with trailing then fires",
        console_only_catch_findings(
            'settingsStore.updateViewPrefs("k", v).then(() => realWork()).catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "arrow-in-generic receiver silent",
        console_only_catch_findings(
            'settingsStore.updateViewPrefs<{f: (x: string) => void; g: number}>("k", {}).catch((e) => console.error(e));',
            "t.ts",
        )
        == [],
    )
    check(
        "enclosing invoke disqualifies banner exemption",
        console_only_catch_findings(
            'invoke("x").then(() => settingsStore.updateViewPrefs("k", v)).catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "enclosing store-method then disqualifies banner exemption",
        console_only_catch_findings(
            'store.load().then(() => settingsStore.updateViewPrefs("k", v)).catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "enclosing store-method then disqualifies resolve exemption",
        console_only_catch_findings(
            "store.load().then(() => gameData.resolveItem(ref)).catch((e) => console.error(e));",
            "t.ts",
        )
        != [],
    )
    check(
        "semicolon-generic enclosing invoke disqualifies banner exemption",
        console_only_catch_findings(
            'invoke<{a: string; b: number}>("x").then(() => settingsStore.updateViewPrefs("k", v)).catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "semicolon-generic enclosing invoke disqualifies resolve exemption",
        console_only_catch_findings(
            'invoke<{a: string; b: number}>("x").then(() => gameData.resolveItem(ref)).catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "semicolon-generic anchored invoke catch fires",
        console_only_catch_findings(
            'invoke<{a: string; b: number}>("x").catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "banner updater containing then silent",
        console_only_catch_findings(
            'settingsStore.updateViewPrefs("k", (s) => { p.then(() => {}); return s; }).catch((e) => console.error(e));',
            "t.ts",
        )
        == [],
    )
    check(
        "enclosing invoke disqualifies resolve exemption",
        console_only_catch_findings(
            'invoke("x").then(() => gameData.resolveItem(ref)).catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "resolveItem enrichment chain silent",
        console_only_catch_findings(
            "gameData.resolveItem(ref).then((i) => use(i)).catch((e) => console.error(e));",
            "t.ts",
        )
        == [],
    )
    check(
        "else-braced invoke catch fires",
        console_only_catch_findings(
            'if (a) { b(); } else { invoke("x").catch((e) => console.error(e)); }',
            "t.ts",
        )
        != [],
    )
    check(
        "classic-for invoke catch fires",
        console_only_catch_findings(
            'for (let i = 0; i < 3; i++) { invoke("x").catch((e) => console.error(e)); }',
            "t.ts",
        )
        != [],
    )
    check(
        "plain-assignment invoke catch fires",
        console_only_catch_findings(
            'p = invoke("x").catch((e) => console.error(e));', "t.ts"
        )
        != [],
    )
    check(
        "log_startup with chained then fires",
        console_only_catch_findings(
            'invoke("log_startup", {}).then(() => realWork()).catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "else-if prefixed invoke catch fires",
        console_only_catch_findings(
            'if (a) { b(); } else if (c) { invoke("x").catch((e) => console.error(e)); }',
            "t.ts",
        )
        != [],
    )
    check(
        "cache-reset-only invoke catch fires",
        console_only_catch_findings(
            'invoke("x").catch((e) => { console.error(e); skillsLoadPromise = null; });',
            "t.ts",
        )
        != [],
    )
    check(
        "reloadFromBackend console-only catch fires",
        console_only_catch_findings(
            "await settingsStore.reloadFromBackend().catch((e) => console.warn(e));",
            "t.ts",
        )
        != [],
    )
    check(
        "reloadFromBackend abort-pattern silent",
        console_only_catch_findings(
            "const ok = await settingsStore.reloadFromBackend().then(() => true, (e) => { console.warn(e); return false; });",
            "t.ts",
        )
        == [],
    )
    check(
        "generic invoke then-chain catch fires",
        console_only_catch_findings(
            'invoke<number>("x").then((n) => { val = n; }).catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "store-method receiver catch silent",
        console_only_catch_findings(
            "await settingsStore.updateViewPrefs(k, v).catch((e) => console.error(e));",
            "t.ts",
        )
        == [],
    )
    check(
        "generic-literal updateViewPrefs receiver silent",
        console_only_catch_findings(
            'settingsStore.updateViewPrefs<{ a: string; b: number }>("k", {}).catch((e) => console.error(e));',
            "t.ts",
        )
        == [],
    )
    check(
        "store-method console-only catch fires",
        console_only_catch_findings(
            'store.getAbilitiesForSkill("x").catch((e) => console.warn(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "resolveItem enrichment catch silent",
        console_only_catch_findings(
            "gameData.resolveItem(ref).catch(() => {});", "t.ts"
        )
        == [],
    )
    check(
        "variable receiver catch fires",
        console_only_catch_findings(
            'const p = invoke("x");\np.catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "identity assignment fires",
        identity_assignment_findings("s.settings.activeCharacterName = n;", "t.ts")
        != [],
    )
    check(
        "identity comparison silent",
        identity_assignment_findings(
            "if (s.settings.activeCharacterName === n) {}", "t.ts"
        )
        == [],
    )
    check(
        "identity arrow param silent",
        identity_assignment_findings(
            "const f = (activeCharacterName) => activeCharacterName;", "t.ts"
        )
        == [],
    )
    with (
        tempfile.TemporaryDirectory() as red_dir,
        tempfile.TemporaryDirectory() as clean_dir,
    ):
        for root, body in (
            (
                Path(red_dir),
                (
                    "settingsStore.settings.activeCharacterName = name;\n"
                    'await invoke("x").catch((e) => console.error(e));\n'
                ),
            ),
            (
                Path(clean_dir),
                'await invoke("x").catch((e) => { saveError.value = String(e); });\n',
            ),
        ):
            fe_source = root / "src" / "stores"
            fe_source.mkdir(parents=True)
            (fe_source / "gameStateStore.ts").write_text(body, encoding="utf-8")
        fe_red_hits = findings_for_tree(Path(red_dir))
        fe_clean_hits = findings_for_tree(Path(clean_dir))
    check(
        "tree probe fires on identity assignment + console-only invoke catch",
        len(fe_red_hits) == 2,
    )
    check("tree probe silent on bannered catch sibling", fe_clean_hits == [])
    # Retired silence-gate failure modes (#509 delta low + adversarial low):
    # the old lazy-generic regex captured a literal inside a function-type
    # generic as the command, and try/catch console-only blocks were invisible.
    check(
        "lazy-generic anchor fires on real invoke command",
        console_only_catch_findings(
            'invoke<{ f: () => ("log_startup") }>("x").catch((e) => console.error(e));',
            "t.ts",
        )
        != [],
    )
    check(
        "lazy-generic anchor keeps real log_startup silent",
        console_only_catch_findings(
            'invoke<{ f: () => ("log_startup") }>("log_startup").catch(() => {});',
            "t.ts",
        )
        == [],
    )
    check(
        "console-only try/catch fires",
        console_only_catch_findings(
            'async function save() { try { await invoke("save"); } catch (e) { console.error(e); } }',
            "t.ts",
        )
        != [],
    )
    check(
        "surfaced try/catch silent",
        console_only_catch_findings(
            'async function save() { try { await invoke("save"); } catch (e) { saveError.value = String(e); } }',
            "t.ts",
        )
        == [],
    )
    check(
        "empty try/catch fires",
        console_only_catch_findings(
            'async function save() { try { await invoke("save"); } catch { } }',
            "t.ts",
        )
        != [],
    )
    check(
        "Vue script try/catch console-only fires",
        console_only_catch_findings(
            "<template><div><!-- try { } catch { } --></div></template>\n"
            '<script setup lang="ts">\n'
            'async function save() { try { await invoke("save"); } catch (e) { console.error(e); } }\n'
            "</script>\n",
            "src/SilenceProbe.vue",
        )
        != [],
    )
    check(
        "Vue plain script block fires",
        console_only_catch_findings(
            '<script lang="ts">\n'
            'async function save() { try { await invoke("save"); } catch (e) { console.error(e); } }\n'
            "</script>\n",
            "src/SilenceProbe.vue",
        )
        != [],
    )
    for label, end_tag in (
        ("Vue script whitespace/case end tag fires", "</SCRIPT >"),
        ("Vue script attribute end tag fires", '</script foo="bar">'),
    ):
        check(
            label,
            console_only_catch_findings(
                "<template><div><!-- try { } catch { } --></div></template>\n"
                '<script setup lang="ts">\n'
                'async function save() { try { await invoke("save"); } catch (e) { console.error(e); } }\n'
                f"{end_tag}\n",
                "src/SilenceProbe.vue",
            )
            != [],
        )
    check(
        "Vue script string end-tag lookalike does not truncate mask",
        console_only_catch_findings(
            '<script setup lang="ts">\n'
            'const end = "</script-x>";\n'
            'const dotted = "</script.foo>";\n'
            'async function save() { try { await invoke("save"); } catch (e) { console.error(e); } }\n'
            "</script>\n",
            "src/SilenceProbe.vue",
        )
        != [],
    )
    check(
        "Vue template comment script lookalike does not mask real block",
        console_only_catch_findings(
            "<template><!-- example <script> --><div /></template>\n"
            '<script setup lang="ts">\n'
            'async function save() { try { await invoke("save"); } catch (e) { console.error(e); } }\n'
            "</script>\n",
            "src/SilenceProbe.vue",
        )
        != [],
    )
    check(
        "Vue template fake script block produces no finding",
        console_only_catch_findings(
            "<template><pre><script>try {} catch {}</script></pre></template>\n"
            '<script setup lang="ts">\n'
            "const x = 1;\n"
            "</script>\n",
            "src/SilenceProbe.vue",
        )
        == [],
    )
    check(
        "allowlisted catch silent",
        console_only_catch_findings(
            "function checkForUpdate() { try { check(); } catch { } }",
            "src/stores/updateStore.ts",
        )
        == [],
    )
    check(
        "new catch in allowlisted file still fires",
        console_only_catch_findings(
            'function newSave() { try { save(); } catch (e) { console.error("Save failed:", e); } }',
            "src/stores/updateStore.ts",
        )
        != [],
    )
    check(
        "early-return try/catch fires",
        console_only_catch_findings(
            'async function save() { try { await invoke("save"); } catch (e) { console.error(e); return; } }',
            "t.ts",
        )
        != [],
    )
    check(
        "early-return promise catch fires",
        console_only_catch_findings(
            'invoke("x").catch((e) => { console.error(e); return; });',
            "t.ts",
        )
        != [],
    )
    check(
        "throwing try/catch silent",
        console_only_catch_findings(
            'async function save() { try { await invoke("save"); } catch (e) { throw e; } }',
            "t.ts",
        )
        == [],
    )
    check(
        "return console call try/catch fires",
        console_only_catch_findings(
            'async function save() { try { await invoke("save"); } catch (e) { return console.error(e); } }',
            "t.ts",
        )
        != [],
    )
    check(
        "return console call promise catch fires",
        console_only_catch_findings(
            'invoke("x").catch((e) => { return console.error(e); });',
            "t.ts",
        )
        != [],
    )
    check(
        "return undefined catch fires",
        console_only_catch_findings(
            'async function save() { try { await invoke("save"); } catch (e) { return undefined; } }',
            "t.ts",
        )
        != [],
    )
    check(
        "return void 0 promise catch fires",
        console_only_catch_findings(
            'invoke("x").catch((e) => { return void 0; });',
            "t.ts",
        )
        != [],
    )
    check(
        "return value catch silent",
        console_only_catch_findings(
            'async function save() { try { await invoke("save"); } catch (e) { return saveError.value; } }',
            "t.ts",
        )
        == [],
    )
    check(
        "try/catch console + log_startup fires",
        console_only_catch_findings(
            'async function resolveProject() { try { await store.run(); } catch (e) { console.error("[crafting] Project resolve failed:", e); invoke("log_startup", { message: String(e) }).catch(() => {}); } }',
            "t.ts",
        )
        != [],
    )
    check(
        "try/catch only log_startup fires",
        console_only_catch_findings(
            'async function logFailure() { try { run(); } catch (e) { invoke("log_startup", { message: String(e) }).catch(() => {}); } }',
            "t.ts",
        )
        != [],
    )
    check(
        "ProjectsTab resolveProject log_startup catch fires after legacy allowlist removal",
        console_only_catch_findings(
            '<script setup lang="ts">\n'
            'async function resolveProject() { try { await store.run(); } catch (e) { console.error("[crafting] Project resolve failed:", e); invoke("log_startup", { message: String(e) }).catch(() => {}); } }\n'
            "</script>\n",
            "src/components/Crafting/ProjectsTab.vue",
        )
        != [],
    )
    check(
        "new log_startup catch in ProjectsTab fires",
        console_only_catch_findings(
            '<script setup lang="ts">\n'
            'async function otherCraftAction() { try { await store.run(); } catch (e) { console.error("[crafting] Project resolve failed:", e); invoke("log_startup", { message: String(e) }).catch(() => {}); } }\n'
            "</script>\n",
            "src/components/Crafting/ProjectsTab.vue",
        )
        != [],
    )
    check(
        "log_startup wrapper try/catch fires",
        console_only_catch_findings(
            'function log(message: string) { invoke("log_startup", { message }); }\n'
            "async function logFailure() { try { run(); } catch (e) { log(String(e)); } }\n",
            "src/stores/probeStore.ts",
        )
        != [],
    )
    check(
        "arrow log_startup wrapper try/catch fires",
        console_only_catch_findings(
            'const log = (message: string) => invoke("log_startup", { message });\n'
            "async function logFailure() { try { run(); } catch (e) { log(String(e)); } }\n",
            "src/stores/probeStore.ts",
        )
        != [],
    )
    check(
        "void log_startup try/catch fires",
        console_only_catch_findings(
            'async function logFailure() { try { run(); } catch (e) { void invoke("log_startup", { message: String(e) }); } }',
            "t.ts",
        )
        != [],
    )
    check(
        "void log wrapper catch fires",
        console_only_catch_findings(
            'function log(message: string) { invoke("log_startup", { message }); }\n'
            "async function logFailure() { try { run(); } catch (e) { void log(String(e)); } }\n",
            "src/stores/probeStore.ts",
        )
        != [],
    )
    check(
        "unrelated log() call not treated as diagnostic",
        console_only_catch_findings(
            "function log(message: string) { saveError.value = message; }\n"
            "async function logFailure() { try { run(); } catch (e) { log(String(e)); } }\n",
            "t.ts",
        )
        == [],
    )
    check(
        "startupStore existing logging catches allowlisted silent",
        console_only_catch_findings(
            'function log(message: string) { invoke("log_startup", { message }); }\n'
            'function startBackfills() { invoke("run_startup_backfills").catch((e) => { console.warn("Startup backfills failed to start:", e); log(`Startup backfills failed to start: ${e}`); }); }\n'
            'async function initialize() { try { await listen("startup-detail", noop); } catch (e) { console.error("Failed to register startup listeners:", e); log(`Startup listener registration failed: ${e}`); } }\n'
            "async function runStartupTasksBody() { void run().catch((e) => log(`Auto-watch init failed: ${String(e)}`)); }\n",
            "src/stores/startupStore.ts",
        )
        == [],
    )
    check(
        "new startupStore logging catch fires",
        console_only_catch_findings(
            'function log(message: string) { invoke("log_startup", { message }); }\n'
            "async function newStartupAction() { try { await run(); } catch (e) { log(String(e)); } }\n",
            "src/stores/startupStore.ts",
        )
        != [],
    )
    check(
        "direct console handler fires",
        console_only_catch_findings('await invoke("x").catch(console.error);', "t.ts")
        != [],
    )
    check(
        "direct console handler warning fires",
        console_only_catch_findings(
            'store.getAbilitiesForSkill("x").catch(console.warn);', "t.ts"
        )
        != [],
    )
    check(
        "direct console handler on exempt receiver silent",
        console_only_catch_findings(
            'settingsStore.updateViewPrefs("k", v).catch(console.error);',
            "t.ts",
        )
        == [],
    )
    check(
        "legacy early-return catch fires after allowlist removal",
        console_only_catch_findings(
            '<script setup lang="ts">\n'
            'async function onSkillChange() { try { await store.updatePreset({}); } catch (e) { console.error("[buildPlanner] Skill change save failed:", e); return; } }\n'
            "</script>\n",
            "src/components/Character/BuildPlanner/AbilityBarSummary.vue",
        )
        != [],
    )
    check(
        "new early-return catch in allowlisted file fires",
        console_only_catch_findings(
            '<script setup lang="ts">\n'
            'async function otherAction() { try { await store.updatePreset({}); } catch (e) { console.error("[buildPlanner] Skill change save failed:", e); return; } }\n'
            "</script>\n",
            "src/components/Character/BuildPlanner/AbilityBarSummary.vue",
        )
        != [],
    )
    with (
        tempfile.TemporaryDirectory() as red_dir,
        tempfile.TemporaryDirectory() as green_dir,
    ):
        red_text = (
            'invoke<{ f: () => ("log_startup") }>("x").catch((e) => console.error(e));\n'
            'invoke("y").catch(console.error);\n'
            'async function save() { try { await invoke("save"); } catch (e) { console.error(e); return; } }\n'
        )
        green_text = (
            'invoke<{ f: () => ("log_startup") }>("log_startup").catch(() => {});\n'
            'invoke("y").catch((e) => { saveError.value = String(e); });\n'
            'async function save() { try { await invoke("save"); } catch (e) { saveError.value = String(e); } }\n'
        )
        for root, body in (
            (Path(red_dir), red_text),
            (Path(green_dir), green_text),
        ):
            fe_source = root / "src"
            fe_source.mkdir(parents=True)
            (fe_source / "silenceProbe.ts").write_text(body, encoding="utf-8")
        red_hits = findings_for_tree(Path(red_dir))
        green_hits = findings_for_tree(Path(green_dir))
    check(
        "tree probe fires on lazy-generic + direct console + early-return try/catch consoles",
        len(red_hits) == 3,
    )
    check("tree probe silent on retired-mode green sibling", green_hits == [])
    workflow_path = (
        Path(__file__).resolve().parent.parent / ".github" / "workflows" / "lint.yml"
    )
    live_workflow = workflow_path.read_text(encoding="utf-8")
    live_parity = workflow_parity_findings(live_workflow)
    check("workflow parity: live lint.yml covers review gate", live_parity == [])
    for finding in live_parity:
        print(f"  parity finding: {finding}")
    synthetic_workflow = (
        "name: Synthetic\n"
        "on:\n"
        "  pull_request:\n"
        "jobs:\n"
        "  frontend:\n"
        "    needs: [changes]\n"
        "    steps:\n"
        "      - name: Install frontend dependencies\n"
        "        run: npm ci\n"
        "        if: github.event_name == 'push' || needs.changes.outputs.review == 'true'\n"
        "      - name: Review-patterns gate\n"
        "        if: needs.changes.outputs.review == 'true'\n"
        "        run: mise run lint:review\n"
        "      - name: Review scope note\n"
        "        if: always()\n"
        "        env:\n"
        "          REVIEW_SCOPE: ${{ needs.changes.outputs.review }}\n"
        "        run: echo review\n"
        "  changes:\n"
        "    steps:\n"
        "      - name: Path filter\n"
        "        uses: dorny/paths-filter@0000000000000000000000000000000000000000\n"
        "        with:\n"
        "          filters: |\n"
        "            other:\n"
        "              - 'src/**'\n"
        "            review:\n"
        "              - 'scripts/check-review-patterns-ast.mjs'\n"
        "              - 'scripts/check-review-patterns.py'\n"
        "              - 'src/**/*.vue'\n"
        "              - 'src/**/*.ts'\n"
        "              - 'src-tauri/src/**/*.rs'\n"
        "    outputs:\n"
        "      other: ${{ steps.filter.outputs.other }}\n"
        "      review: ${{ steps.filter.outputs.review }}\n"
    )
    check(
        "workflow parity: synthetic reordered workflow passes",
        workflow_parity_findings(synthetic_workflow) == [],
    )
    check(
        "workflow parity: whitespace-tolerant condition",
        workflow_parity_findings(
            synthetic_workflow.replace(
                "needs.changes.outputs.review == 'true'",
                "needs.changes.outputs.review=='true'",
            )
        )
        == [],
    )
    check(
        "workflow parity mutant-killing: missing review filter path fails",
        workflow_parity_findings(
            synthetic_workflow.replace("              - 'src/**/*.vue'\n", "")
        )
        != [],
    )
    check(
        "workflow parity mutant-killing: npm ci missing review scope fails",
        workflow_parity_findings(
            synthetic_workflow.replace(
                "        if: github.event_name == 'push' || needs.changes.outputs.review == 'true'\n",
                "        if: github.event_name == 'push'\n",
            )
        )
        != [],
    )
    check(
        "workflow parity mutant-killing: missing review output fails",
        workflow_parity_findings(
            synthetic_workflow.replace(
                "      review: ${{ steps.filter.outputs.review }}\n", ""
            )
        )
        != [],
    )
    check(
        "workflow parity mutant-killing: gate step missing review scope fails",
        workflow_parity_findings(
            synthetic_workflow.replace(
                "      - name: Review-patterns gate\n"
                "        if: needs.changes.outputs.review == 'true'\n",
                "      - name: Review-patterns gate\n"
                "        if: github.event_name == 'push'\n",
            )
        )
        != [],
    )
    check(
        "workflow parity mutant-killing: scope note missing review wiring fails",
        workflow_parity_findings(
            synthetic_workflow.replace(
                "          REVIEW_SCOPE: ${{ needs.changes.outputs.review }}\n",
                "          REVIEW_SCOPE: none\n",
            )
        )
        != [],
    )
    check(
        "workflow parity: trailing YAML comments stripped before predicate/path parsing",
        workflow_parity_findings(
            synthetic_workflow.replace(
                "              - 'src/**/*.vue'\n",
                "              - 'src/**/*.vue' # required review scope\n",
            ).replace(
                "        if: needs.changes.outputs.review == 'true'\n",
                "        if: needs.changes.outputs.review == 'true' # review gate\n",
            )
        )
        == [],
    )
    check(
        "yaml unquote strips unquoted trailing comment but preserves quoted #",
        _yaml_unquote("'src/**/*.vue' # review scope") == "src/**/*.vue"
        and _yaml_unquote("'a # b'") == "a # b",
    )
    check(
        "workflow parity mutant-killing: narrowed && review condition rejected",
        workflow_parity_findings(
            synthetic_workflow.replace(
                "        if: github.event_name == 'push' || needs.changes.outputs.review == 'true'\n",
                "        if: github.event_name == 'push' && needs.changes.outputs.review == 'true'\n",
            )
        )
        != [],
    )
    check(
        "workflow parity mutant-killing: gate step narrowed && review condition rejected",
        workflow_parity_findings(
            synthetic_workflow.replace(
                "        if: needs.changes.outputs.review == 'true'\n",
                "        if: github.event_name == 'pull_request' && needs.changes.outputs.review == 'true'\n",
            )
        )
        != [],
    )
    flow_review_filters = (
        "            review: ['scripts/check-review-patterns-ast.mjs', "
        "'scripts/check-review-patterns.py', 'src/**/*.vue', 'src/**/*.ts', "
        "'src-tauri/src/**/*.rs'] # review scope\n"
    )
    check(
        "workflow parity: flow-style review sequence passes",
        workflow_parity_findings(
            synthetic_workflow.replace(
                "            review:\n"
                "              - 'scripts/check-review-patterns-ast.mjs'\n"
                "              - 'scripts/check-review-patterns.py'\n"
                "              - 'src/**/*.vue'\n"
                "              - 'src/**/*.ts'\n"
                "              - 'src-tauri/src/**/*.rs'\n",
                flow_review_filters,
            )
        )
        == [],
    )
    check(
        "workflow parity: wrapping parens around OR condition accepted",
        _has_review_gate_condition(
            "${{ (github.event_name == 'push' || needs.changes.outputs.review == 'true') }}"
        ),
    )
    check(
        "workflow parity: nested parenthesized OR groups accepted",
        _has_review_gate_condition(
            "(github.event_name == 'push' || needs.changes.outputs.review == 'true') || github.event_name == 'runall'"
        )
        and _has_review_gate_condition(
            "github.event_name == 'runall' || (needs.changes.outputs.review == 'true' || github.event_name == 'push')"
        ),
    )
    check(
        "workflow parity: narrowed nested parenthesized && groups rejected",
        not _has_review_gate_condition(
            "(github.event_name == 'push' && needs.changes.outputs.review == 'true') || github.event_name == 'runall'"
        )
        and not _has_review_gate_condition(
            "github.event_name == 'push' && (needs.changes.outputs.review == 'true' || github.event_name == 'runall')"
        ),
    )
    check(
        "yaml flow sequence allows trailing comma and empty sequence",
        _yaml_parse_flow_sequence("['a', 'b',]") == ["a", "b"]
        and _yaml_parse_flow_sequence("[ ]") == []
        and _yaml_parse_flow_sequence("[]") == [],
    )
    try:
        _yaml_parse_flow_sequence("['a',, 'b']")
        flow_empty_between_rejected = False
    except _YamlUnsupportedSyntax:
        flow_empty_between_rejected = True
    check(
        "yaml flow sequence rejects empty item between commas",
        flow_empty_between_rejected,
    )
    check(
        "workflow parity: brace-expanded review glob expands to required paths",
        workflow_parity_findings(
            synthetic_workflow.replace(
                "              - 'src/**/*.vue'\n              - 'src/**/*.ts'\n",
                "              - 'src/**/*.{ts,vue}'\n",
            )
        )
        == [],
    )
    unsupported_brace = workflow_parity_findings(
        synthetic_workflow.replace(
            "              - 'src/**/*.vue'\n",
            "              - 'src/**/*.{vue'\n",
        )
    )
    check(
        "workflow parity: unsupported brace glob reports clear syntax error",
        any("unsupported syntax" in finding for finding in unsupported_brace),
    )
    escaped_comma_rejected = False
    try:
        escaped_comma_expanded = _expand_brace_glob(r"src/**/*.{ts\,vue}")
    except _YamlUnsupportedSyntax:
        escaped_comma_rejected = True
    else:
        escaped_comma_rejected = "src/**/*.vue" not in escaped_comma_expanded
    check(
        "workflow parity: escaped comma in brace glob does not cover vue",
        escaped_comma_rejected,
    )
    check(
        "workflow parity: escaped braces stay literal in brace glob",
        _expand_brace_glob(r"src/\{ts,vue\}") == {r"src/\{ts,vue\}"},
    )
    unsupported_flow = workflow_parity_findings(
        synthetic_workflow.replace(
            "            other:\n",
            "            other: {a: b}\n",
        )
    )
    check(
        "workflow parity: unsupported flow mapping reports clear syntax error",
        any("unsupported syntax" in finding for finding in unsupported_flow),
    )
    malformed_stderr = io.StringIO()
    try:
        with contextlib.redirect_stderr(malformed_stderr):
            console_only_catch_findings(
                '<script setup lang="ts">\nconst x = 1;\n',
                "src/Malformed.vue",
            )
    except SystemExit as exc:
        malformed_failed_closed = (
            exc.code == 2 and "AST helper failed" in malformed_stderr.getvalue()
        )
    else:
        malformed_failed_closed = False
    check("malformed Vue SFC fails closed", malformed_failed_closed)
    return 1 if failures else 0


def main() -> int:
    root = Path(__file__).resolve().parent.parent
    try:
        body = read_body(root)
    except OSError:
        print("review-patterns: failed to read migrations.rs body", file=sys.stderr)
        return 2
    findings = findings_for(body)
    findings += findings_for_tree(root)
    for finding in findings:
        print(finding)
    return 1 if findings else 0


if __name__ == "__main__":
    if "--self-test" in sys.argv:
        sys.exit(self_test())
    sys.exit(main())
