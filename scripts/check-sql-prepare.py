#!/usr/bin/env python3
"""Gate: every static SQL statement in app code must prepare against the
migrated schema (catches stale table/column names and syntax errors in paths
no test executes — the doc-orphan gate's counterpart for SQL drift).

Builds the schema by replaying DDL (CREATE TABLE/INDEX/TRIGGER, ALTER TABLE,
DROP TABLE/INDEX) from migrations.rs in dispatcher order (run_migrations call
order extracted from comment/string-masked text — duplicates, a return before
a dispatch, or a governing if stricter than `current_version < N` fail closed;
non-versioned helpers spliced at their call sites),
string-literal DML statement (SELECT/WITH/UPDATE/INSERT/DELETE/REPLACE) from
src .rs files except migrations.rs (its DML is version-sensitive). Dynamic SQL
(format! placeholders) and extension table-valued functions (rarray) are
skipped, never guessed. DDL replay failures exit 2 (fail closed — a broken
schema build is theater, not a pass).
"""

from __future__ import annotations

import re
import sqlite3
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "src-tauri" / "src"

# Table-valued functions from extensions (CLI-only), not stdlib sqlite3.
EXTENSION_TVFS = ("rarray",)
# format! placeholders look like {name} / {?} / {:x} and never contain a
# double-quote; '{"k":…}' object literals always do. '{}' (empty braces)
# is handled by the lookbehind below, not this regex.
FORMAT_PH_RE = re.compile(r"\{[^{}'\"]+\}")
DML_RE = re.compile(r"^\s*(SELECT|WITH|VALUES|UPDATE|INSERT|DELETE|REPLACE|EXPLAIN)\b")
DDL_RE = re.compile(
    r"^\s*(CREATE\s+(?:UNIQUE\s+|VIRTUAL\s+|TEMP(?:ORARY)?\s+)?"
    r"(?:TABLE|INDEX|TRIGGER)|ALTER\s+TABLE|DROP\s+(?:TABLE|INDEX))\b"
)

ESCAPES = {"n": "\n", "r": "\r", "t": "\t", "\\": "\\", '"': '"', "0": "\0"}


_RAW_OPEN_RE = re.compile(r"(?:br|cr|r)(#+)?\"")
_CHAR_LIT_RE = re.compile(r"'(?:[^'\\]|\\.)'")


