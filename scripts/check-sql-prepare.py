#!/usr/bin/env python3
"""Gate: every static SQL statement in app code must prepare against the
migrated schema (catches stale table/column names and syntax errors in paths
no test executes — the doc-orphan gate's counterpart for SQL drift).

Builds the schema by replaying DDL (CREATE TABLE/INDEX/TRIGGER, ALTER TABLE,
DROP TABLE/INDEX) from migrations.rs in dispatcher order (run_migrations call
order extracted from comment/string-masked text — duplicates, a return before
a dispatch, a governing if stricter than `current_version < N`, or an
else/match-enclosed dispatch fail closed; DDL must live in dispatched
migration fns at unconditionally-evaluated positions — helpers never
splice, and DDL inside conditionally-evaluated blocks fails closed),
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
_CHAR_LIT_RE = re.compile(r"'(?:[^'\\]|\\u\{[0-9a-fA-F][0-9a-fA-F_]*\}|\\.)'")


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


def _string_spans(text: str) -> list[tuple[int, int]]:
    """(start, end) spans (end exclusive, quotes included) of every
    string literal in `text`, from lex_strings (which resolves
    strings/comments together)."""
    out: list[tuple[int, int]] = []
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
        # Span starts at the opening quote (off-1) when present.
        start = off - 1 if off > 0 and text[off - 1] == '"' else off
        out.append((start, min(end + 1, n)))
    return out


def _blank_comments(text: str) -> str:
    """`text` with // and /* */ comments blanked to spaces (newlines,
    offsets, and string contents preserved), so token-gap regexes
    match comments as plain whitespace without matching comment
    syntax itself (no nested-quantifier comment alternation)."""
    masked = mask_non_code(text)
    spans = _string_spans(text)
    chars = list(text)
    si = 0
    for i, ch in enumerate(masked):
        if ch == " " and text[i] != " ":
            while si < len(spans) and i >= spans[si][1]:
                si += 1
            if not (si < len(spans) and spans[si][0] <= i < spans[si][1]):
                chars[i] = " "
    return "".join(chars)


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
    for start, end in _string_spans(text):
        # Also blank the opening quote: a leftover quote breaks
        # downstream scans (extern "C" fn on masked text).
        for pos in range(start, end):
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
FORMAT_DDL_RE = re.compile(
    r"format\s*!\s*\(\s*"
    r"(?:r(#+)\"(.*?)\"\1|r\"([^\"]*)\"|\"([^\"]*)\")",
    re.DOTALL,
)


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


def _mask_char_lits(text: str) -> str:
    """`text` with char-literal spans blanked to spaces (offsets and
    length preserved), so backward brace/`;` scans never read a
    `';'`/`'}'` literal as code. Lifetimes (`'a`) are not literals
    and survive."""
    chars = list(text)
    i = 0
    while i < len(text):
        if text[i] == "'":
            m = _CHAR_LIT_RE.match(text, i)
            if m:
                for k in range(i, m.end()):
                    chars[k] = " "
                i = m.end()
                continue
        i += 1
    return "".join(chars)


def _seg_ext_start(text: str, j: int) -> int:
    """Start of the extended introducer segment for a block opener at
    `j`: just after the last depth-0 `;` or enclosing `{` before it
    (closed brace groups before `j` are consumed, not boundaries)."""
    text = _mask_char_lits(text)
    depth = 0
    bracket = 0
    k = j - 1
    while k >= 0:
        c = text[k]
        if c == "}":
            depth += 1
        elif c == "{":
            if depth > 0:
                depth -= 1
            else:
                return k + 1
        elif c == "]":
            bracket += 1
        elif c == "[":
            if bracket > 0:
                bracket -= 1
        elif c == ";" and depth == 0 and bracket == 0:
            return k + 1
        k -= 1
    return 0


def _bracket_depth_at(seg: str, idx: int) -> int:
    """`[`/`]` depth at `idx` in already-masked `seg` (char literals
    blanked by the caller), counting only brackets before `idx`."""
    depth = 0
    for ch in seg[:idx]:
        if ch == "[":
            depth += 1
        elif ch == "]" and depth > 0:
            depth -= 1
    return depth


def _last_closed_brace_pair(seg: str) -> tuple[int, int] | None:
    """(open, close) of the brace pair closing last in `seg`, ignoring
    char literals; None when no pair closes."""
    stack: list[int] = []
    last: tuple[int, int] | None = None
    i = 0
    while i < len(seg):
        if seg[i] == "'":
            m = _CHAR_LIT_RE.match(seg, i)
            if m:
                i = m.end()
                continue
        if seg[i] == "{":
            stack.append(i)
        elif seg[i] == "}" and stack:
            last = (stack.pop(), i)
        i += 1
    return last


def enclosing_seg_backs(text: str, pos: int) -> list[str]:
    """For each block enclosing `pos` (innermost first), the segment
    since the last `;`/`}` before its opener — the introducer text
    (else/match arm/loop/fn-item/closure) that conditionally gates
    anything inside. The last entry is the outermost (fn-body) opener."""
    text = _mask_char_lits(text)
    out: list[str] = []
    depth = 0
    j = pos - 1
    while j >= 0:
        c = text[j]
        if c == "}":
            depth += 1
        elif c == "{":
            if depth == 0:
                # Segment resets at the previous opener too, so a
                # first-statement block's introducer does not inherit
                # the fn header text before it.
                start = (
                    max(
                        text.rfind(";", 0, j),
                        text.rfind("}", 0, j),
                        text.rfind("{", 0, j),
                    )
                    + 1
                )
                # Header-brace guard: that reset truncates at a struct
                # literal / block expression inside the header itself
                # (`for x in S{..}.iter() {`, `else if S{..}.on {`),
                # hiding the introducer keyword before it. When the
                # extended segment (back to the last depth-0 `;` or
                # enclosing `{`) shows a closed brace group followed
                # by a continuation (`.iter()`, an operator, or the
                # block opener itself) with a conditional keyword
                # before that group, extend so the keyword is visible.
                # A closed group followed by a new statement starter
                # (sibling block) does not extend.
                ext_start = _seg_ext_start(text, j)
                if ext_start < start:
                    ext_seg = text[ext_start:j]
                    # Bracketed-semicolon recovery: the base reset above
                    # truncated at a `;` inside a [] group in this header
                    # (turbofish array type, typed closure param, array
                    # repeat in an index). _seg_ext_start is bracket-aware
                    # and reached past it; when the reset `;` sits at
                    # bracket depth > 0 and a conditional keyword precedes
                    # it in the extended segment, extend to ext_start.
                    _reset = start - 1
                    _before_reset = ext_seg[: _reset - ext_start]
                    _bracketed = (
                        _reset >= ext_start
                        and text[_reset] == ";"
                        and _bracket_depth_at(ext_seg, _reset - ext_start) > 0
                        and (
                            re.search(r"\b(?:for|while|loop|else|if)\b", _before_reset)
                            or re.search(r"\bcfg\s*!\s*\(", _before_reset)
                        )
                    )
                    if _bracketed:
                        start = ext_start
                    pair = None if _bracketed else _last_closed_brace_pair(ext_seg)
                    if pair is not None:
                        _open, _close = pair
                        _after = ext_seg[_close + 1 :].strip()
                        _before = ext_seg[:_open]
                        _continuation = (
                            not _after
                            or _after[0] in ".([<+-*/%&|^!<>)=],?"
                            or _after.startswith("::")
                            or re.match(r"(?:is|as|in|&&|\|\|)\b", _after)
                        )
                        # Sibling bound: when the current header carries
                        # its own keyword after the last closed sibling
                        # block in the extended segment, extend only to
                        # that header — a closed sibling loop/else must
                        # not leak its introducer into this segment.
                        _head_start = 0
                        _stack: list[int] = []
                        _k = 0
                        while _k < len(_before):
                            if _before[_k] == "'":
                                _m = _CHAR_LIT_RE.match(_before, _k)
                                if _m:
                                    _k = _m.end()
                                    continue
                            if _before[_k] == "{":
                                _stack.append(_k)
                            elif _before[_k] == "}" and _stack:
                                _open_k = _stack.pop()
                                # Advance only at sibling-block boundaries:
                                # a depth-0 pair whose interior holds a
                                # `;` and whose close is followed by a new
                                # statement starter (or nothing, at the
                                # current header's brace group). Brace
                                # groups inside the current header
                                # (struct literals, block expressions
                                # continued by `&&`/`.`/`)`) do not
                                # advance, so their keyword governs.
                                _rest = _before[_k + 1 :].lstrip()
                                if (
                                    not _stack
                                    and ";" in _before[_open_k + 1 : _k]
                                    and (
                                        not _rest
                                        or re.match(
                                            r"(?:for|while|loop|else|if|let|return|match"
                                            r"|fn|pub|async|const|unsafe|struct|enum"
                                            r"|impl|use|mod|static|type|move)\b",
                                            _rest,
                                        )
                                    )
                                ):
                                    _head_start = _k + 1
                            _k += 1
                        _head = _before[_head_start:]
                        if _continuation and (
                            re.search(r"\b(?:for|while|loop|else|if)\b", _head)
                            or re.search(r"\bcfg\s*!\s*\(", _head)
                        ):
                            start = ext_start + _head_start
                        elif _continuation and (
                            re.search(r"\b(?:for|while|loop|else|if)\b", _before)
                            or re.search(r"\bcfg\s*!\s*\(", _before)
                        ):
                            start = ext_start
                out.append(text[start:j])
            else:
                depth -= 1
        j -= 1
    return out


def seg_has_closure_pipe(seg: str) -> bool:
    """True when a brace-less closure head sits in this introducer
    segment (pipe pair at expression start; bitwise-or pairs do not
    count)."""
    if "||" in seg:
        return True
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


def stmt_prefix_pipe_governs(prefix: str) -> bool:
    """True when a closure pipe (or logical-or `||`) in a statement
    prefix governs the expression at the end of the prefix: no
    comma at the pipe's nesting depth and no closing bracket past
    it separates the pipe from the end. An earlier eagerly-evaluated
    argument (`invoke(|| 1, execute_batch(DDL))`) does not govern."""
    events: list[tuple[int, int, tuple[int, int, int]]] = []
    i = 0
    pd = bd = cd = 0
    while i < len(prefix):
        ch = prefix[i]
        if ch == "'":
            m = _CHAR_LIT_RE.match(prefix, i)
            if m:
                i = m.end()
                continue
        if ch == "(":
            pd += 1
        elif ch == ")":
            pd -= 1
        elif ch == "[":
            bd += 1
        elif ch == "]":
            bd -= 1
        elif ch == "{":
            cd += 1
        elif ch == "}":
            cd -= 1
        elif ch == "|":
            if prefix.startswith("||", i):
                events.append((i, i + 2, (pd, bd, cd)))
                i += 2
                continue
            m = re.match(r"\|[^|]*\|", prefix[i:])
            if m:
                pbefore = prefix[:i].rstrip()
                is_closure = (
                    not pbefore
                    or re.search(r"\b(?:async(?:\s+move)?|move|return|match)$", pbefore)
                    is not None
                    or pbefore[-1:]
                    in ("(", ",", "=", ";", ":", ">", "[", "{", "!", "&")
                )
                if is_closure:
                    events.append((i, i + m.end(), (pd, bd, cd)))
                i += m.end()
                continue
        i += 1
    for _s, _e, _d in events:
        pd, bd, cd = _d
        governed = True
        j = _e
        while j < len(prefix):
            ch = prefix[j]
            if ch == "'":
                m = _CHAR_LIT_RE.match(prefix, j)
                if m:
                    j = m.end()
                    continue
            if ch == "(":
                pd += 1
            elif ch == ")":
                if (pd, bd, cd) == _d:
                    governed = False
                    break
                pd -= 1
            elif ch == "[":
                bd += 1
            elif ch == "]":
                if (pd, bd, cd) == _d:
                    governed = False
                    break
                bd -= 1
            elif ch == "{":
                cd += 1
            elif ch == "}":
                if (pd, bd, cd) == _d:
                    governed = False
                    break
                cd -= 1
            elif ch in (",", ";") and (pd, bd, cd) == _d:
                governed = False
                break
            j += 1
        if governed:
            return True
    return False


def seg_is_unconditional_block(seg: str) -> bool:
    """False when this introducer segment conditionally gates its block
    (else branch, match arm, loop body, nested fn item, closure body,
    cfg!-gated block, or a literal-`false` if); True otherwise.
    (Version gates and runtime conditions like `if has_column` are
    unconditional for replay purposes.)"""
    if re.search(r"\belse\b", seg) or seg.rstrip().endswith("=>"):
        return False
    if re.search(
        r"(?:^|(?<![A-Za-z0-9_]))\s*(?:return\s+)?"
        r"(?:'[\w]+\s*:\s*)?(?:while|for|loop)\b",
        seg,
    ):
        return False
    if re.search(r"\bcfg\s*!\s*\(", seg):
        return False
    if re.search(r"\bfn\s+(?:r#)?\w+\s*(?:<[^>]*>)?\s*\(", seg):
        return False
    if seg_has_closure_pipe(seg):
        return False
    return not re.search(r"(?:^|[;{}])\s*if\s+false\b", seg)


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
    a governing if stricter than `current_version < N`, or an
    else/match-enclosed dispatch). DDL must live in a dispatched
    migration fn at an unconditionally-evaluated position: helpers never
    splice (their DDL would need call-site guard classification the
    replay cannot model soundly), and DDL inside a
    conditionally-evaluated block (else/match/loop/closure/nested fn/
    literal-false if), a non-dispatched helper, or format!-built DDL
    fails closed instead of replaying silently wrong.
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
    # Char-masked copy (offsets preserved) for stmt_start rfinds: a
    # `';'`/`'}'`/`'\u{3B}'` char literal between a brace-less closure
    # pipe and a dispatch must not truncate the statement prefix.
    _char_masked_dispatch = _mask_char_lits(masked_dispatch)
    mig_calls = list(MIG_CALL_RE.finditer(masked_dispatch))
    ordered = ["run_migrations"] + [m.group(1) for m in mig_calls]
    # Fail closed on dispatch shapes the once-each replay cannot model:
    # duplicates, any return before a dispatch, or a
    # governing if stricter than the fresh-DB `current_version < N`
    # pattern (nested non-governing ifs like `if applied` are fine).
    if len(ordered) != len(set(ordered)):
        print("sql-prepare: duplicate migration dispatch — replay plays each once")
        raise SystemExit(2)
    if mig_calls and re.search(r"\breturn\b", masked_dispatch[: mig_calls[-1].end()]):
        print("sql-prepare: return before migration dispatch is not modeled in replay")
        raise SystemExit(2)
    for mcall in mig_calls:
        for mif in re.finditer(r"\bif\b", masked_dispatch[: mcall.start()]):
            # Block opener = first '{' at paren/bracket depth 0 after
            # the if (braces inside condition parens/brackets — struct
            # literals, closure bodies — are not the block opener).
            cond_end = -1
            _pd = _bd = 0
            for _k in range(mif.end(), mcall.start()):
                _ch = masked_dispatch[_k]
                if _ch == "(":
                    _pd += 1
                elif _ch == ")":
                    _pd -= 1
                elif _ch == "[":
                    _bd += 1
                elif _ch == "]":
                    _bd -= 1
                elif _ch == "{" and _pd == 0 and _bd == 0:
                    cond_end = _k
                    break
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
        # Else/match/loop/closure/nested-fn enclosing blocks are also
        # nonstandard gates: on a fresh DB those paths may never run.
        # Walk every enclosing opener (a nested version gate inside an
        # else block still sits in the else branch); the outermost
        # opener is run_migrations' own body.
        for seg in enclosing_seg_backs(masked_dispatch, mcall.start())[:-1]:
            if not seg_is_unconditional_block(seg):
                print(
                    "sql-prepare: dispatch call enclosed by else/match/loop/"
                    "closure/nested-fn — replay models only "
                    "`current_version < N` gates"
                )
                raise SystemExit(2)
        stmt_start = (
            max(
                _char_masked_dispatch.rfind(";", 0, mcall.start()),
                _char_masked_dispatch.rfind("{", 0, mcall.start()),
                _char_masked_dispatch.rfind("}", 0, mcall.start()),
            )
            + 1
        )
        if stmt_prefix_pipe_governs(masked_dispatch[stmt_start : mcall.start()]):
            print(
                "sql-prepare: dispatch call inside a brace-less closure — "
                "replay models only `current_version < N` gates"
            )
            raise SystemExit(2)

    # macro_rules! bodies are brace-less macro definitions: DDL/dispatch
    # text inside a definition would read unconditional to the
    # enclosure scan and replay phantom schema. Fail closed on any
    # macro_rules! in a replayed span (run_migrations or a dispatched
    # fn); mentions in comments/strings are masked out.
    for _name in ordered:
        if _name not in spans:
            continue
        _s, _e = spans[_name]
        _span_masked = mask_non_code("\n".join(mig.splitlines()[_s:_e]))
        if re.search(r"\bmacro_rules\s*!(?!=)", _span_masked):
            print(
                f"sql-prepare: macro_rules! in {_name} span — "
                "replay cannot model macro bodies"
            )
            raise SystemExit(2)

    def replay_body(name: str) -> None:
        s, e = spans[name]
        body = "\n".join(mig.splitlines()[s:e])
        for _m in FORMAT_DDL_RE.finditer(_blank_comments(body)):
            lit = next((g for g in _m.groups()[1:] if g is not None), "")
            if DDL_RE.match(lstrip_sql_comments(lit)) or re.search(
                r"\b(CREATE|ALTER|DROP|TABLE|INDEX)\b", lit
            ):
                print(f"sql-prepare: dynamic DDL in {name} — inline it for replay")
                raise SystemExit(2)
        # Literal DDL only, in textual order. Helper calls do not
        # splice: DDL must live in a dispatched migration fn (see the
        # non-dispatched-helper check below). A literal inside a
        # conditionally-evaluated block (else/match/loop/closure/
        # nested fn/literal-false if) fails closed: replaying it
        # unconditionally could invent schema production never creates.
        masked_body = mask_non_code(body)
        # Char-masked copy (offsets preserved) for stmt_start rfinds,
        # as at the dispatch site above.
        _char_masked_body = _mask_char_lits(masked_body)
        for _off, content in lex_strings(body):
            if any(
                DDL_RE.match(lstrip_sql_comments(st))
                for st in split_statements(content)
            ):
                stmt_start = (
                    max(
                        _char_masked_body.rfind(";", 0, _off),
                        _char_masked_body.rfind("{", 0, _off),
                        _char_masked_body.rfind("}", 0, _off),
                    )
                    + 1
                )
                conditionally_enclosed = stmt_prefix_pipe_governs(
                    masked_body[stmt_start:_off]
                ) or any(
                    not seg_is_unconditional_block(seg)
                    for seg in enclosing_seg_backs(masked_body, _off)[:-1]
                )
                if conditionally_enclosed:
                    print(
                        f"sql-prepare: DDL literal in conditionally-evaluated "
                        f"block in {name} — inline it at fn top level for replay"
                    )
                    raise SystemExit(2)
                try:
                    conn.executescript(content)
                except sqlite3.Error as err:
                    print(
                        f"sql-prepare: schema replay failed in {name}: {err}\n---\n{content[:400]}"
                    )
                    raise SystemExit(2)

    seen: set[str] = set()
    for name in ordered:
        if name in seen:
            continue
        seen.add(name)
        if name not in spans:
            print(f"sql-prepare: dispatched {name} has no fn span")
            raise SystemExit(2)
        replay_body(name)
    # Any DDL literal outside a dispatched span (helpers, impl methods,
    # nested items, module blocks) fails closed: replay only covers
    # dispatched fns, so anything else would silently miss schema.
    dispatched_lines: set[int] = set()
    for _name in seen:
        _s, _e = spans[_name]
        dispatched_lines.update(range(_s, _e))
    for _off, content in lex_strings(mig):
        _lineno0 = mig.count("\n", 0, _off)
        if in_test(_lineno0) or _lineno0 in dispatched_lines:
            continue
        _is_ddl = any(
            DDL_RE.match(lstrip_sql_comments(st)) for st in split_statements(content)
        )
        _is_dyn = in_format_macro(mig, _off) and re.search(
            r"\b(CREATE|ALTER|DROP|TABLE|INDEX)\b", content
        )
        if _is_ddl or _is_dyn:
            print(
                "sql-prepare: DDL outside a dispatched migration fn — "
                "inline it into its version"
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
    # Inline-batch pin: a DROP INDEX-first batch written directly in a
    # dispatched migration replays (the survey_use_id rebuild shape —
    # helpers no longer splice; DDL in a non-dispatched helper fails
    # closed below).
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
        "inline DROP INDEX-first batch replays (guarded column)",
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
    check("non-dispatched helper DDL fails closed", unreachable_ok)
    # Lexer coverage pins: br#/cr# raw literals lex verbatim and mask
    # keeps following code visible; fn_spans covers the qualified
    # forms; turbofish migration calls scan whole.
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
    # must not make the literal invisible to replay.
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
            '    conn.execute_batch("CREATE TABLE IF NOT EXISTS aux2 (v TEXT);")?;\n'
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
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=(
                "fn run_migrations(conn: &Connection) -> Result<()> {\n"
                "    if current_version < 60 { migration_v60_x(conn)?; }"
                " else { let _ = 1;"
                " if current_version < 112 { migration_v112_x(conn)?; } }\n"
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
        nested_else_ok = False
    except SystemExit as exc:
        nested_else_ok = exc.code == 2
    check("nested gate inside else dispatch fails closed", nested_else_ok)
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=(
                "fn run_migrations(conn: &Connection) -> Result<()> {\n"
                "    if ready(Flag { on: true }) { migration_v60_x(conn)?; }\n"
                "    Ok(())\n"
                "}\n"
                "fn migration_v60_x(conn: &Connection) -> Result<()> {\n"
                '    conn.execute_batch("CREATE TABLE IF NOT EXISTS aux (v TEXT);")?;\n'
                "    Ok(())\n"
                "}\n"
            ),
            include_app_defs=False,
        )
        cond_brace_ok = False
    except SystemExit as exc:
        cond_brace_ok = exc.code == 2
    check("struct-brace condition dispatch fails closed", cond_brace_ok)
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
    # Padded else: the enclosure scan must not stop at a fixed window.
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=(
                "fn run_migrations(conn: &Connection) -> Result<()> {\n"
                "    if current_version < 60 { migration_v60_x(conn)?; }"
                " else" + " " * 90 + "{ migration_v112_x(conn)?; }\n"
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
        padded_else_ok = False
    except SystemExit as exc:
        padded_else_ok = exc.code == 2
    check("padded-else dispatch fails closed", padded_else_ok)
    # Loop-enclosed dispatch fails closed.
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=(
                "fn run_migrations(conn: &Connection) -> Result<()> {\n"
                "    while false { migration_v60_x(conn)?; }\n"
                "    Ok(())\n"
                "}\n"
                "fn migration_v60_x(conn: &Connection) -> Result<()> {\n"
                '    conn.execute_batch("CREATE TABLE IF NOT EXISTS aux (v TEXT);")?;\n'
                "    Ok(())\n"
                "}\n"
            ),
            include_app_defs=False,
        )
        loop_dispatch_ok = False
    except SystemExit as exc:
        loop_dispatch_ok = exc.code == 2
    check("loop-enclosed dispatch fails closed", loop_dispatch_ok)
    # DDL literal inside a nested fn in a dispatched fn fails closed.
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=(
                "fn run_migrations(conn: &Connection) -> Result<()> {\n"
                "    migration_v60_x(conn)?;\n"
                "    Ok(())\n"
                "}\n"
                "fn migration_v60_x(conn: &Connection) -> Result<()> {\n"
                "    fn inner(c: &Connection) -> Result<()> {\n"
                '        c.execute_batch("CREATE TABLE ghost (v TEXT);")?;\n'
                "        Ok(())\n"
                "    }\n"
                "    Ok(())\n"
                "}\n"
            ),
            include_app_defs=False,
        )
        nested_ddl_ok = False
    except SystemExit as exc:
        nested_ddl_ok = exc.code == 2
    check("DDL in nested fn inside dispatched fn fails closed", nested_ddl_ok)
    # DDL in an impl-method helper (invisible to col-0 fn_spans) still
    # fails closed via the whole-file literal scan.
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=(
                "fn run_migrations(conn: &Connection) -> Result<()> {\n"
                "    migration_v60_x(conn)?;\n"
                "    Ok(())\n"
                "}\n"
                "fn migration_v60_x(conn: &Connection) -> Result<()> {\n"
                '    conn.execute_batch("CREATE TABLE aux (v TEXT);")?;\n'
                "    Ok(())\n"
                "}\n"
                "struct H;\n"
                "impl H {\n"
                "    fn helper(c: &Connection) -> Result<()> {\n"
                '        c.execute_batch("CREATE TABLE ghost (v TEXT);")?;\n'
                "        Ok(())\n"
                "    }\n"
                "}\n"
            ),
            include_app_defs=False,
        )
        impl_ddl_ok = False
    except SystemExit as exc:
        impl_ddl_ok = exc.code == 2
    check("DDL in impl-method helper fails closed", impl_ddl_ok)
    # format! DDL hidden behind a leading placeholder fails closed.
    try:
        build_schema(
            sqlite3.connect(":memory:"),
            include_tests=False,
            mig_text=(
                "fn run_migrations(conn: &Connection) -> Result<()> {\n"
                "    migration_v60_x(conn)?;\n"
                "    Ok(())\n"
                "}\n"
                "fn migration_v60_x(conn: &Connection) -> Result<()> {\n"
                '    conn.execute_batch(&format!("{} TABLE dyn1 (v TEXT);", "CREATE"))?;\n'
                "    Ok(())\n"
                "}\n"
            ),
            include_app_defs=False,
        )
        fmt_dyn_ok = False
    except SystemExit as exc:
        fmt_dyn_ok = exc.code == 2
    check("placeholder-led format! DDL fails closed", fmt_dyn_ok)
    # First-statement runtime-if DDL (the inline-query guard-if shape)
    # replays: its segment must not inherit the fn header.
    first_if_conn = sqlite3.connect(":memory:")
    build_schema(
        first_if_conn,
        include_tests=False,
        mig_text=(
            "fn run_migrations(conn: &Connection) -> Result<()> {\n"
            "    migration_v60_x(conn)?;\n"
            "    Ok(())\n"
            "}\n"
            "fn migration_v60_x(conn: &Connection) -> Result<()> {\n"
            "    if has_table(conn)? {\n"
            '        conn.execute_batch("CREATE TABLE aux (v TEXT);")?;\n'
            "    }\n"
            "    Ok(())\n"
            "}\n"
        ),
        include_app_defs=False,
    )
    first_if_tables = {
        r[0]
        for r in first_if_conn.execute(
            "SELECT name FROM sqlite_schema WHERE type = 'table'"
        )
    }
    check("first-statement runtime-if DDL replays", "aux" in first_if_tables)

    def replay_fails(mig_text: str) -> bool:
        try:
            build_schema(
                sqlite3.connect(":memory:"),
                include_tests=False,
                mig_text=mig_text,
                include_app_defs=False,
            )
        except SystemExit as exc:
            return exc.code == 2
        return False

    def tables_of(mig_text: str) -> set[str]:
        _conn = sqlite3.connect(":memory:")
        build_schema(
            _conn, include_tests=False, mig_text=mig_text, include_app_defs=False
        )
        return {
            r[0]
            for r in _conn.execute(
                "SELECT name FROM sqlite_schema WHERE type = 'table'"
            )
        }

    def mig_wrap(run_body: str, v60_body: str) -> str:
        return (
            "fn run_migrations(conn: &Connection) -> Result<()> {\n"
            + run_body
            + "\n    Ok(())\n}\n"
            + "fn migration_v60_x(conn: &Connection) -> Result<()> {\n"
            + v60_body
            + "\n    Ok(())\n}\n"
        )

    _ddl_aux = 'conn.execute_batch("CREATE TABLE aux (v TEXT);")?;'
    _ddl_ghost = 'conn.execute_batch("CREATE TABLE ghost (v TEXT);")?;'
    # Shape 1 (header-brace truncation): a struct literal in a loop or
    # else-if header must not hide the introducer from the enclosure
    # scan; DDL/dispatch inside such blocks fails closed.
    check(
        "header-brace for-loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in Flag { on: true }.iter() {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "header-brace else-if DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if ready(conn) { let _ = 1; }"
                " else if Flag { on: true }.on {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "header-brace for-loop dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    for _x in Flag { on: true }.iter() { migration_v60_x(conn)?; }",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "struct-condition runtime-if DDL replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if Flag { on: true }.on {\n        " + _ddl_aux + "\n    }",
            )
        ),
    )
    # Shape 2 (closure-pipe position): a pipe governs only the
    # expression after it at its own nesting depth; an earlier eager
    # argument (`invoke(|| 1, execute_batch(DDL))`) replays, a DDL as
    # the closure body fails closed.
    check(
        "brace-less closure-body DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(|| " + _ddl_ghost + ");",
            )
        ),
    )
    check(
        "earlier eager closure-arg DDL replays",
        {"aux", "aux2"}
        <= tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(|| 1, " + _ddl_aux + ");\n"
                '    invoke(a || b, conn.execute_batch("CREATE TABLE aux2 (v TEXT);")?);',
            )
        ),
    )
    check(
        "brace-less closure-body dispatch fails closed",
        replay_fails(
            mig_wrap("    invoke(|| migration_v60_x(conn)?);", "    " + _ddl_aux)
        ),
    )
    check(
        "earlier eager closure-arg dispatch replays",
        "aux"
        in tables_of(
            mig_wrap("    invoke(|| 1, migration_v60_x(conn)?);", "    " + _ddl_aux)
        ),
    )
    # Shape 3 (macro_rules! bodies): a definition in a replayed span
    # fails closed; a comment mention (masked) does not.
    check(
        "macro_rules! in dispatched fn fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    macro_rules! make_it { () => (" + _ddl_ghost + ") }\n"
                "    make_it!();",
            )
        ),
    )
    check(
        "macro_rules! in run_migrations span fails closed",
        replay_fails(
            mig_wrap(
                "    macro_rules! make_it { () => (()) }\n    migration_v60_x(conn)?;",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "macro_rules! comment mention replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    // macro_rules! is not defined here\n    " + _ddl_aux,
            )
        ),
    )
    # Shape 4 (cfg! gates): DDL inside a cfg!-gated block fails
    # closed; DDL after a closed cfg! block is not enclosed by it.
    check(
        "cfg!-gated DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    if cfg!(feature = "x") {\n        ' + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "DDL after closed cfg! block replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    if cfg!(feature = "x") { let _ = 1; }\n    ' + _ddl_aux,
            )
        ),
    )
    # Header-brace argument closers (B-review probes): a struct
    # literal used as a call/index argument, or followed by `,`/`?`/
    # `::`, must not hide the introducer either.
    check(
        "header-brace call-arg for-loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in items(Flag { on: true }) {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "header-brace call-arg else-if DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if ready(conn) { let _ = 1; }"
                " else if check(Flag { on: true }) {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "header-brace index-arg for-loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in arr[Flag { on: true }].iter() {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "header-brace comma-arg for-loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in zip(Flag { on: true }, xs) {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "header-brace call-arg while DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    while check(Flag { on: true }) {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "header-brace question-continuation DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in Flag { on: true }?.iter() {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "header-brace turbofish-continuation DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    while Flag { on: true }::check() {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "call-arg struct-condition runtime-if DDL replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if check(Flag { on: true }) {\n        " + _ddl_aux + "\n    }",
            )
        ),
    )
    # Sibling bound: a closed sibling loop (no intervening `;`) must
    # not leak its introducer into a following struct-condition
    # runtime-if header.
    check(
        "sibling loop before struct runtime-if DDL replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in xs { let _ = 1; }\n"
                "    if Flag { on: true }.on {\n        " + _ddl_aux + "\n    }",
            )
        ),
    )
    # Char-literal headers (B-review probes): a `';'`/`'}'` literal in
    # a loop/while/else-if header must not truncate the backward
    # extension scan past the introducer. The `'x'` control (no scan
    # hazard) already failed closed and stays pinned.
    check(
        "semicolon char-literal for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in items(';') {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "brace char-literal while-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    while check('}') {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "semicolon char-literal else-if DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if ready(conn) { let _ = 1; }"
                " else if check(';') {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "semicolon char-literal for-header dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    for _x in items(';') { migration_v60_x(conn)?; }",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "x char-literal for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in items('x') {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    # Sibling bound at two-group headers: a sibling block boundary
    # (interior `;`) advances `_head_start`, brace groups inside the
    # current header do not — a two-group runtime-if after a sibling
    # replays, two-group loop/else-if headers still fail closed.
    check(
        "sibling before two-group runtime-if DDL replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in xs { let _ = 1; }\n"
                "    if check(Flag { on: true }) && Other { on: true }.on {\n        "
                + _ddl_aux
                + "\n    }",
            )
        ),
    )
    check(
        "sibling before two-group for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in xs { let _ = 1; }\n"
                "    for _y in zip(Flag { on: true }, Other { on: true }) {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "sibling before two-group else-if DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if ready(conn) { let _ = 1; }"
                " else if check(Flag { on: true }) && Other { on: true }.on {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    # Unicode-escape char literals (B v3 review): `'\u{7B}'`/`'\u{3B}'`
    # carry literal brace/`;` bytes in source and must lex/mask as one
    # char literal at both the DDL and dispatch sites. Hex escapes
    # (`'\x7B'`) hold no brace/`;` bytes in source and already fail
    # closed (preservation control).
    check(
        "unicode-escape brace char-literal for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in items('\\u{7B}') {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "unicode-escape semicolon char-literal for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in items('\\u{3B}') {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "unicode-escape brace char-literal for-header dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    for _x in items('\\u{7B}') { migration_v60_x(conn)?; }",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "unicode-escape semicolon char-literal for-header dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    for _x in items('\\u{3B}') { migration_v60_x(conn)?; }",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "hex-escape char-literal for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in items('\\x7B') {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    # Underscore unicode escapes (B v4 review): the Rust grammar
    # permits underscores after the first hex digit (`\u{3_B}`,
    # `\u{7B_}`), and those literals still carry brace/`;` bytes.
    check(
        "unicode-escape underscore semicolon char-literal for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in items('\\u{3_B}') {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "unicode-escape underscore semicolon char-literal for-header dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    for _x in items('\\u{3_B}') { migration_v60_x(conn)?; }",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "unicode-escape underscore brace char-literal for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in items('\\u{7B_}') {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "unicode-escape underscore brace char-literal for-header dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    for _x in items('\\u{7B_}') { migration_v60_x(conn)?; }",
                "    " + _ddl_aux,
            )
        ),
    )
    # Bracketed semicolons (red-team probes): a `;` inside a [] group
    # in a header (turbofish array type, array repeat in an index,
    # typed closure param) must not truncate the enclosure segment.
    check(
        "turbofish array-type for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in foo::<[u8; 3]>().iter() {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "array-repeat index for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in table[[0; 3]].iter() {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "typed closure-param for-header DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in v.iter().map(|x: [u8; 3]| trust(x)) {\n        "
                + _ddl_ghost
                + "\n    }",
            )
        ),
    )
    check(
        "turbofish array-type for-header dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    for _x in foo::<[u8; 3]>().iter() { migration_v60_x(conn)?; }",
                "    " + _ddl_aux,
            )
        ),
    )
    # Spaced macro_rules bang (red-team probes): whitespace/newline
    # (comments are blanked to spaces in masked text) between the
    # macro_rules token and the bang must not bypass the span guard.
    check(
        "spaced macro_rules in dispatched fn fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    macro_rules ! make_it { () => (" + _ddl_ghost + ") }\n"
                "    make_it!();",
            )
        ),
    )
    check(
        "newline macro_rules in dispatched fn fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    macro_rules\n    ! make_it { () => (" + _ddl_ghost + ") }\n"
                "    make_it!();",
            )
        ),
    )
    check(
        "spaced macro_rules in run_migrations span fails closed",
        replay_fails(
            mig_wrap(
                "    macro_rules ! make_it { () => (()) }\n    migration_v60_x(conn)?;",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "newline macro_rules in run_migrations span fails closed",
        replay_fails(
            mig_wrap(
                "    macro_rules\n    ! make_it { () => (()) }\n"
                "    migration_v60_x(conn)?;",
                "    " + _ddl_aux,
            )
        ),
    )
    # Spaced cfg bang (same class): whitespace/newline between cfg
    # and the bang must still gate DDL.
    check(
        "spaced cfg bang DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    if cfg !(feature = "x") {\n        ' + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "newline cfg bang DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    if cfg\n    !(feature = "x") {\n        ' + _ddl_ghost + "\n    }",
            )
        ),
    )
    # macro_rules comparison (B v6 review): a variable named
    # macro_rules compared with != is valid code and must replay;
    # definition forms (glued/spaced/newline) still fail closed.
    check(
        "macro_rules comparison in dispatched fn replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _probe = macro_rules != other;\n    " + _ddl_aux,
            )
        ),
    )
    check(
        "macro_rules comparison in run_migrations span replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    let _probe = macro_rules != other;\n    migration_v60_x(conn)?;",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "macro_rules string mention replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    let _s = "macro_rules!";\n    ' + _ddl_aux,
            )
        ),
    )
    # Char-literal truncation of the statement prefix (red-team
    # round 2): a `';'`/`'}'`/`'\u{7C}'` literal between a brace-less
    # closure pipe and the DDL/call must not hide the governing pipe.
    check(
        "semicolon char-literal between closure pipe and DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(|| foo(';', " + _ddl_ghost + "));",
            )
        ),
    )
    check(
        "brace char-literal between closure pipe and DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(|| foo('}', " + _ddl_ghost + "));",
            )
        ),
    )
    check(
        "pipe-codepoint char-literal between closure pipe and DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(|| foo('\\u{7C}', " + _ddl_ghost + "));",
            )
        ),
    )
    check(
        "x char-literal between closure pipe and DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(|| foo('x', " + _ddl_ghost + "));",
            )
        ),
    )
    check(
        "semicolon char-literal between closure pipe and dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    invoke(|| foo(';', migration_v60_x(conn)?));",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "brace char-literal between closure pipe and dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    invoke(|| foo('}', migration_v60_x(conn)?));",
                "    " + _ddl_aux,
            )
        ),
    )
    # _head_start bound: a current-header block-expression pair (close
    # followed by a continuation, not a statement starter) must not
    # advance past a sibling boundary into the header keyword.
    check(
        "sibling before block-expr runtime-if DDL replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    for _x in xs { let _ = 1; }\n"
                "    if check({ let _y = 1; other }) && Flag { on: true }.on {\n        "
                + _ddl_aux
                + "\n    }",
            )
        ),
    )
    # Labelled/returned loops (red-team round 3): a label prefix
    # (`'outer: for ...`) or return prefix before the loop keyword
    # must not defeat the loop anchor. The anchor stays at segment
    # start or after `;`/`{`/`}` — arbitrary preceding identifiers
    # (a `loop_value` condition) do not match.
    check(
        "labelled for DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    'outer: for _x in xs {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "labelled while DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    'outer: while ready() {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "labelled loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    'outer: loop {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "return labelled loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    return 'outer: loop {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "labelled for dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    'outer: for _x in xs { migration_v60_x(conn)?; }",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "loop-named condition runtime-if DDL replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if loop_value {\n        " + _ddl_aux + "\n    }",
            )
        ),
    )
    # format! token grammar (red-team round 3): raw-string first
    # arguments and a comment between the bang and the paren must
    # not evade the dynamic-DDL fail-closed check.
    check(
        "raw-string format! DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    conn.execute_batch(&format!(r"CREATE TABLE ghost (v TEXT);"));',
            )
        ),
    )
    check(
        "raw-hash-string format! DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    conn.execute_batch(&format!(r#"CREATE TABLE ghost (v TEXT);"#));',
            )
        ),
    )
    check(
        "comment-gap format! DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    conn.execute_batch(&format!/*x*/("CREATE TABLE ghost (v TEXT);"));',
            )
        ),
    )
    check(
        "raw-string format! DDL in for-loop fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    for _x in xs {\n        conn.execute_batch(&format!(r"CREATE TABLE ghost (v TEXT);"));\n    }',
            )
        ),
    )
    # Spaced-bang / paren-comment format! forms (B v9 review): the
    # same whitespace/comment gap between format and the bang and
    # between the open paren and the string must not evade the
    # dynamic-DDL check.
    check(
        "spaced-bang format! DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    conn.execute_batch(&format !("CREATE TABLE ghost (v TEXT);"));',
            )
        ),
    )
    check(
        "paren-comment format! DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    conn.execute_batch(&format!(/*x*/"CREATE TABLE ghost (v TEXT);"));',
            )
        ),
    )
    check(
        "spaced-bang format! DDL in for-loop fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    for _x in xs {\n        conn.execute_batch(&format !("CREATE TABLE ghost (v TEXT);"));\n    }',
            )
        ),
    )
    check(
        "paren-comment format! DDL in for-loop fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    for _x in xs {\n        conn.execute_batch(&format!(/*x*/"CREATE TABLE ghost (v TEXT);"));\n    }',
            )
        ),
    )
    check(
        "format! comment mention replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    // format! builds dynamic SQL here\n    " + _ddl_aux,
            )
        ),
    )
    check(
        "format! string mention replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    let _s = "format! is dynamic";\n    ' + _ddl_aux,
            )
        ),
    )
    # Assignment-prefixed loops (B v9 review): a single `=` (not
    # `==`/`!=`/`<=`/`>=`) before the loop keyword is an anchor
    # boundary, like `;`/`{`/`}`.
    check(
        "let-assignment for DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = for _x in xs {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "let-assignment while DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = while ready() {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "plain-assignment for DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    _v = for _x in xs {\n        " + _ddl_ghost + "\n    }",
            )
        ),
    )
    check(
        "assignment for dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    let _v = for _x in xs { migration_v60_x(conn)?; }",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "assignment of loop_value in condition replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if (_x = loop_value) {\n        " + _ddl_aux + "\n    }",
            )
        ),
    )
    # Expression-start loop boundaries (B v10 review): paren, bracket,
    # and comma are anchor boundaries like `;`/`{`/`}` and guarded
    # `=`, so a loop used as a call argument (first or later), a
    # parenthesised assignment/return value, or an array element
    # fails closed at both sites. `=>` stays out (brace-less
    # match-arm class, documented in TODO.md dormant appendix "check-sql-prepare.py enclosure-scan residuals").
    check(
        "first-arg loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(for _x in xs {\n        " + _ddl_ghost + "\n    });",
            )
        ),
    )
    check(
        "comma-arg loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(1, for _x in xs {\n        " + _ddl_ghost + "\n    });",
            )
        ),
    )
    check(
        "paren-assignment loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = (for _x in xs {\n        " + _ddl_ghost + "\n    });",
            )
        ),
    )
    check(
        "return-paren loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    return (loop {\n        " + _ddl_ghost + "\n    });",
            )
        ),
    )
    check(
        "array-element loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = [for _x in xs {\n        " + _ddl_ghost + "\n    }];",
            )
        ),
    )
    check(
        "nested-parens loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(((for _x in xs {\n        " + _ddl_ghost + "\n    })));",
            )
        ),
    )
    check(
        "comma-after-paren loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(pair(1, for _x in xs {\n        "
                + _ddl_ghost
                + "\n    }));",
            )
        ),
    )
    check(
        "array-in-call-arg loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke([for _x in xs {\n        " + _ddl_ghost + "\n    }]);",
            )
        ),
    )
    check(
        "call-arg loop dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    invoke(for _x in xs { migration_v60_x(conn)?; });",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "loop_value identifier in call args replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    invoke(loop_value, " + _ddl_aux + ");",
            )
        ),
    )
    # General loop-anchor boundary (red-team round 3): a loop keyword
    # as a whole word at segment start or after any non-identifier
    # character, composed with the optional return/label prefix.
    # Operator/colon-prefixed loop expressions (struct-field colon,
    # `&&`, `!`, unary `-`/`+`/`*`, `==`, `!=`, `<=`) fail closed;
    # identifiers merely containing a keyword (`loop_value`,
    # `for_each`) still replay via the word boundary.
    check(
        "struct-field colon loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _s = Flag { on: for _x in xs {\n        "
                + _ddl_ghost
                + "\n    } };",
            )
        ),
    )
    check(
        "and-and loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = ready() && loop {\n        " + _ddl_ghost + "\n    };",
            )
        ),
    )
    check(
        "bang loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = !loop {\n        " + _ddl_ghost + "\n    };",
            )
        ),
    )
    check(
        "minus loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = -loop {\n        " + _ddl_ghost + "\n    };",
            )
        ),
    )
    check(
        "plus loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = +loop {\n        " + _ddl_ghost + "\n    };",
            )
        ),
    )
    check(
        "star loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = *loop {\n        " + _ddl_ghost + "\n    };",
            )
        ),
    )
    check(
        "eqeq loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = x == loop {\n        " + _ddl_ghost + "\n    };",
            )
        ),
    )
    check(
        "noteq loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = x != loop {\n        " + _ddl_ghost + "\n    };",
            )
        ),
    )
    check(
        "lt-eq loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    let _v = x <= loop {\n        " + _ddl_ghost + "\n    };",
            )
        ),
    )
    check(
        "struct-field colon loop dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    let _s = Flag { on: for _x in xs { migration_v60_x(conn)?; } };",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "and-and loop dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    let _v = ready() && loop { migration_v60_x(conn)?; };",
                "    " + _ddl_aux,
            )
        ),
    )
    # Brace-less match-arm loop bodies now anchor conditional via
    # the general boundary; non-loop arm bodies still replay.
    check(
        "brace-less match-arm loop DDL fails closed",
        replay_fails(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    match x {\n        _ => loop {\n            "
                + _ddl_ghost
                + "\n        }\n    }",
            )
        ),
    )
    check(
        "brace-less match-arm loop dispatch fails closed",
        replay_fails(
            mig_wrap(
                "    match x {\n        _ => loop {\n            migration_v60_x(conn)?;\n        }\n    }",
                "    " + _ddl_aux,
            )
        ),
    )
    check(
        "brace-less match-arm non-loop DDL replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    match x {\n        _ => " + _ddl_aux + "\n    }",
            )
        ),
    )
    check(
        "comparison against loop_value replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if x == loop_value {\n        " + _ddl_aux + "\n    }",
            )
        ),
    )
    check(
        "loop_value struct-field condition replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if Flag { on: loop_value }.on {\n        " + _ddl_aux + "\n    }",
            )
        ),
    )
    check(
        "for_each method-chain condition replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                "    if xs.for_each(tick) {\n        " + _ddl_aux + "\n    }",
            )
        ),
    )
    # Comment-blanked FORMAT search: a format! DDL literal inside a
    # comment no longer matches (comments are blanked before the
    # search); string contents stay visible and still match.
    check(
        "format! DDL literal in comment replays",
        "aux"
        in tables_of(
            mig_wrap(
                "    migration_v60_x(conn)?;",
                '    // format!("CREATE TABLE ghost (v TEXT);")\n    ' + _ddl_aux,
            )
        ),
    )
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