def lex_strings(text: str) -> list[tuple[int, str]]:
    """(offset, content) for every string literal, skipping // and /* */
    comments (nested) in a single left-to-right pass — regex lexing cascades
    on quotes inside comments, so comments and strings resolve together.
    Raw strings keep verbatim content; \"...\" strings are escape-unescaped."""
    out: list[tuple[int, str]] = []
    i, n = 0, len(text)
    while i < n:
        if text.startswith("//", i):
            end = text.find("\n", i)
            i = n if end == -1 else end
            continue
        if text.startswith("/*", i):
            depth = 1
            i += 2
            while i < n and depth > 0:
                if text.startswith("/*", i):
                    depth += 1
                    i += 2
                elif text.startswith("*/", i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
            continue
        m = _RAW_OPEN_RE.match(text, i)
        if m and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            hashes = m.group(1) or ""
            closer = '"' + "#" * len(hashes)
            start = m.end()
            end = text.find(closer, start)
            if end == -1:
                break
            out.append((start, text[start:end]))
            i = end + len(closer)
            continue
        if text[i] == '"':
            cur: list[str] = []
            start = i + 1
            i += 1
            while i < n:
                ch = text[i]
                if ch == "\\" and i + 1 < n and text[i + 1] in ESCAPES:
                    cur.append(ESCAPES[text[i + 1]])
                    i += 2
                    continue
                if ch == "\\" and i + 1 < n and text[i + 1] in ("\n", "\r"):
                    # Rust string continuation: backslash-newline strips the
                    # break and all leading whitespace of the next line.
                    i += 1
                    if text[i] == "\r" and i + 1 < n and text[i + 1] == "\n":
                        i += 1
                    i += 1
                    while i < n and text[i] in (" ", "\t"):
                        i += 1
                    continue
                if ch == '"':
                    break
                cur.append(ch)
                i += 1
            out.append((start, "".join(cur)))
            i += 1
            continue
        m = _CHAR_LIT_RE.match(text, i)
        if m:
            i = m.end()
            continue
        i += 1
    return out


def mask_non_code(text: str) -> str:
    """text with string-literal contents and comments blanked to spaces
    (newlines and offsets preserved), for scanning code-only patterns
    (helper calls) without matching inside literals or comments. Literal
    spans come from lex_strings (which resolves strings/comments together);
    comments are blanked afterwards on the literal-masked text, where
    quote characters inside comments can no longer start a phantom
    literal."""
    chars = list(text)
    n = len(text)
    for off, content in lex_strings(text):
        # off is the content start. Raw strings keep verbatim content, so
        # the span ends at off+len(content); escaped strings scan to the
        # closing quote (a backslash skips the next char).
        is_raw = False
        j = off - 1
        if j >= 0 and text[j] == '"':
            k = j - 1
            while k >= 0 and text[k] == "#":
                k -= 1
            if k >= 0 and text[k] == "r":
                # br#/cr# prefixes: the 'r' may carry a b/c prefix. Mirror
                # lex_strings' identifier boundary so an identifier ending
                # in r (e.g. a raw identifier before a plain string) is not
                # misread as a raw-string opener.
                start = k - 1 if k >= 1 and text[k - 1] in "bc" else k
                is_raw = start == 0 or not (
                    text[start - 1].isalnum() or text[start - 1] == "_"
                )
        if is_raw:
            end = off + len(content)
        else:
            end = off
            while end < n:
                if text[end] == "\\" and end + 1 < n:
                    end += 2
                    continue
                if text[end] == '"':
                    break
                end += 1
        # Also blank the opening quote (off-1): a leftover quote breaks
        # downstream scans (extern "C" fn on masked text).
        start = off - 1 if off > 0 and text[off - 1] == '"' else off
        for pos in range(start, min(end + 1, n)):
            if chars[pos] != "\n":
                chars[pos] = " "
    i = 0
    while i < n:
        if chars[i] == "/" and i + 1 < n and chars[i + 1] == "/":
            while i < n and chars[i] != "\n":
                chars[i] = " "
                i += 1
        elif chars[i] == "/" and i + 1 < n and chars[i + 1] == "*":
            depth = 1
            chars[i] = chars[i + 1] = " "
            i += 2
            while i < n and depth > 0:
                if chars[i] == "/" and i + 1 < n and chars[i + 1] == "*":
                    depth += 1
                    chars[i] = chars[i + 1] = " "
                    i += 2
                elif chars[i] == "*" and i + 1 < n and chars[i + 1] == "/":
                    depth -= 1
                    chars[i] = chars[i + 1] = " "
                    i += 2
                else:
                    if chars[i] != "\n":
                        chars[i] = " "
                    i += 1
        else:
            i += 1
    return "".join(chars)


def literals(text: str) -> list[tuple[int, str]]:
    """(1-based lineno, unescaped string content) for every string literal."""
    return [
        (text.count("\n", 0, off) + 1, content) for off, content in lex_strings(text)
    ]


def split_statements(sql: str) -> list[str]:
    """Split on `;` outside quoted regions, `--` line comments, and
    `/* */` block comments (SQLite comments do not nest)."""
    out: list[str] = []
    cur: list[str] = []
    quote: str | None = None
    i = 0
    while i < len(sql):
        ch = sql[i]
        if quote is not None:
            cur.append(ch)
            if ch == "\\" and i + 1 < len(sql):
                cur.append(sql[i + 1])
                i += 1
            elif ch == quote:
                if i + 1 < len(sql) and sql[i + 1] == quote:
                    cur.append(quote)  # '' escape
                    i += 1
                else:
                    quote = None
        elif ch in ("'", '"'):
            quote = ch
            cur.append(ch)
        elif ch == "-" and i + 1 < len(sql) and sql[i + 1] == "-":
            end = sql.find("\n", i)
            cur.append(sql[i:] if end == -1 else sql[i:end])
            i = len(sql) if end == -1 else end
            continue
        elif ch == "/" and i + 1 < len(sql) and sql[i + 1] == "*":
            end = sql.find("*/", i + 2)
            stop = len(sql) if end == -1 else end + 2
            cur.append(sql[i:stop])
            i = stop
            continue
        elif ch == ";":
            cur.append(ch)
            if "".join(cur).strip().strip(";").strip():
                out.append("".join(cur))
            cur = []
        else:
            cur.append(ch)
        i += 1
    if "".join(cur).strip().strip(";").strip():
        out.append("".join(cur))
    return out


# Angle-bracket body (turbofish args, generic params): bracket groups
# nest two levels, brace groups one, and char literals are lexed, so
# ';' inside [[u8; 3]], { 1 + 2 }, or a ';' char generic survives;
# other chars stop before a '>' that opens the following paren group,
# so nested generics (Vec<Vec<()>>) and chained calls survive without
# swallowing the next call, and plain Fn(&Connection) bounds lex whole.
_GENERIC_BODY = (
    r"(?:\[(?:[^\]]|\[[^\]]*\]|\[(?:[^\]]|\[[^\]]*\])*\])*\]"
    r"|\{(?:[^{}']|'(?:[^'\\]|\\.)'|\{[^{}]*\})*\}"
    r"|'(?:[^'\\]|\\.)'"
    r"|(?!>\s*\()[^;])*?>"
)
FN_SPAN_RE = re.compile(
    r"^(?:pub(?:\s*\([^)]*\))?\s+)?"
    r"(?:(?:const|async|unsafe|extern(?:\s+\"[^\"]*\")?)\s+)*"
    r"fn\s+(\w+)(?:\s*<" + _GENERIC_BODY + r")?\s*\(",
    re.MULTILINE,
)
MIG_CALL_RE = re.compile(
    r"(?<![\w.])(migration_v\d+_\w+)(?:::<" + _GENERIC_BODY + r")?\s*\("
)
FORMAT_DDL_RE = re.compile(r"format!\s*\(\s*\"([^\"]*)\"", re.DOTALL)


def test_ranges(text: str) -> list[tuple[int, int]]:
    """(start, end) 0-based line ranges of `#[cfg(test)] mod ...` blocks."""
    lines = text.splitlines()
    out: list[tuple[int, int]] = []
    i = 0
    while i < len(lines):
        if lines[i].strip() == "#[cfg(test)]" and i + 1 < len(lines):
            m = re.match(r"^\s*mod\s+\w+\s*\{", lines[i + 1])
            if m:
                depth = 0
                j = i + 1
                while j < len(lines):
                    depth += lines[j].count("{") - lines[j].count("}")
                    if depth <= 0:
                        break
                    j += 1
                out.append((i, j))
                i = j + 1
                continue
        i += 1
    return out


def fn_spans(text: str) -> list[tuple[str, int, int]]:
    """(name, start_line, end_line) for every top-level fn (0-based, end
    exclusive). Ends at the next top-level fn or a col-0 `}`. Scanned on
    masked text (offsets/newlines preserved) so a col-0 fn-shaped line
    or `}` line inside a string or comment cannot phantom-truncate a
    real fn."""
    masked = mask_non_code(text)
    lines = masked.splitlines()
    starts: list[tuple[str, int]] = [
        (m.group(1), masked.count("\n", 0, m.start()))
        for m in FN_SPAN_RE.finditer(masked)
    ]
    bounds = sorted({s for _, s in starts})
    out: list[tuple[str, int, int]] = []
    for name, s in starts:
        e = len(lines)
        for b in bounds:
            if b > s:
                e = b
                break
        for k in range(s + 1, len(lines)):
            if lines[k].startswith("}"):
                e = min(e, k + 1)
                break
        out.append((name, s, e))
    return out


def build_schema(
    conn: sqlite3.Connection,
    include_tests: bool = True,
    mig_text: str | None = None,
    include_app_defs: bool = True,
) -> None:
    """Replay migration DDL in dispatcher order (file order is NOT version
    order — v73's def precedes v63's). run_migrations' own DDL first, then
    each called migration_vNN fn (dispatch is extracted from masked
    text and fails closed on duplicates, a return before a dispatch,
    or a governing if stricter than `current_version < N`). Non-versioned
    helpers called from a replayed fn splice their DDL in at the call
    position (once — DDL-bearing helpers at their sole unconditional
    call, per below; rebuild_survey_use_id_guarded's DROP INDEX-first
    batch); helpers
    no replayed fn calls, and format!-built DDL, fail closed instead of
    replaying silently wrong. A DDL-bearing helper splices only at an
    unconditional call site (fn-body top level — not in a nested block,
    behind &&/||, inside a brace-less closure, in an if/while/for/
    match head or an else if anywhere in the statement, under a
    #[cfg] attribute or lazy macro, or after an fn-level bailout
    (return, panic!, unreachable!, or process::exit, gated by a segment
    reset or by its subexpression closing before the call); bailouts
    enclosed by a closure body, async block, or nested fn item do not
    guard):
    a helper called only under a guard fails closed
    via the unplayed-helper check below, and a helper called both
    guarded and unconditionally (or twice unconditionally) fails
    closed as ambiguous replay position, because the replay cannot
    model the guard. Guards inside the helper body itself (early returns like
    rebuild_survey_use_id_guarded's has_column check) are its own
    contract and stay unmodeled — the replay applies the batch.
    App-code CREATEs follow: test fixtures only
    when include_tests (the prod schema must never see test-only tables,
    or test fixtures would mask a missing migration)."""
    mig = (
        mig_text
        if mig_text is not None
        else (SRC / "db" / "migrations.rs").read_text(encoding="utf-8")
    )
    tested = test_ranges(mig)

    def in_test(start: int) -> bool:
        return any(a <= start <= b for a, b in tested)

    spans = {name: (s, e) for name, s, e in fn_spans(mig) if not in_test(s)}
    if "run_migrations" not in spans:
        print("sql-prepare: run_migrations fn not found")
        raise SystemExit(2)
    rs, re_ = spans["run_migrations"]
    dispatch = "\n".join(mig.splitlines()[rs:re_])
    # Dispatch extraction runs on masked text: a migration name in a
    # dispatcher comment/string must not phantom-dispatch or reorder.
    masked_dispatch = mask_non_code(dispatch)
    mig_calls = list(MIG_CALL_RE.finditer(masked_dispatch))
    ordered = ["run_migrations"] + [m.group(1) for m in mig_calls]
    # Fail closed on dispatch shapes the once-each replay cannot model:
    # duplicates, an unconditional return before a dispatch, or a
    # governing if stricter than the fresh-DB `current_version < N`
    # pattern (nested non-governing ifs like `if applied` are fine).
    if len(ordered) != len(set(ordered)):
        print("sql-prepare: duplicate migration dispatch — replay plays each once")
        raise SystemExit(2)
    if mig_calls and re.search(r"\breturn\b", masked_dispatch[: mig_calls[-1].end()]):
        print("sql-prepare: return before migration dispatch is unreachable in replay")
        raise SystemExit(2)
    for mcall in mig_calls:
        for mif in re.finditer(r"\bif\b", masked_dispatch[: mcall.start()]):
            cond_end = masked_dispatch.find("{", mif.end(), mcall.start())
            if cond_end == -1:
                continue
            cond = masked_dispatch[mif.end() : cond_end]
            # Governing only while its block is still open at the call:
            # relative depth never returned to 0 after the block opened.
            rel = 0
            went_zero = False
            for ch in masked_dispatch[cond_end : mcall.start()]:
                if ch == "{":
                    rel += 1
                elif ch == "}":
                    rel -= 1
                    if rel == 0:
                        went_zero = True
            if (
                not went_zero
                and rel > 0
                and not re.fullmatch(r"\s*current_version\s*<\s*\d+\s*", cond)
            ):
                print(
                    "sql-prepare: nonstandard governing if in dispatch "
                    f"({cond.strip()!r}) — replay models only "
                    "`current_version < N` gates"
                )
                raise SystemExit(2)
        # An else/match-arm enclosing block is also a nonstandard gate:
        # on a fresh DB only the first branch/arm runs.
        opener = -1
        depth = 0
        j = mcall.start() - 1
        while j >= 0:
            c = masked_dispatch[j]
            if c == "}":
                depth += 1
            elif c == "{":
                if depth == 0:
                    opener = j
                    break
                depth -= 1
            j -= 1
        if opener >= 0:
            head_txt = masked_dispatch[max(0, opener - 80) : opener]
            seg_back = head_txt[max(head_txt.rfind(";"), head_txt.rfind("}")) + 1 :]
            if re.search(r"\belse\b", seg_back) or seg_back.rstrip().endswith("=>"):
                print(
                    "sql-prepare: dispatch call enclosed by else/match — "
                    "replay models only `current_version < N` gates"
                )
                raise SystemExit(2)
    mig_re = re.compile(r"migration_v\d+_\w+$")
    helper_names = sorted(
        (n for n in spans if not mig_re.match(n) and n != "run_migrations"),
        key=len,
        reverse=True,
    )
    helper_call_re = (
        re.compile(
            r"(?<![\w.])("
            + "|".join(map(re.escape, helper_names))
            + r")(?:::<"
            + _GENERIC_BODY
            + r")?\s*\("
        )
        if helper_names
        else None
    )
    played_helpers: set[str] = set()
    guarded_skips: set[str] = set()

    def span_body(n: str) -> str:
        s, e = spans[n]
        return "\n".join(mig.splitlines()[s:e])

    # DDL-bearing helpers (directly, or transitively through helper calls):
    # only these are guard-sensitive — splicing one at a guarded call site
    # would replay DDL production may skip on that path.
    call_graph: dict[str, set[str]] = {}
    if helper_call_re is not None:
        for n in helper_names:
            call_graph[n] = {
                m.group(1) for m in helper_call_re.finditer(mask_non_code(span_body(n)))
            }
    ddl_bearing: set[str] = {
        n
        for n in helper_names
        if any(
            DDL_RE.match(lstrip_sql_comments(st))
            for _, content in lex_strings(span_body(n))
            for st in split_statements(content)
        )
    }
    changed = True
    while changed:
        changed = False
        for n in helper_names:
            if n not in ddl_bearing and call_graph.get(n, set()) & ddl_bearing:
                ddl_bearing.add(n)
                changed = True

    def blank_char_lits(masked: str) -> str:
        # Char literals survive masking; blank them so a '{' or ';' char
        # literal cannot skew depth or statement segmentation.
        chars = list(masked)
        for cm in _CHAR_LIT_RE.finditer(masked):
            for p in range(cm.start(), cm.end()):
                chars[p] = " "
        return "".join(chars)

    def call_depth(masked: str, off: int) -> int:
        # Brace depth at `off` in masked fn text. Depth 1 (directly in
        # the fn body) passes the depth check — is_guarded_call applies
        # the remaining guard rules; any nested block (if/match/loop/
        # closure) reads as guarded.
        depth = 0
        for ch in blank_char_lits(masked)[:off]:
            if ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
        return depth

    def is_guarded_call(masked: str, off: int) -> bool:
        # Brace depth alone misses brace-less guards at depth 1: a call
        # behind `&&`/`||`, inside a closure argument without braces
        # (`map(|_| helper())`), or after an early `return` is reached
        # only conditionally, so splicing it replays DDL production may
        # skip. Guarded = nested block, or an fn-level bailout gated by
        # a segment reset or subexpression close, or
        # &&/||/closure-pipes in the call's own statement segment, or a
        # segment headed by if/else/while/for/loop/match (call in a
        # condition/scrutinee), an `else if` anywhere in the segment,
        # or a #[cfg]/debug_assert!* /matches! segment. One
        # depth pass over the char-blanked head finds the segment start
        # (after the last `;`
        # or statement-closing `}` at fn-body level — paren/bracket
        # interiors like `[0; 3]` or `invoke(...)` never reset it, so
        # `false && invoke([0; 3], helper())` keeps its guard) and any
        # bailout not enclosed by a closure body, async block, or
        # nested fn item (those bailouts do not guard).
        if call_depth(masked, off) != 1:
            return True
        head = blank_char_lits(masked)[:off]
        # Fn-body brace: first '{' at brace depth 0 after the parameter
        # list closes — const-generic defaults in the signature come
        # first and must not anchor the segment/classification windows.
        body_brace = head.find("{")
        _p = _b = _angle = 0
        _seen_close = False
        for _j, _c in enumerate(head):
            if _c == "(":
                _p += 1
            elif _c == ")":
                _p -= 1
                _seen_close = _seen_close or _p == 0
            elif _c == "<":
                _angle += 1
            elif _c == ">" and _angle > 0 and (_j == 0 or head[_j - 1] != "-"):
                _angle -= 1
            elif _c == "{":
                if _b == 0 and _seen_close and _angle == 0:
                    body_brace = _j
                    break
                _b += 1
            elif _c == "}":
                _b -= 1
        seg_start = body_brace + 1
        class_start = body_brace + 1
        brace = paren = bracket = 0
        bailouts: list[int] = []
        # Block-kind stack for the bailout scan: (exempt, stmt_pos) per
        # block, where stmt_pos means the block opens a statement
        # (bare block, or if/else/while/for/loop/match-headed) as
        # opposed to an expression block — it gates the `(`/`[` reset
        # after `}`. A bailout guards later calls (once gated by a
        # segment reset or subexpression close) unless an enclosing
        # block is a closure body, async block, or nested fn item
        # (those bailouts exit only the closure/future/item).
        # Classification is
        # anchored to the introducer immediately preceding the `{` —
        # `||`/pipes elsewhere in the segment (if a || b { ... }) do
        # not exempt. The fn body itself is a guarding block.
        kind_stack: list[tuple[bool, bool]] = []
        boundary = 0
        for i, ch in enumerate(head):
            if ch == "{":
                if brace == 0:
                    kind_stack.append((False, False))
                else:
                    seg0 = head[boundary + 1 : i]
                    # Classification window: since the last ';',
                    # statement-closing `}` at fn-body level, or the
                    # fn-body brace (class_start), so signature braces
                    # and earlier statements cannot contaminate the
                    # introducer test. Anchored to the tail.
                    tail = head[class_start:i].rstrip()
                    exempt = False
                    if tail.endswith("||"):
                        before = tail[:-2].rstrip()
                        exempt = (
                            re.search(
                                r"\b(?:async(?:\s+move)?|move|return|match)$", before
                            )
                            is not None
                            or not before
                            or before[-1] in "(,=;:=>[{!&"
                        )
                    else:
                        # Pipe pair greedy first-to-last (or-pattern
                        # params), optionally followed by a `-> type`
                        # return annotation before the `{`.
                        pm = re.search(r"\|[\s\S]*\|", tail)
                        prest = tail[pm.end() :].strip() if pm else ""
                        pbefore = tail[: pm.start()].rstrip() if pm else ""
                        pipe_ok = (
                            pm is not None
                            and (not prest or prest.startswith("->"))
                            and ("}" not in prest or prest.endswith(">"))
                            and (
                                not pbefore
                                or re.search(
                                    r"\b(?:async(?:\s+move)?|move|return|match)$",
                                    pbefore,
                                )
                                is not None
                                or pbefore[-1:]
                                in ("(", ",", "=", ";", ":", ">", "[", "{", "!", "&")
                            )
                        )
                        fnm = re.search(
                            r"\bfn\s+(?:r#)?\w+\s*(?:<"
                            + _GENERIC_BODY
                            + r")?\s*\((?:[^;{]|\[[^\]]*\])*(?:\s*->(?P<ann>[\s\S]*))?$",
                            tail,
                        )
                        # The arrow tail must not swallow a following
                        # block: a closed block inside the annotation
                        # (fn-item body) means later blocks in the same
                        # window are not this fn item's body.
                        fn_ok = fnm is not None and (
                            fnm.group("ann") is None
                            or "}" not in fnm.group("ann")
                            or fnm.group("ann").rstrip().endswith(">")
                        )
                        exempt = (
                            pipe_ok
                            or re.search(r"\basync(?:\s+move)?$", tail) is not None
                            or fn_ok
                        )
                    stmt_pos = not seg0.strip() or (
                        re.match(r"\s*(if|else|while|for|loop|match)\b", seg0)
                        is not None
                    )
                    kind_stack.append((exempt, stmt_pos))
                brace += 1
                boundary = i
            elif ch == "}":
                brace -= 1
                closed = kind_stack.pop() if kind_stack else (False, False)
                if brace == 1 and paren == 0 and bracket == 0:
                    # Statement-level block ended. Reset only when the
                    # next token starts a new statement — operator/
                    # method continuations (`{..}.foo()`, `{..} == x`,
                    # `else`, `as`) stay in this segment; `(`/`[`
                    # start a new statement only after a statement
                    # block, not an expression block.
                    nxt = head[i + 1 :].lstrip()
                    w = re.match(r"[A-Za-z_]\w*", nxt)
                    if w and w.group(0) in ("else", "as"):
                        pass
                    elif (
                        w
                        or not nxt
                        or nxt[0] in "_};"
                        or (nxt[0] == "!" and not nxt.startswith("!="))
                        or (nxt[0] in "([" and closed[1])
                    ):
                        seg_start = i + 1
                        class_start = i + 1
                boundary = i
            elif ch == "(":
                paren += 1
            elif ch == ")":
                paren -= 1
            elif ch == "[":
                bracket += 1
            elif ch == "]":
                bracket -= 1
            elif ch == ";":
                # Both windows reset only at fn-body statement ends, so
                # a ';' inside parens/brackets (return-type [u8; 3],
                # macro vec![1; 2]) cannot truncate the classification
                # tail mid-annotation.
                if brace == 1 and paren == 0 and bracket == 0:
                    seg_start = i + 1
                    class_start = i + 1
                boundary = i
            elif (
                ch in "rpu"
                and brace >= 1
                and not any(k[0] for k in kind_stack)
                and (i == 0 or not (head[i - 1].isalnum() or head[i - 1] == "_"))
                and (
                    (
                        ch == "r"
                        and head.startswith("return", i)
                        and (
                            i + 6 >= len(head)
                            or not (head[i + 6].isalnum() or head[i + 6] == "_")
                        )
                        and not (
                            i >= 2
                            and head[i - 1] == "#"
                            and head[i - 2] == "r"
                            and (
                                i < 3
                                or not (head[i - 3].isalnum() or head[i - 3] == "_")
                            )
                        )
                    )
                    or (
                        ch in "pu"
                        and (
                            head.startswith("panic!", i)
                            or head.startswith("unreachable!", i)
                            or head.startswith("process::exit(", i)
                        )
                    )
                )
            ):
                bailouts.append(i)
        # A bailout guards when a segment reset intervened after it
        # (`if c { return; } helper()` never reaches the call).
        if any(p < seg_start for p in bailouts):
            return True
        # Same-segment: a bailout also guards when its subexpression
        # closed (or a depth-0 comma intervened) before the call —
        # `invoke({ return; }, helper())` never evaluates helper,
        # while `return helper()` and `return invoke(a, helper())` do.
        for p in bailouts:
            depth = 0
            for k in range(p, off):
                if head[k] in "([{":
                    depth += 1
                elif head[k] in ")]}":
                    if depth == 0:
                        return True
                    depth -= 1
                elif head[k] == "," and depth == 0:
                    return True
        seg = head[seg_start:]
        # A call in an if/while/for/match head (condition or scrutinee)
        # is reached only when the head evaluates — the segment starts
        # with the keyword because no reset intervenes.
        if re.match(r"(if|else|while|for|loop|match)\b", seg.lstrip()):
            return True
        # An else-if condition (bare or behind let/assignment/argument
        # prefixes) runs only when earlier branches fall through.
        if re.search(r"\belse\s+if\b", seg):
            return True
        # #[cfg(...)] attributes and lazy macros (debug_assert!/matches!)
        # conditionalize evaluation in some builds/profiles.
        if re.search(r"#\[\s*cfg\s*\(", seg):
            return True
        if (
            "debug_assert!" in seg
            or "debug_assert_eq!" in seg
            or "debug_assert_ne!" in seg
            or "matches!" in seg
            or "stringify!" in seg
        ):
            return True
        if "&&" in seg or "||" in seg:
            return True
        # Brace-less closure in segment: a pipe pair whose opening pipe
        # sits at expression start (bitwise-or pairs do not count).
        for m in re.finditer(r"\|[^|]*\|", seg):
            pbefore = seg[: m.start()].rstrip()
            if (
                not pbefore
                or re.search(r"\b(?:async(?:\s+move)?|move|return|match)$", pbefore)
                is not None
                or pbefore[-1:] in ("(", ",", "=", ";", ":", ">", "[", "{", "!", "&")
            ):
                return True
        return False

    def replay_body(name: str) -> None:
        s, e = spans[name]
        body = "\n".join(mig.splitlines()[s:e])
        for lit in FORMAT_DDL_RE.findall(body):
            if DDL_RE.match(lstrip_sql_comments(lit)):
                print(f"sql-prepare: dynamic DDL in {name} — inline it for replay")
                raise SystemExit(2)
        events: list[tuple[int, str, str]] = []
        for off, content in lex_strings(body):
            if any(
                DDL_RE.match(lstrip_sql_comments(st))
                for st in split_statements(content)
            ):
                events.append((off, "lit", content))
        masked = mask_non_code(body)
        if helper_call_re is not None:
            for m in helper_call_re.finditer(masked):
                events.append((m.start(), "call", m.group(1)))
        for off, kind, payload in sorted(events):
            if kind == "lit":
                try:
                    conn.executescript(payload)
                except sqlite3.Error as err:
                    print(
                        f"sql-prepare: schema replay failed in {name}: {err}\n---\n{payload[:400]}"
                    )
                    raise SystemExit(2)
            elif payload != name:
                if payload in ddl_bearing:
                    if is_guarded_call(masked, off):
                        if payload in played_helpers:
                            print(
                                f"sql-prepare: DDL-bearing helper {payload} is "
                                "called both guarded and unconditionally — "
                                "replay position is ambiguous; call it "
                                "once, unconditionally"
                            )
                            raise SystemExit(2)
                        guarded_skips.add(payload)
                        continue
                    if payload in played_helpers or payload in guarded_skips:
                        # Played-once replay cannot model a second
                        # unconditional call (intervening DDL may make
                        # production re-create dropped schema) or a
                        # guarded-then-unconditional pair (production
                        # position depends on the guard) — fail closed.
                        print(
                            f"sql-prepare: DDL-bearing helper {payload} is "
                            "called more than once unconditionally (or "
                            "both guarded and unconditionally) — replay "
                            "position is ambiguous; call it once, "
                            "unconditionally"
                        )
                        raise SystemExit(2)
                if payload not in played_helpers:
                    played_helpers.add(payload)
                    replay_body(payload)

    seen: set[str] = set()
    for name in ordered:
        if name in seen:
            continue
        seen.add(name)
        if name not in spans:
            print(f"sql-prepare: dispatched {name} has no fn span")
            raise SystemExit(2)
        replay_body(name)
    for name, (s, e) in spans.items():
        if name in seen or name in played_helpers or name == "run_migrations":
            continue
        body = "\n".join(mig.splitlines()[s:e])
        has_direct_ddl = any(
            DDL_RE.match(lstrip_sql_comments(st))
            for _, lit in literals(body)
            for st in split_statements(lit)
        )
        if has_direct_ddl or name in guarded_skips:
            if name in guarded_skips:
                print(
                    f"sql-prepare: DDL-bearing helper {name} is only called "
                    "under a guard (guarded call site) — the replay cannot "
                    "model it; call it unconditionally or inline the DDL"
                )
            else:
                print(
                    f"sql-prepare: DDL in non-dispatched helper {name} — "
                    "move it into its version or call it from one"
                )
            raise SystemExit(2)
    # App-code tables (TEMP work tables, export-file schemas, test fixtures):
    # CREATE them when the schema lacks the name. Existing names win, and
    # test fixtures stay out of the prod schema (their tables must never
    # mask a missing migration for app code). Self-test fixtures pass
    # include_app_defs=False so their verdicts stay decoupled from the
    # real tree's app DDL.
    if not include_app_defs:
        return
    for _table, sql, _path, _lineno, is_test in app_table_defs():
        if is_test and not include_tests:
            continue
        try:
            conn.executescript(sql)
        except sqlite3.OperationalError as err:
            if "already exists" not in str(err):
                raise


def in_format_macro(text: str, lit_start: int) -> bool:
    """Heuristic: the literal looks like a format!() argument (macro name with
    unbalanced open paren and no statement end between it and the literal).
    Such SQL is dynamic — table names live in variables, not the literal."""
    idx = text.rfind("format!", 0, lit_start)
    if idx == -1:
        return False
    between = text[idx + len("format!") : lit_start]
    m = re.match(r"\s*\(", between)
    if not m:
        return False
    rest = between[m.end() :]
    return ";" not in rest and rest.count("(") >= rest.count(")")


PLACEHOLDER_RE = re.compile(r"\?\d*|[:@$][A-Za-z_][A-Za-z0-9_]*|[@$][A-Za-z0-9_]+")


def bind_nulls(stmt: str) -> str:
    """Replace ?/?N/:name/@name/$name placeholders with NULL outside quoted
    regions and comments ('12:30', 'http://x', and comment apostrophes like
    session's must survive verbatim)."""
    out: list[str] = []
    i, n = 0, len(stmt)
    quote: str | None = None
    while i < n:
        ch = stmt[i]
        if quote is not None:
            out.append(ch)
            if ch == quote:
                if i + 1 < n and stmt[i + 1] == quote:
                    out.append(quote)
                    i += 1
                else:
                    quote = None
            i += 1
            continue
        if ch in ("'", '"'):
            quote = ch
            out.append(ch)
            i += 1
            continue
        if ch == "-" and i + 1 < n and stmt[i + 1] == "-":
            end = stmt.find("\n", i)
            out.append(stmt[i:] if end == -1 else stmt[i:end])
            i = n if end == -1 else end
            continue
        if ch == "/" and i + 1 < n and stmt[i + 1] == "*":
            end = stmt.find("*/", i)
            if end == -1:
                out.append(stmt[i:])
                break
            out.append(stmt[i : end + 2])
            i = end + 2
            continue
        m = PLACEHOLDER_RE.match(stmt, i)
        if m:
            out.append("NULL")
            i = m.end()
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def lstrip_sql_comments(sql: str) -> str:
    """Strip leading `--` line comments and `/* */` blocks (and whitespace)
    for statement classification only — the full text still goes to EXPLAIN."""
    s = sql.lstrip()
    while True:
        if s.startswith("--"):
            end = s.find("\n")
            s = "" if end == -1 else s[end + 1 :].lstrip()
            continue
        if s.startswith("/*"):
            end = s.find("*/")
            if end == -1:
                return ""
            s = s[end + 2 :].lstrip()
            continue
        return s


def statements_in(
    path: Path,
) -> tuple[list[tuple[int, str, bool]], list[tuple[int, str]]]:
    """(DML statements, skipped dynamic literals) in one Rust file.

    Each statement is (lineno, sql, in_test). Each skip is (lineno,
    leading-80-chars) for a DML-shaped literal unresolvable statically
    (format! placeholders or a format! macro argument). Callers surface
    the skips so the dynamic-SQL hole stays visible instead of silent.
    """
    out: list[tuple[int, str, bool]] = []
    skipped: list[tuple[int, str]] = []
    text = path.read_text(encoding="utf-8")
    tested = test_ranges(text)
    lexed = lex_strings(text)
    for (lineno, lit), (off, _content) in zip(literals(text), lexed):
        if not DML_RE.match(lstrip_sql_comments(lit)):
            continue
        if FORMAT_PH_RE.search(lit) or in_format_macro(text, off):
            skipped.append((lineno, " ".join(lit.split())[:80]))
            continue  # dynamic SQL — cannot resolve statically
        tested_here = in_test_range(tested, lineno - 1)
        for stmt in split_statements(lit):
            if DML_RE.match(lstrip_sql_comments(stmt)):
                out.append((lineno, stmt, tested_here))
    return out, skipped


def check_statement(
    conn: sqlite3.Connection, path: Path, lineno: int, stmt: str
) -> str | None:
    # Bind NULL for every placeholder: EXPLAIN prepares without executing,
    # and NULL is valid in every position (comparisons, VALUES, LIMIT).
    probe = bind_nulls(stmt)
    try:
        conn.execute("EXPLAIN " + probe)
        return None
    except sqlite3.ProgrammingError as e:
        return f"{path.relative_to(ROOT)}:{lineno}: unbound placeholders: {e}\n---\n{stmt[:300]}"
    except sqlite3.OperationalError as e:
        msg = str(e)
        for tvf in EXTENSION_TVFS:
            if f"no such table: {tvf}" in msg:
                return None  # extension TVF — skipped, documented above
        return f"{path.relative_to(ROOT)}:{lineno}: unpreparable SQL: {msg}"


def self_test() -> int:
    failures = 0

    def check(name: str, cond: bool) -> None:
        nonlocal failures
        print(("PASS " if cond else "FAIL ") + name)
        if not cond:
            failures += 1

    ddl = """
        CREATE TABLE t1 (id INTEGER PRIMARY KEY, name TEXT);
        ALTER TABLE t1 ADD COLUMN score INTEGER DEFAULT 0;
        CREATE TABLE log (id INTEGER PRIMARY KEY);
        CREATE TRIGGER log_del AFTER DELETE ON t1 BEGIN DELETE FROM log WHERE id = OLD.id; END;
    """
    conn = sqlite3.connect(":memory:")
    conn.executescript(ddl)
    for stmt in (
        "SELECT id, name FROM t1 WHERE score > ?1",
        "INSERT INTO t1 (name) VALUES (?1)",
        "UPDATE t1 SET score = ?1 WHERE id = ?2",
        "DELETE FROM log WHERE id = ?1",
    ):
        check(
            f"good prepares: {stmt[:30]}",
            check_statement(conn, ROOT / "x.rs", 1, stmt) is None,
        )
    bad_col = check_statement(conn, ROOT / "x.rs", 7, "SELECT nope FROM t1")
    check("bad column fires", bad_col is not None and "no such column" in bad_col)
    bad_tab = check_statement(conn, ROOT / "x.rs", 8, "SELECT * FROM missing_t")
    check("bad table fires", bad_tab is not None and "no such table" in bad_tab)
    check(
        "named param binds",
        check_statement(conn, ROOT / "x.rs", 9, "SELECT * FROM t1 WHERE name = :n")
        is None,
    )
    check(
        "quoted colon survives",
        check_statement(conn, ROOT / "x.rs", 9, "SELECT * FROM t1 WHERE name = '12:30'")
        is None,
    )
    check(
        "comment apostrophe survives",
        check_statement(
            conn,
            ROOT / "x.rs",
            9,
            "SELECT id FROM t1 -- session's row\nWHERE score > ?1",
        )
        is None,
    )
    conn.executescript("CREATE TEMP TABLE w (k TEXT NOT NULL)")
    check(
        "temp table prepares",
        check_statement(conn, ROOT / "x.rs", 9, "INSERT INTO w (k) VALUES (?1)")
        is None,
    )
    import tempfile

    with tempfile.NamedTemporaryFile(
        "w", suffix=".rs", delete=False, encoding="utf-8"
    ) as f:
        f.write('conn.execute(&format!("DELETE FROM {t}"), [])')
        tmp = Path(f.name)
    try:
        got, skipped = statements_in(tmp)
        check("table placeholder skipped", got == [])
        check("table placeholder counted", len(skipped) == 1)
    finally:
        tmp.unlink()
    with tempfile.NamedTemporaryFile(
        "w", suffix=".rs", delete=False, encoding="utf-8"
    ) as f:
        f.write(
            'let q = format!("SELECT * FROM {} WHERE a = {}", t, v);\n'
            "conn.execute(\"SELECT * FROM t1 WHERE name = '{}'\", [])"
        )
        tmp = Path(f.name)
    try:
        got, skipped = statements_in(tmp)
        check("empty-brace format skipped via lookbehind", len(got) == 1)
        check("empty-brace format counted", len(skipped) == 1)
    finally:
        tmp.unlink()
    with tempfile.NamedTemporaryFile(
        "w", suffix=".rs", delete=False, encoding="utf-8"
    ) as f:
        f.write('conn.execute("INSERT INTO t1 (name) VALUES (\'{\\"a\\":1}\')", [])')
        tmp = Path(f.name)
    try:
        got, skipped = statements_in(tmp)
        check("non-empty JSON literal is kept, not skipped", len(got) == 1)
        check("kept literal not counted", skipped == [])
    finally:
        tmp.unlink()
    check(
        "backslash continuation lexes",
        lex_strings('"SELECT a \\\n     FROM t1"')[0][1] == "SELECT a FROM t1",
    )
    t1_conn = sqlite3.connect(":memory:")
    t1_conn.executescript("CREATE TABLE t1 (id INTEGER, name TEXT)")
    with tempfile.NamedTemporaryFile(
        "w", suffix=".rs", delete=False, encoding="utf-8"
    ) as f:
        f.write(
            '"DELETE FROM t1; -- next operation\nINSERT INTO t1 (missing_col) VALUES (1)"'
        )
        tmp = Path(f.name)
    try:
        got, _skipped = statements_in(tmp)
        check("comment-led INSERT classified", len(got) == 2)
        hit = check_statement(t1_conn, ROOT / "x.rs", 1, got[1][1])
        check(
            "comment-led bad column fires",
            hit is not None and "missing_col" in hit,
        )
    finally:
        tmp.unlink()
    with tempfile.NamedTemporaryFile(
        "w", suffix=".rs", delete=False, encoding="utf-8"
    ) as f:
        f.write(
            "#[cfg(test)]\nmod tests {\n"
            '    fn t() { conn.execute("SELECT * FROM t1", []).unwrap(); }\n'
            "}\n"
            'fn a() { conn.execute("SELECT * FROM t1", []).unwrap(); }\n'
        )
        tmp = Path(f.name)
    try:
        got, _skipped = statements_in(tmp)
        flags = sorted(in_test for _, _, in_test in got)
        check("test flag marks mod body", flags == [False, True])
    finally:
        tmp.unlink()
    check(
        "columns_of_create reads schema",
        columns_of_create("CREATE TABLE t (a INTEGER, b TEXT)", "t") == {"a", "b"},
    )
    check(
        "columns_of_create fails closed",
        columns_of_create("CREATE TABLE t (", "t") is None,
    )
    check(
        "split shape detected",
        columns_of_create("CREATE TABLE t (a INTEGER, c TEXT)", "t") != {"a", "b"},
    )
    split_conn = sqlite3.connect(":memory:")
    split_conn.executescript(
        "CREATE TABLE t1 (id INTEGER, name TEXT);CREATE TABLE t2 (id INTEGER);"
    )
    real_defs = app_table_defs
    try:
        globals()["app_table_defs"] = lambda: [
            (
                "t1",
                "CREATE TABLE t1 (id INTEGER, name TEXT, extra TEXT)",
                "app.rs",
                1,
                False,
            ),
            ("t2", "CREATE TABLE t2 (id INTEGER)", "app.rs", 2, False),
        ]
        split_hits = check_splits(split_conn)
    finally:
        globals()["app_table_defs"] = real_defs
    check(
        "split probe fires on divergent table",
        len(split_hits) == 1 and "t1" in split_hits[0],
    )
    check(
        "split probe silent on matching table",
        all("t2" not in hit for hit in split_hits),
    )
    # Helper-replay pins: a DROP INDEX-first batch in a non-versioned
    # helper called from a dispatched migration must replay at the call
    # site (the survey_use_id rebuild shape); the same batch in an
    # unreachable helper must fail closed.
    mig_fixture = """fn run_migrations(conn: &Connection) -> Result<()> {
    migration_v60_x(conn)?;
    migration_v112_x(conn)?;
    Ok(())
}
fn migration_v60_x(conn: &Connection) -> Result<()> {
    conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, source_details TEXT); ALTER TABLE t ADD COLUMN survey_use_id INTEGER GENERATED ALWAYS AS (CAST(json_extract(source_details, '$.survey_use_id') AS INTEGER)) VIRTUAL; CREATE INDEX idx_t_survey ON t(survey_use_id) WHERE survey_use_id IS NOT NULL;")?;
    Ok(())
}
fn migration_v112_x(conn: &Connection) -> Result<()> {
    rebuild_thing(conn)?;
    Ok(())
}
fn rebuild_thing(conn: &Connection) -> Result<()> {
    conn.execute_batch("DROP INDEX IF EXISTS idx_t_survey; ALTER TABLE t DROP COLUMN survey_use_id; ALTER TABLE t ADD COLUMN survey_use_id INTEGER GENERATED ALWAYS AS (CASE WHEN json_valid(source_details, 10) THEN CAST(json_extract(source_details, '$.survey_use_id') AS INTEGER) END) VIRTUAL; CREATE INDEX IF NOT EXISTS idx_t_survey ON t(survey_use_id) WHERE survey_use_id IS NOT NULL;")?;
    Ok(())
}
"""
    replay_conn = sqlite3.connect(":memory:")
    build_schema(
        replay_conn, include_tests=False, mig_text=mig_fixture, include_app_defs=False
    )
    try:
        replay_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        guarded_ok = True
    except sqlite3.Error:
        guarded_ok = False
    check(
        "called helper DROP INDEX-first batch replays (guarded column)",
        guarded_ok,
    )
    unreachable_fixture = (
        mig_fixture
        + """fn unreachable_thing(conn: &Connection) -> Result<()> {
    conn.execute_batch("DROP INDEX IF EXISTS idx_t_survey;")?;
    Ok(())
}
"""
    )
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=unreachable_fixture,
            include_app_defs=False,
        )
        unreachable_ok = False
    except SystemExit as exc:
        unreachable_ok = exc.code == 2
    check("unreachable DROP INDEX-first helper fails closed", unreachable_ok)
    # A helper mentioned only inside a string literal or comment is not
    # called: it must not splice (and must still fail closed unreachable).
    mention_fixture = (
        mig_fixture.replace(
            "    rebuild_thing(conn)?;\n",
            "    rebuild_thing(conn)?;\n"
            '    let _mention = "unreachable_thing(";\n'
            "    // unreachable_thing(\n",
        )
        + """fn unreachable_thing(conn: &Connection) -> Result<()> {
    conn.execute_batch("DROP INDEX IF EXISTS idx_t_survey;")?;
    Ok(())
}
"""
    )
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=mention_fixture,
            include_app_defs=False,
        )
        mention_ok = False
    except SystemExit as exc:
        mention_ok = exc.code == 2
    check("string/comment helper mention does not splice", mention_ok)
    # Lexer coverage pins (TODO 241): br#/cr# raw literals lex verbatim and
    # mask keeps following code visible; fn_spans covers the qualified
    # forms; a turbofish helper call splices like a plain call.
    check(
        "br# raw lexes verbatim",
        lex_strings('let s = br#"a"b"#;')[0][1] == 'a"b',
    )
    check(
        "cr# raw lexes verbatim (embedded quote distinguishes raw)",
        lex_strings('let c = cr#"a"b"#;')[0][1] == 'a"b',
    )
    check(
        "mask keeps code after br# literal",
        "migration_v2_x(" in mask_non_code('let s = br#"a"b"#; migration_v2_x(conn);'),
    )
    span_names = [
        n
        for n, _, _ in fn_spans(
            "pub(crate) fn a() {}\n"
            "async fn b() {}\n"
            "pub unsafe fn c() {}\n"
            "const fn d() {}\n"
            "pub const fn e() {}\n"
            "fn f() {}\n"
            'extern "C" fn g() {}\n'
            "fn h<T>(x: T) {}\n"
            "pub (crate) fn i() {}\n"
            "fn j<F: Fn(&Connection)>(f: F) {}\n"
            "fn k<const N: usize = { 1 + 2 }>() {}\n"
        )
    ]
    check(
        "fn_spans covers pub(crate)/async/unsafe/const/extern/generic forms",
        span_names == ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"],
    )
    check(
        "turbofish MIG scan keeps chained calls",
        MIG_CALL_RE.findall(
            "migration_v60_x::<()>(c).and_then(|_| migration_v61_y::<()>(c))?;"
            " migration_v62_z(c)?;"
        )
        == ["migration_v60_x", "migration_v61_y", "migration_v62_z"],
    )
    check(
        "turbofish MIG scan crosses const-generic semicolons",
        MIG_CALL_RE.findall("migration_v60_x::<[u8; 3]>(c);") == ["migration_v60_x"]
        and MIG_CALL_RE.findall("migration_v60_x::<{ 1 + 2 }>(c);")
        == ["migration_v60_x"],
    )
    check(
        "turbofish MIG scan keeps nested generics",
        MIG_CALL_RE.findall("migration_v60_x::<Vec<Vec<()>>>(c);")
        == ["migration_v60_x"],
    )
    turbofish_conn = sqlite3.connect(":memory:")
    build_schema(
        turbofish_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            "    rebuild_thing(conn)?;\n", "    rebuild_thing::<()>(conn)?;\n"
        ),
        include_app_defs=False,
    )
    try:
        turbofish_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        turbofish_ok = True
    except sqlite3.Error:
        turbofish_ok = False
    check("turbofish helper call splices (guarded column)", turbofish_ok)
    qualified_conn = sqlite3.connect(":memory:")
    build_schema(
        qualified_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            "    rebuild_thing(conn)?;\n",
            "    crate::db::migrations::rebuild_thing(conn)?;\n",
        ),
        include_app_defs=False,
    )
    try:
        qualified_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        qualified_ok = True
    except sqlite3.Error:
        qualified_ok = False
    check("qualified-path helper call splices (guarded column)", qualified_ok)
    # Guarded-call pins (TODO 240): a DDL-bearing helper called only inside
    # a conditional block must fail closed (the replay cannot model the
    # guard), as must guarded+unconditional and played-twice shapes
    # (ambiguous replay position); an intra-helper early return stays
    # unmodeled (accepted has_column shape — the helper body is its own
    # contract).
    guarded_only_fixture = mig_fixture.replace(
        "    rebuild_thing(conn)?;\n",
        "    if true { rebuild_thing(conn)?; }\n",
    )
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=guarded_only_fixture,
            include_app_defs=False,
        )
        guarded_only_ok = False
    except SystemExit as exc:
        guarded_only_ok = exc.code == 2
    check("guarded-only DDL helper call fails closed", guarded_only_ok)
    # Guarded-then-unconditional: production position depends on the
    # guard, so the replay fails closed instead of guessing a site.
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=mig_fixture.replace(
                "    rebuild_thing(conn)?;\n",
                "    if false { rebuild_thing(conn)?; }\n    rebuild_thing(conn)?;\n",
            ),
            include_app_defs=False,
        )
        guarded_then_uncond_ok = False
    except SystemExit as exc:
        guarded_then_uncond_ok = exc.code == 2
    check(
        "guarded-then-unconditional DDL helper fails closed (ambiguous site)",
        guarded_then_uncond_ok,
    )
    # Played-twice: a DDL-bearing helper called unconditionally in two
    # migrations replays once in production order only if the second
    # call is idempotent — the gate cannot prove that, so it fails closed.
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=mig_fixture.replace(
                ";\n    Ok(())\n}\nfn migration_v112_x",
                ";\n    rebuild_thing(conn)?;\n    Ok(())\n}\nfn migration_v112_x",
            ),
            include_app_defs=False,
        )
        played_twice_ok = False
    except SystemExit as exc:
        played_twice_ok = exc.code == 2
    check("DDL helper called twice unconditionally fails closed", played_twice_ok)
    early_return_conn = sqlite3.connect(":memory:")
    build_schema(
        early_return_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            "fn rebuild_thing(conn: &Connection) -> Result<()> {\n    conn.execute_batch(",
            "fn rebuild_thing(conn: &Connection) -> Result<()> {\n"
            '    if !has_column(conn, "t", "survey_use_id") { return Ok(()); }\n'
            "    conn.execute_batch(",
        ),
        include_app_defs=False,
    )
    try:
        early_return_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        early_return_ok = True
    except sqlite3.Error:
        early_return_ok = False
    check(
        "intra-helper early return stays unmodeled (accepted shape)",
        early_return_ok,
    )
    # A generic helper definition must still get a span and splice.
    generic_conn = sqlite3.connect(":memory:")
    build_schema(
        generic_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            "fn rebuild_thing(conn: &Connection) -> Result<()> {",
            "fn rebuild_thing<T>(conn: &Connection) -> Result<()> {",
        ),
        include_app_defs=False,
    )
    try:
        generic_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        generic_ok = True
    except sqlite3.Error:
        generic_ok = False
    check("generic helper definition splices (guarded column)", generic_ok)
    fn_bound_conn = sqlite3.connect(":memory:")
    build_schema(
        fn_bound_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            "fn rebuild_thing(conn: &Connection) -> Result<()> {",
            "fn rebuild_thing<F: Fn(&Connection)>(conn: &Connection) -> Result<()> {",
        ),
        include_app_defs=False,
    )
    try:
        fn_bound_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        fn_bound_ok = True
    except sqlite3.Error:
        fn_bound_ok = False
    check("Fn-bound generic helper splices (guarded column)", fn_bound_ok)
    # Brace-less guards at depth 1 must also fail closed: && chain
    # (incl. braces inside the guarded expression), brace-less closure
    # argument, and a call after an early return.
    for label, guarded_stmt in (
        ("&&-guarded", "    false && rebuild_thing(conn).is_ok();\n"),
        (
            "brace-in-&&-guard",
            "    false && invoke(Foo { flag: true }, rebuild_thing(conn));\n",
        ),
        (
            "semicolon-in-brace-&&-guard",
            "    false && invoke({ let a = 1; a }, rebuild_thing(conn));\n",
        ),
        (
            "closure-block-&&-guard",
            "    false && invoke(|_| { let a = 1; }, rebuild_thing(conn));\n",
        ),
        (
            "bracket-semicolon-&&-guard",
            "    false && invoke([0; 3], rebuild_thing(conn));\n",
        ),
        (
            "turbofish-array-&&-guard",
            "    false && invoke::<[u8; 3]>(rebuild_thing(conn));\n",
        ),
        ("closure-guarded", "    let _f = |_| rebuild_thing(conn);\n"),
        (
            "after-early-return",
            "    if true { return Ok(()); }\n    rebuild_thing(conn)?;\n",
        ),
        (
            "if-or-return",
            "    if a || b { return Ok(()); }\n    rebuild_thing(conn)?;\n",
        ),
        (
            "else-if-condition",
            "    if a { } else if rebuild_thing(conn).is_ok() { return Ok(()); }\n",
        ),
        (
            "bitwise-or-block-operand",
            "    let _x = (a | b | { return Ok(()); });\n    rebuild_thing(conn)?;\n",
        ),
        (
            "closed-block-||-operand",
            (
                "    let _x = (foo({ true } || { return Ok(()); }));\n"
                "    rebuild_thing(conn)?;\n"
            ),
        ),
        (
            "typed-nested-fn-then-if-return",
            (
                "    fn inner() -> u8 { return 1; }\n"
                "    if true { return Ok(()); }\n"
                "    rebuild_thing(conn)?;\n"
            ),
        ),
        (
            "annotated-closure-arg-then-block-return",
            (
                "    invoke(|x| -> u8 { return 1; }, { return Ok(()); });\n"
                "    rebuild_thing(conn)?;\n"
            ),
        ),
        (
            "typed-nested-fn-then-bare-block-return",
            (
                "    fn inner() -> u8 { return 1; }\n"
                "    { return Ok(()); }\n"
                "    rebuild_thing(conn)?;\n"
            ),
        ),
        (
            "method-call-is-not-helper-call",
            "    something.rebuild_thing(conn)?;\n",
        ),
        (
            "let-else-if-condition",
            "    let _x = if a { } else if rebuild_thing(conn).is_ok() { };\n",
        ),
        (
            "cfg-attribute",
            '    #[cfg(feature = "x")] rebuild_thing(conn)?;\n',
        ),
        (
            "debug-assert-lazy",
            "    debug_assert!(rebuild_thing(conn).is_ok());\n",
        ),
        (
            "debug-assert-eq-lazy",
            "    debug_assert_eq!(rebuild_thing(conn).is_ok(), true);\n",
        ),
        (
            "stringify-lazy",
            "    let _s = stringify!(rebuild_thing(conn));\n",
        ),
        (
            "same-segment-block-bailout",
            "    invoke({ return Ok(()); }, rebuild_thing(conn));\n",
        ),
        (
            "panic-bailout-before-call",
            '    if true { panic!("x"); }\n    rebuild_thing(conn)?;\n',
        ),
        (
            "match-scrutinee-pipe-closure",
            "    let _f = match |_| rebuild_thing(conn) { _ => 0 };\n",
        ),
    ):
        expr_fixture = mig_fixture.replace("    rebuild_thing(conn)?;\n", guarded_stmt)
        try:
            build_schema(
                sqlite3.connect(":memory:"),
                include_tests=False,
                mig_text=expr_fixture,
                include_app_defs=False,
            )
            expr_ok = False
        except SystemExit as exc:
            expr_ok = exc.code == 2
        check(f"{label} DDL helper call fails closed", expr_ok)
    # Positive pins: a '}'-terminated statement before the call and a
    # closure-local return must not over-guard an unconditional call.
    for label, prefix_stmt in (
        ("after-block-statement", "    if true && true { }\n"),
        ("after-closure-return", "    let _f = || { return; };\n"),
        ("after-nested-fn-return", "    fn inner() { return; }\n"),
        ("after-async-return", "    let _f = async move { return; };\n"),
        ("after-generic-nested-fn", "    fn inner<T>() { return; }\n"),
        (
            "after-const-generic-nested-fn",
            "    fn inner<const N: usize = { 1 + 2 }>() { return; }\n",
        ),
        ("after-ref-closure-return", "    let _f = &|| { return; };\n"),
        ("after-raw-ident-return-name", "    let r#return = 1;\n"),
        (
            "after-annotated-closure-return",
            "    let _f = |x| -> u8 { return 1; };\n",
        ),
        (
            "after-annotated-empty-closure",
            "    let _f = || -> u8 { return 1; };\n",
        ),
        (
            "after-or-pattern-closure",
            "    let _f = |(Some(a) | Some(b))| { return; };\n",
        ),
        ("after-raw-named-nested-fn", "    fn r#inner() { return; }\n"),
        (
            "after-array-param-nested-fn",
            "    fn inner(x: [u8; 3]) { return; }\n",
        ),
    ):
        pos_conn = sqlite3.connect(":memory:")
        build_schema(
            pos_conn,
            include_tests=False,
            mig_text=mig_fixture.replace(
                "    rebuild_thing(conn)?;\n",
                prefix_stmt + "    rebuild_thing(conn)?;\n",
            ),
            include_app_defs=False,
        )
        try:
            pos_conn.execute(
                "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
            )
            pos_ok = True
        except sqlite3.Error:
            pos_ok = False
        check(f"unconditional call splices {label}", pos_ok)
    else_paren_conn = sqlite3.connect(":memory:")
    build_schema(
        else_paren_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            "    rebuild_thing(conn)?;\n",
            "    if true { } else { }\n    (rebuild_thing(conn))?;\n",
        ),
        include_app_defs=False,
    )
    try:
        else_paren_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        else_paren_ok = True
    except sqlite3.Error:
        else_paren_ok = False
    check("paren statement after else-block splices", else_paren_ok)
    for label, stmt in (
        ("return-operand", "    return rebuild_thing(conn);\n"),
        (
            "unary-after-else-if",
            "    if a { } else if b { } !rebuild_thing(conn).is_ok();\n",
        ),
    ):
        pos2_conn = sqlite3.connect(":memory:")
        build_schema(
            pos2_conn,
            include_tests=False,
            mig_text=mig_fixture.replace("    rebuild_thing(conn)?;\n", stmt),
            include_app_defs=False,
        )
        try:
            pos2_conn.execute(
                "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
            )
            pos2_ok = True
        except sqlite3.Error:
            pos2_ok = False
        check(f"unconditional call splices {label}", pos2_ok)
    sig_conn = sqlite3.connect(":memory:")
    build_schema(
        sig_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            "fn migration_v112_x(conn: &Connection) -> Result<()> {",
            "fn migration_v112_x<const B: bool = { true && false }>"
            "(conn: &Connection) -> Result<()> {",
        ),
        include_app_defs=False,
    )
    try:
        sig_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        sig_ok = True
    except sqlite3.Error:
        sig_ok = False
    check("signature const-generic && does not guard first call", sig_ok)
    bitwise_conn = sqlite3.connect(":memory:")
    build_schema(
        bitwise_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            "    rebuild_thing(conn)?;\n",
            "    let _x = (a | b | c) == rebuild_thing(conn).is_ok();\n",
        ),
        include_app_defs=False,
    )
    try:
        bitwise_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        bitwise_ok = True
    except sqlite3.Error:
        bitwise_ok = False
    check("bitwise-or pair in segment does not over-guard", bitwise_ok)
    sig2_conn = sqlite3.connect(":memory:")
    build_schema(
        sig2_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            "fn migration_v112_x(conn: &Connection) -> Result<()> {",
            "fn migration_v112_x<const A: usize = {(1 + 2)}, "
            "const B: bool = {true && false}>(conn: &Connection) -> Result<()> {",
        ),
        include_app_defs=False,
    )
    try:
        sig2_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        sig2_ok = True
    except sqlite3.Error:
        sig2_ok = False
    check("second const-generic default && does not guard first call", sig2_ok)
    check(
        "turbofish MIG scan crosses nested brackets/braces/chars",
        MIG_CALL_RE.findall("migration_v60_x::<[[[u8; 1]; 2]; 3]>(c);")
        == ["migration_v60_x"]
        and MIG_CALL_RE.findall("migration_v60_x::<Vec<[[u8; 2]; 3]>>(c);")
        == ["migration_v60_x"]
        and MIG_CALL_RE.findall("migration_v60_x::<{{1}; 2}>(c);")
        == ["migration_v60_x"]
        and MIG_CALL_RE.findall("migration_v60_x::<" + "'" + ";" + "'" + ">(c);")
        == ["migration_v60_x"]
        and MIG_CALL_RE.findall(
            "migration_v60_x::<'a>(c)?; migration_v61_y::<'b>(c)?; migration_v62_z(c)?;"
        )
        == ["migration_v60_x", "migration_v61_y", "migration_v62_z"],
    )
    phantom_names = [
        n
        for n, _, _ in fn_spans(
            "fn real() {\n"
            '    let s = "line1\n'
            "fn phantom() {\n"
            'line3";\n'
            "    x();\n"
            "}\n"
            "fn next() {}\n"
        )
    ]
    check(
        "fn-shaped line inside string does not phantom-truncate",
        phantom_names == ["real", "next"],
    )
    col0_conn = sqlite3.connect(":memory:")
    build_schema(
        col0_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            'conn.execute_batch("DROP INDEX',
            'let _s = "x\n}\ny";\n    conn.execute_batch("DROP INDEX',
        ),
        include_app_defs=False,
    )
    try:
        col0_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        col0_ok = True
    except sqlite3.Error:
        col0_ok = False
    check("col-0 } inside string does not truncate helper span", col0_ok)
    # Comment-led DDL: a header comment before the only DDL statement
    # must not make the literal invisible to replay/ddl_bearing.
    comment_led_conn = sqlite3.connect(":memory:")
    build_schema(
        comment_led_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            'conn.execute_batch("DROP INDEX',
            'conn.execute_batch("-- rebuild aux\\nDROP INDEX',
        ),
        include_app_defs=False,
    )
    try:
        comment_led_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        comment_led_ok = True
    except sqlite3.Error:
        comment_led_ok = False
    check("comment-led DDL literal replays (guarded column)", comment_led_ok)
    # Dispatcher comment mention must not phantom-dispatch/reorder:
    # v60 creates aux(v), v112 creates aux(v2) IF NOT EXISTS — production
    # order leaves aux(v); a phantom v112-first dispatch would leave v2.
    mention_conn = sqlite3.connect(":memory:")
    build_schema(
        mention_conn,
        include_tests=False,
        mig_text=(
            "fn run_migrations(conn: &Connection) -> Result<()> {\n"
            "    // see migration_v112_x(conn) for the aux shape\n"
            "    migration_v60_x(conn)?;\n"
            "    migration_v112_x(conn)?;\n"
            "    Ok(())\n"
            "}\n"
            "fn migration_v60_x(conn: &Connection) -> Result<()> {\n"
            '    conn.execute_batch("CREATE TABLE IF NOT EXISTS aux (v TEXT);")?;\n'
            "    Ok(())\n"
            "}\n"
            "fn migration_v112_x(conn: &Connection) -> Result<()> {\n"
            '    conn.execute_batch("CREATE TABLE IF NOT EXISTS aux (v2 TEXT);")?;\n'
            "    Ok(())\n"
            "}\n"
        ),
        include_app_defs=False,
    )
    aux_cols = {r[1] for r in mention_conn.execute("PRAGMA table_info(aux)")}
    check("dispatcher comment mention does not reorder replay", aux_cols == {"v"})
    # A closed preceding nonstandard if governs nothing: dispatch after
    # it replays normally (only governing ifs are validated).
    closed_if_conn = sqlite3.connect(":memory:")
    build_schema(
        closed_if_conn,
        include_tests=False,
        mig_text=(
            "fn run_migrations(conn: &Connection) -> Result<()> {\n"
            "    if ready(conn) { let _ = 1; }\n"
            "    migration_v60_x(conn)?;\n"
            "    Ok(())\n"
            "}\n"
            "fn migration_v60_x(conn: &Connection) -> Result<()> {\n"
            '    conn.execute_batch("CREATE TABLE IF NOT EXISTS aux (v TEXT);")?;\n'
            "    Ok(())\n"
            "}\n"
        ),
        include_app_defs=False,
    )
    closed_if_tables = {
        r[0]
        for r in closed_if_conn.execute(
            "SELECT name FROM sqlite_schema WHERE type = 'table'"
        )
    }
    check("closed preceding if does not block dispatch", "aux" in closed_if_tables)
    # Else-enclosed dispatch fails closed (fresh DB never takes else).
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=(
                "fn run_migrations(conn: &Connection) -> Result<()> {\n"
                "    if current_version < 60 { migration_v60_x(conn)?; }"
                " else { migration_v112_x(conn)?; }\n"
                "    Ok(())\n"
                "}\n"
                "fn migration_v60_x(conn: &Connection) -> Result<()> {\n"
                '    conn.execute_batch("CREATE TABLE IF NOT EXISTS aux (v TEXT);")?;\n'
                "    Ok(())\n"
                "}\n"
                "fn migration_v112_x(conn: &Connection) -> Result<()> {\n"
                '    conn.execute_batch("CREATE TABLE IF NOT EXISTS aux2 (v TEXT);")?;\n'
                "    Ok(())\n"
                "}\n"
            ),
            include_app_defs=False,
        )
        else_dispatch_ok = False
    except SystemExit as exc:
        else_dispatch_ok = exc.code == 2
    check("else-enclosed dispatch fails closed", else_dispatch_ok)
    # Unconditional-then-guarded same helper: ambiguous replay position.
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=mig_fixture.replace(
                ";\n    Ok(())\n}\nfn migration_v112_x",
                ";\n    rebuild_thing(conn)?;\n    Ok(())\n}\nfn migration_v112_x",
            ).replace(
                "    rebuild_thing(conn)?;\n    Ok(())\n}\nfn rebuild_thing",
                "    if ready(conn) { rebuild_thing(conn)?; }\n    Ok(())\n}\nfn rebuild_thing",
            ),
            include_app_defs=False,
        )
        uncond_then_guarded_ok = False
    except SystemExit as exc:
        uncond_then_guarded_ok = exc.code == 2
    check(
        "unconditional-then-guarded DDL helper fails closed",
        uncond_then_guarded_ok,
    )
    # Semicolon inside a /* */ comment must not split/hide the DDL.
    block_comment_conn = sqlite3.connect(":memory:")
    build_schema(
        block_comment_conn,
        include_tests=False,
        mig_text=mig_fixture.replace(
            'conn.execute_batch("DROP INDEX',
            'conn.execute_batch("/* head; still */ DROP INDEX',
        ),
        include_app_defs=False,
    )
    try:
        block_comment_conn.execute(
            "INSERT INTO t (source_details) VALUES ('{\"survey_use_id\":}')"
        )
        block_comment_ok = True
    except sqlite3.Error:
        block_comment_ok = False
    check("semicolon in block comment does not hide DDL", block_comment_ok)
    return 1 if failures else 0


CREATE_TABLE_RE = re.compile(
    r"\s*CREATE\s+(?:TEMP(?:ORARY)?\s+)?TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?(\w+)",
    re.IGNORECASE,
)


def in_test_range(ranges: list[tuple[int, int]], lineno0: int) -> bool:
    return any(a <= lineno0 <= b for a, b in ranges)


def app_table_defs() -> list[tuple[str, str, str, int, bool]]:
    """(table, create_sql, path, lineno, in_test) for CREATE TABLE in app
    code (migrations excluded — they own the canonical schema)."""
    out: list[tuple[str, str, str, int, bool]] = []
    for path in sorted(SRC.rglob("*.rs")):
        if path.name == "migrations.rs":
            continue
        text = path.read_text(encoding="utf-8")
        tested = test_ranges(text)
        for (lineno, lit), (off, _content) in zip(literals(text), lex_strings(text)):
            tested_here = in_test_range(tested, lineno - 1)
            for stmt in split_statements(lit):
                m = CREATE_TABLE_RE.match(stmt)
                if m:
                    out.append((m.group(1), stmt, path.as_posix(), lineno, tested_here))
    return out


def table_columns(conn: sqlite3.Connection, table: str) -> set[str] | None:
    try:
        rows = conn.execute(f"PRAGMA table_info({table})").fetchall()
    except sqlite3.Error:
        return None
    return {r[1] for r in rows} or None


def check_splits(conn: sqlite3.Connection) -> list[str]:
    """Same table defined differently in app DDL vs the migrated schema
    (the survey_types split: clear_cdn_data recreated it WITH kind while
    migrations never had it — two live schemas for one table)."""
    findings: list[str] = []
    reported: set[str] = set()
    for table, sql, path, lineno, is_test in app_table_defs():
        if table in reported or is_test:
            continue  # test fixtures define their own schemas — not app drift
        base = table_columns(conn, table)
        if base is None:
            continue  # temp/export-only table, no canonical schema to split from
        other = columns_of_create(sql, table)
        if other is None:
            continue  # unbuildable in isolation (depends on migration state) — skip
        if other != base:
            reported.add(table)
            findings.append(
                f"{path}:{lineno}: schema split: app DDL for {table} has columns"
                f" {sorted(other)} but migrations have {sorted(base)} — unify them"
            )

    return findings


def columns_of_create(sql: str, table: str) -> set[str] | None:
    """Column names of a standalone CREATE TABLE (isolated scratch DB)."""
    scratch = sqlite3.connect(":memory:")
    try:
        scratch.executescript(sql)
    except sqlite3.Error:
        return None
    return table_columns(scratch, table)


def main() -> int:
    prod = sqlite3.connect(":memory:")
    build_schema(prod, include_tests=False)
    full = sqlite3.connect(":memory:")
    build_schema(full, include_tests=True)
    tables = {
        r[0] for r in prod.execute("SELECT name FROM sqlite_master WHERE type='table'")
    }
    print(f"sql-prepare: schema has {len(tables)} tables", file=sys.stderr)
    findings: list[str] = []
    findings += check_splits(prod)
    skipped_total = 0
    for path in sorted(SRC.rglob("*.rs")):
        if path.name == "migrations.rs":
            continue
        stmts, skipped = statements_in(path)
        for lineno, snippet in skipped:
            skipped_total += 1
            print(
                f"sql-prepare: skipped dynamic SQL at"
                f" {path.relative_to(ROOT)}:{lineno}: {snippet}",
                file=sys.stderr,
            )
        for lineno, stmt, in_test in stmts:
            # Test DML prepares against the full schema (fixtures included);
            # app DML must prepare against prod — a test-only table must
            # never mask a missing migration for shipped code.
            hit = check_statement(full if in_test else prod, path, lineno, stmt)
            if hit:
                findings.append(hit)
    print(f"sql-prepare: skipped {skipped_total} dynamic statements", file=sys.stderr)
    for finding in sorted(set(findings)):
        print(finding)
    return 1 if findings else 0


if __name__ == "__main__":
    if "--self-test" in sys.argv:
        sys.exit(self_test())
    sys.exit(main())
