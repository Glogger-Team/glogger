#!/usr/bin/env python3
"""Path-scoped local Stage A gate: mirror CI's lint path-filter scopes.

Reads the inline `filters: |` block in `.github/workflows/lint.yml` (the
single source of path scopes), classifies the committed branch diff
(`git diff <merge-base(base, HEAD)>..HEAD`), and runs only the slices whose
scope is active plus the always-run slices. Any rust, frontend, or runall
scope (including Rust/frontend manifests and repo config) falls back to
`mise run lint:full`, so Rust tests, clippy, frontend helper tests, and the
rest of the full/CI-parity set still run for those diffs.

Comment-only diff classification: when every changed file that activates a
`rust` or `frontend` heavy scope is comment-only (diff changes only
comments/doc comments; no executable tokens, attributes, or item signatures
changed), the heavy fallback is exempted and the plan stays scoped. Fast
slices for the exempted scope still run (`rust` → `lint:fmt`; `frontend` →
`lint:format` + `lint:typecheck`); only heavy slices are skipped
(`lint:test`, `lint:clippy`, `test:frontend-helpers`). Detection compares
base/HEAD comment-stripped normalized skeletons (newline-preserving
whitespace collapse outside preserved literals). Fail closed to full on:
added/deleted/binary files, unknown extension, ambiguous/unterminated string
or comment constructs, stripped-text mismatch, or `--files` synthetic mode
(no diff content). `runall` scopes never exempt. Other path-matched non-heavy
scopes (review/sql/parity_ipc/watchers/grids) still activate normally.

Empirical fail-closed coverage (2027-01-02 probe of repo `src/`): 19/333
`.vue` files (14 from the conservative `<pre>` fail-closed rule, 3 leading
HTML comments before `<template>`, 1 BOM, 1 one-line script tag) and 0/228
`.ts` files fail closed by design. Coverage above pins the shapes with
injected `git_bytes` fixtures; probe a real comment-only commit end-to-end
when tightening further.

Usage:
  python scripts/lint-scoped.py [--base REF] [--plan] [--files PATH ...]
  python scripts/lint-scoped.py --self-test

`--files` overrides the git diff with an explicit changed-file list (for
synthetic scope checks); `--plan` prints the plan without executing it.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = ROOT / ".github" / "workflows" / "lint.yml"
DEFAULT_BASE = "origin/main"

# Heavy slices skipped on script/docs-only diffs and on comment-only
# .rs/.ts/.vue diffs (fast slices for an exempted scope still run). Any
# remaining rust/frontend/runall scope takes the full fallback instead.
HEAVY_SLICES = ("lint:test", "lint:clippy", "test:frontend-helpers")

# CI scopes that force the full gate locally when any matching heavy file is
# not comment-only; `runall` is never exempted (Cargo/npm manifests are
# matched by these scopes' own filter patterns).
FULL_FALLBACK_SCOPES = ("rust", "frontend", "runall")

# Fast slices that still run when a heavy scope is comment-only exempted.
# Only the heavy slices above are skipped for exempted scopes.
EXEMPTED_SCOPE_COMMANDS: dict[str, tuple[tuple[str, ...], ...]] = {
    "rust": (("mise", "run", "lint:fmt"),),
    "frontend": (
        ("mise", "run", "lint:format"),
        ("mise", "run", "lint:typecheck"),
    ),
}
# CI scopes that always run (ungated CI jobs/steps): run every time.
ALWAYS_COMMANDS = (
    ("mise", "run", "lint:commit"),
    ("mise", "run", "lint:authoring"),
    ("mise", "run", "lint:parity"),
    ("mise", "run", "lint:workflow"),
    ("mise", "run", "lint:constraints"),
)

# CI scope -> local mise slices. `markdown` is built per-run with `--base`.
SCOPE_COMMANDS: dict[str, tuple[tuple[str, ...], ...]] = {
    "ruff": (("mise", "run", "lint:ruff"),),
    "yamllint": (("mise", "run", "lint:yaml"),),
    "actions": (("mise", "run", "lint:yaml"), ("mise", "run", "lint:arbitre")),
    "grids": (("mise", "run", "lint:grids"),),
    "review": (("mise", "run", "lint:review"),),
    "watchers": (("mise", "run", "lint:watchers"),),
    "parity_ipc": (("mise", "run", "lint:parity-ipc"),),
    "sql": (("mise", "run", "lint:sql"),),
    "version_sync": (("mise", "run", "lint:version-sync"),),
    "migration_chain": (("mise", "run", "lint:migrations"),),
    "board_tools": (("mise", "run", "test:board-tools"),),
    "audit": (("mise", "run", "lint:audit"),),
}

EXPECTED_SCOPES = frozenset(
    {
        "ruff",
        "yamllint",
        "actions",
        "markdown",
        "frontend",
        "grids",
        "review",
        "watchers",
        "parity_ipc",
        "sql",
        "version_sync",
        "migration_chain",
        "board_tools",
        "rust",
        "audit",
        "runall",
    }
)

FILTERS_BLOCK_RE = re.compile(r"^(\s*)filters:\s*\|\s*$")
SCOPE_LINE_RE = re.compile(r"^\s*([A-Za-z0-9_]+):\s*(?:#.*)?$")
# Glob features glob_to_regex does not implement: fail closed instead of
# silently mismatching a future CI filter pattern. `#` catches a literal hash
# left after comment stripping; `\` catches YAML/glob backslash escapes.
UNSUPPORTED_GLOB_CHARS = frozenset("!{}[]()+@#\\")


def _quoted_scalar_end(raw: str) -> int | None:
    """Index of the closing quote for a scalar that starts with a quote."""
    quote = raw[0]
    idx = 1
    while idx < len(raw):
        ch = raw[idx]
        if quote == "'" and ch == "'":
            if idx + 1 < len(raw) and raw[idx + 1] == "'":
                idx += 2
                continue
            return idx
        if quote == '"' and ch == "\\":
            idx += 2
            continue
        if ch == quote:
            return idx
        idx += 1
    return None


def strip_inline_comment(raw: str) -> str:
    """Strip an unquoted YAML inline comment (` #...`) from a pattern line.

    Quotes delimit only when the scalar starts with one: a plain scalar's
    apostrophe is literal, and inside single quotes `''` escapes a quote.
    """
    if raw[:1] in ("'", '"'):
        end = _quoted_scalar_end(raw)
        if end is None:
            return raw.strip()
        tail = raw[end + 1 :]
        if not tail.strip():
            return raw[: end + 1]
        if tail[:1].isspace() and tail.lstrip().startswith("#"):
            return raw[: end + 1]
        return raw.strip()
    for idx, ch in enumerate(raw):
        if ch == "#" and idx > 0 and raw[idx - 1].isspace():
            return raw[:idx].rstrip()
    return raw.strip()


@dataclass
class Plan:
    mode: str  # "scoped" | "full"
    base: str
    files: list[str]
    active_scopes: set[str]
    all_scopes: set[str]
    commands: list[list[str]]
    reason: str
    exempted_scopes: set[str] = field(default_factory=set)


def parse_ci_filters(workflow_text: str) -> dict[str, list[str]]:
    """Parse the inline `filters: |` block from the workflow (fail closed)."""
    lines = workflow_text.splitlines()
    start = None
    base_indent = 0
    for idx, line in enumerate(lines):
        match = FILTERS_BLOCK_RE.match(line)
        if match:
            start = idx + 1
            base_indent = len(match.group(1))
            break
    if start is None:
        raise ValueError(f"no inline `filters: |` block in {WORKFLOW.name}")
    block: list[str] = []
    for line in lines[start:]:
        if not line.strip():
            block.append(line)
            continue
        if len(line) - len(line.lstrip(" ")) <= base_indent:
            break
        block.append(line)
    content = [
        line for line in block if line.strip() and not line.strip().startswith("#")
    ]
    if not content:
        raise ValueError("path filter block is empty")
    filters: dict[str, list[str]] = {}
    current: str | None = None
    for line in content:
        stripped = line.strip()
        if stripped.startswith("- "):
            if current is None:
                raise ValueError(f"filter pattern before scope name: {stripped}")
            raw = strip_inline_comment(stripped[2:].strip())
            if raw[:1] in ("'", '"'):
                quote = raw[0]
                if _quoted_scalar_end(raw) != len(raw) - 1:
                    raise ValueError(
                        f"malformed quoted CI filter pattern {raw!r} "
                        "(update lint-scoped.py)"
                    )
                raw = raw[1:-1]
                if quote == "'":
                    raw = raw.replace("''", "'")
            if "\\" in raw:
                raise ValueError(
                    f"unsupported backslash escape in CI filter pattern {raw!r} "
                    "(update lint-scoped.py)"
                )
            if not raw:
                raise ValueError(f"empty filter pattern under {current}")
            if any(ch in UNSUPPORTED_GLOB_CHARS for ch in raw):
                raise ValueError(
                    f"unsupported glob syntax in CI filter pattern {raw!r} "
                    "(update lint-scoped.py)"
                )
            filters[current].append(raw)
            continue
        match = SCOPE_LINE_RE.match(line)
        if not match:
            raise ValueError(f"unrecognized filter line: {stripped}")
        current = match.group(1)
        if current in filters:
            raise ValueError(f"duplicate filter scope: {current}")
        filters[current] = []
    if not filters:
        raise ValueError("path filter block has no scopes")
    empty = [scope for scope, patterns in filters.items() if not patterns]
    if empty:
        raise ValueError(f"filter scope(s) without patterns: {', '.join(empty)}")
    return filters


def glob_to_regex(pattern: str) -> re.Pattern[str]:
    """Translate a paths-filter glob (globstar aware, path-segment `/`)."""
    out = ["^"]
    i = 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out.append("(?:.*/)?")
            i += 3
        elif pattern.startswith("**", i):
            out.append(".*")
            i += 2
        elif pattern[i] == "*":
            out.append("[^/]*")
            i += 1
        elif pattern[i] == "?":
            out.append("[^/]")
            i += 1
        else:
            out.append(re.escape(pattern[i]))
            i += 1
    out.append("$")
    return re.compile("".join(out))


def compute_active_scopes(filters: dict[str, list[str]], files: list[str]) -> set[str]:
    compiled = {
        scope: [glob_to_regex(pattern) for pattern in patterns]
        for scope, patterns in filters.items()
    }
    return {
        scope
        for scope, regexes in compiled.items()
        if any(regex.match(path) for path in files for regex in regexes)
    }


def _scope_commands(scope: str, base: str) -> list[list[str]]:
    if scope == "markdown":
        return [
            [
                "mise",
                "exec",
                "--",
                "python",
                "scripts/lint-markdown-changed.py",
                "--base",
                base,
            ]
        ]
    return [list(cmd) for cmd in SCOPE_COMMANDS[scope]]


def exempted_heavy_scopes(
    filters: dict[str, list[str]],
    files: list[str],
    active_scopes: set[str],
    comment_only: frozenset[str],
) -> set[str]:
    """Heavy scopes whose matching changed files are all comment-only.

    `runall` is never exempted. Callers still fail closed when a remaining
    heavy scope or an unmapped scope is active.
    """
    heavy = active_scopes & (set(FULL_FALLBACK_SCOPES) - {"runall"})
    exempted: set[str] = set()
    if not heavy or not comment_only:
        return exempted
    compiled = {
        scope: [glob_to_regex(pattern) for pattern in filters.get(scope, [])]
        for scope in heavy
    }
    for scope in sorted(heavy):
        matching = [
            path
            for path in files
            if any(regex.match(path) for regex in compiled[scope])
        ]
        if matching and all(path in comment_only for path in matching):
            exempted.add(scope)
    return exempted


def build_plan(
    filters: dict[str, list[str]],
    files: list[str],
    base: str,
    *,
    comment_only: frozenset[str] = frozenset(),
) -> Plan:
    all_scopes = set(filters)
    active = compute_active_scopes(filters, files)
    exempted = exempted_heavy_scopes(filters, files, active, comment_only)
    heavy = sorted((active & set(FULL_FALLBACK_SCOPES)) - exempted)
    if heavy:
        return Plan(
            mode="full",
            base=base,
            files=list(files),
            active_scopes=all_scopes,
            all_scopes=all_scopes,
            commands=[["mise", "run", "lint:full"]],
            reason=", ".join(heavy),
        )
    effective_active = active - exempted
    unknown = effective_active - set(SCOPE_COMMANDS) - {"markdown"}
    if unknown:
        raise ValueError(f"unmapped CI scope(s): {', '.join(sorted(unknown))}")
    commands: list[list[str]] = []
    seen: set[tuple[str, ...]] = set()
    for cmd in ALWAYS_COMMANDS:
        key = tuple(cmd)
        if key not in seen:
            seen.add(key)
            commands.append(list(cmd))
    for scope in sorted(effective_active):
        for cmd in _scope_commands(scope, base):
            key = tuple(cmd)
            if key not in seen:
                seen.add(key)
                commands.append(cmd)
    for scope in sorted(exempted):
        for cmd in EXEMPTED_SCOPE_COMMANDS.get(scope, ()):
            key = tuple(cmd)
            if key not in seen:
                seen.add(key)
                commands.append(list(cmd))
    reason = "script/docs-only scopes"
    if exempted:
        reason = (
            "comment-only diff (exempted heavy slices for "
            + ", ".join(sorted(exempted))
            + "; fast slices still run)"
        )
    return Plan(
        mode="scoped",
        base=base,
        files=list(files),
        active_scopes=effective_active,
        all_scopes=all_scopes,
        commands=commands,
        reason=reason,
        exempted_scopes=exempted,
    )


def format_report(plan: Plan) -> str:
    ran = ", ".join(sorted(plan.active_scopes)) or "(none)"
    skipped = (
        ", ".join(sorted(plan.all_scopes - plan.active_scopes - plan.exempted_scopes))
        or "(none)"
    )
    lines = [
        (
            f"lint-scoped: mode: {plan.mode} (base {plan.base}; "
            f"{len(plan.files)} changed file(s))"
        ),
        f"lint-scoped: scopes ran: {ran}",
        f"lint-scoped: scopes skipped: {skipped}",
    ]
    if plan.exempted_scopes:
        lines.append(
            "lint-scoped: comment-only exempted heavy slices for scopes: "
            + ", ".join(sorted(plan.exempted_scopes))
            + " (fast slices still run)"
        )
    if plan.mode == "full":
        lines.append(f"lint-scoped: full fallback triggered by: {plan.reason}")
        lines.append("lint-scoped: skipped heavy slices: (none; full gate)")
    else:
        lines.append(f"lint-scoped: skipped heavy slices: {', '.join(HEAVY_SLICES)}")
    return "\n".join(lines)


def run_command(cmd: list[str]) -> int:
    proc = subprocess.run(cmd, cwd=ROOT, check=False)
    return proc.returncode


def run_plan(plan: Plan, runner=run_command, out=print) -> int:
    out(format_report(plan))
    for cmd in plan.commands:
        out(f"lint-scoped: run: {' '.join(cmd)}")
        rc = runner(cmd)
        if rc != 0:
            print(
                f"lint-scoped: command failed (exit {rc}): {' '.join(cmd)}",
                file=sys.stderr,
            )
            return rc
    out(f"lint-scoped: PASS ({len(plan.commands)} command(s), mode {plan.mode})")
    return 0


def git_output(args: list[str]) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["git", *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )


def git_output_bytes(args: list[str]) -> subprocess.CompletedProcess[bytes]:
    return subprocess.run(
        ["git", *args],
        cwd=ROOT,
        capture_output=True,
        check=False,
    )


def parse_nul_paths(raw: bytes) -> list[str]:
    """Decode `git diff -z` output: raw NUL-delimited paths, no quoting."""
    return [
        part.decode("utf-8", "surrogateescape") for part in raw.split(b"\0") if part
    ]


# --- comment-only diff classification ---------------------------------------
# Compares base/target blobs with comment tokens stripped. Conservative: any
# ambiguity, unknown extension, binary, add/delete, or parse failure means
# "not comment-only" (full fallback). runall is never exempted by callers.

_COMMENT_STRIP_LANG: dict[str, str] = {
    ".rs": "rust",
    ".ts": "js",
    # .tsx/.jsx intentionally omitted: JS stripper cannot distinguish JSX text
    # from code, so `//` in JSX text would be stripped (fail-open). Fail closed.
    ".js": "js",
    ".mjs": "js",
    ".cjs": "js",
    ".mts": "js",
    ".cts": "js",
    ".vue": "vue",
}


def git_blob_bytes(
    rev: str,
    path: str,
    *,
    git_bytes=git_output_bytes,
) -> bytes | None:
    """Raw blob bytes for `rev:path`, or None if missing/unreadable."""
    proc = git_bytes(["show", f"{rev}:{path}"])
    if proc.returncode != 0:
        return None
    return proc.stdout


def _is_binary_blob(data: bytes) -> bool:
    return b"\x00" in data


def _flush_gap(out: list[str], has_gap: bool, gap_has_nl: bool) -> None:
    """Emit a collapsed gap: newline if any newline in gap, else space."""
    if not has_gap or not out:
        return
    want = "\n" if gap_has_nl else " "
    last = out[-1]
    if last == want:
        return
    if last in (" ", "\n"):
        if gap_has_nl:
            out[-1] = "\n"
        return
    out.append(want)


def _scan_rust_raw_string(text: str, i: int) -> tuple[int, str] | None:
    """Scan r"..." / r#"..."# / br"..." / cr"..." starting at prefix or r."""
    j = i
    if j < len(text) and text[j] in ("b", "c"):
        j += 1
    if j >= len(text) or text[j] != "r":
        return None
    j += 1  # past 'r'
    hashes = 0
    while j < len(text) and text[j] == "#":
        hashes += 1
        j += 1
    if j >= len(text) or text[j] != '"':
        return None
    j += 1  # past opening quote
    close = '"' + ("#" * hashes)
    end = text.find(close, j)
    if end == -1:
        return None
    end += len(close)
    return end, text[i:end]


def _scan_rust_quoted_string(text: str, i: int) -> tuple[int, str] | None:
    """Scan normal/byte/C string (not raw) starting at quote or b/c prefix."""
    j = i
    if j < len(text) and text[j] in ("b", "c"):
        j += 1
    if j >= len(text) or text[j] != '"':
        return None
    j += 1  # past opening quote
    n = len(text)
    while j < n:
        ch = text[j]
        if ch == "\\":
            if j + 1 >= n:
                return None
            j += 2
            continue
        if ch == '"':
            return j + 1, text[i : j + 1]
        j += 1
    return None


def _scan_rust_char_literal(text: str, i: int) -> tuple[int, str] | None:
    """Scan a Rust char literal starting at `'` (no lifetime path)."""
    n = len(text)
    j = i + 1
    if j >= n:
        return None
    if text[j] == "\\":
        j += 1
        if j >= n:
            return None
        esc = text[j]
        if esc in ("n", "r", "t", "\\", "'", '"', "0"):
            j += 1
        elif esc == "x":
            j += 1
            hex_count = 0
            while j < n and hex_count < 2 and text[j] in "0123456789abcdefABCDEF":
                j += 1
                hex_count += 1
            if hex_count != 2:
                return None
        elif esc == "u":
            j += 1
            if j >= n or text[j] != "{":
                return None
            j += 1
            hex_count = 0
            while j < n and text[j] in "0123456789abcdefABCDEF":
                j += 1
                hex_count += 1
            if hex_count < 1 or hex_count > 6 or j >= n or text[j] != "}":
                return None
            j += 1
        else:
            return None
        if j >= n or text[j] != "'":
            return None
        return j + 1, text[i : j + 1]
    # single non-escaped scalar char
    if text[j] in ("'", "\n", "\r"):
        return None
    if j + 1 >= n or text[j + 1] != "'":
        return None
    return j + 2, text[i : j + 2]


def _scan_rust_char_or_lifetime(
    text: str, i: int, *, allow_lifetime: bool = True
) -> tuple[int, str] | None:
    """Scan char literal or lifetime/label starting at `'`."""
    n = len(text)
    j = i + 1
    if j >= n:
        return None
    # escape char literal
    if text[j] == "\\":
        return _scan_rust_char_literal(text, i)
    # single-char literal: 'x'
    if text[j] not in ("'", "\n", "\r") and j + 1 < n and text[j + 1] == "'":
        return j + 2, text[i : j + 2]
    # lifetime/label
    if allow_lifetime and (text[j].isalpha() or text[j] == "_"):
        k = j
        while k < n and (text[k].isalnum() or text[k] == "_"):
            k += 1
        # raw lifetime 'r#ident is not handled here; fail closed
        if text[j] == "r" and k == j + 1 and k < n and text[k] == "#":
            return None
        # lifetime followed by quote means we misparsed a multi-char '...'
        if k < n and text[k] == "'":
            return None
        return k, text[i:k]
    return None


def _scan_rust_block_comment(text: str, i: int) -> int | None:
    """Return index after a nested Rust /* ... */ comment, or None."""
    n = len(text)
    depth = 0
    j = i
    while j + 1 < n:
        if text[j] == "/" and text[j + 1] == "*":
            depth += 1
            j += 2
            continue
        if text[j] == "*" and text[j + 1] == "/":
            depth -= 1
            j += 2
            if depth == 0:
                return j
            continue
        j += 1
    return None


def strip_rust_comments(text: str) -> str | None:
    """Strip Rust comments/doc comments to a normalized skeleton.

    Comments are replaced by a collapsed gap and whitespace outside literals is
    collapsed (newline-preserving: a gap containing a line terminator becomes a
    single '\n', else a single space) so added/deleted comment lines compare as
    comment-only while semantic newline changes stay visible. Literal contents
    are preserved exactly. Returns None on ambiguous/unterminated input.
    """
    out: list[str] = []
    i = 0
    n = len(text)
    gap = False
    gap_nl = False

    def mark_gap(has_nl: bool = False) -> None:
        nonlocal gap, gap_nl
        gap = True
        gap_nl = gap_nl or has_nl

    def flush() -> None:
        nonlocal gap, gap_nl
        _flush_gap(out, gap, gap_nl)
        gap = False
        gap_nl = False

    while i < n:
        ch = text[i]
        if ch in " \t\n\r":
            mark_gap(ch in "\n\r")
            i += 1
            continue
        # raw strings: r" / r#" / br" / br#" / cr" / cr#"
        if ch in ("r", "b", "c"):
            if (
                (
                    ch in ("b", "c")
                    and i + 1 < n
                    and text[i + 1] == "r"
                    and i + 2 < n
                    and text[i + 2] in ('"', "#")
                )
                or ch == "r"
                and i + 1 < n
                and text[i + 1] in ('"', "#")
            ):
                res = _scan_rust_raw_string(text, i)
            elif ch in ("b", "c") and i + 1 < n and text[i + 1] == '"':
                res = _scan_rust_quoted_string(text, i)
            elif ch == "b" and i + 1 < n and text[i + 1] == "'":
                res = _scan_rust_char_or_lifetime(text, i + 1, allow_lifetime=False)
                if res is None:
                    return None
                flush()
                out.append("b" + res[1])
                i = res[0]
                continue
            else:
                res = None
            if res is not None:
                flush()
                out.append(res[1])
                i = res[0]
                continue
            flush()
            out.append(ch)
            i += 1
            continue
        # normal string
        if ch == '"':
            res = _scan_rust_quoted_string(text, i)
            if res is None:
                return None
            flush()
            out.append(res[1])
            i = res[0]
            continue
        # char literal or lifetime
        if ch == "'":
            res = _scan_rust_char_or_lifetime(text, i, allow_lifetime=True)
            if res is None:
                return None
            flush()
            out.append(res[1])
            i = res[0]
            continue
        # line comment
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            j = i + 2
            while j < n and text[j] not in "\n\r":
                j += 1
            mark_gap(False)
            i = j
            continue
        # block comment
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            j = _scan_rust_block_comment(text, i)
            if j is None:
                return None
            mark_gap("\n" in text[i:j] or "\r" in text[i:j])
            i = j
            continue
        flush()
        out.append(ch)
        i += 1
    return "".join(out)


_JS_REGEX_PREV_KEYWORDS = frozenset(
    {
        "return",
        "throw",
        "case",
        "new",
        "delete",
        "void",
        "typeof",
        "instanceof",
        "in",
        "of",
        "await",
        "yield",
        "else",
        "do",
        "default",
        "extends",
    }
)


def _js_is_ws(ch: str) -> bool:
    """ECMAScript WhiteSpace (incl. form feed, NBSP, FEFF, Unicode Zs)."""
    return ch.isspace() or ch == "\ufeff"


_JS_EXPR_END = frozenset(
    {"ident", "number", "string", "template", "regex", "]", "postfix"}
)
_JS_LINE_TERMINATORS = frozenset("\n\r\u2028\u2029")


def _js_postfix_bang_prev(prev: str, prev_ident: str, gap_nl: bool) -> bool:
    """True only for a TS non-null `!` after an expression-ending value.

    Prefix unary `!` after keywords/control parens/block braces/newline stays
    an operator so a following slash is parsed as a regex, never division.
    """
    if gap_nl:
        return False
    if prev == "ident":
        return (
            prev_ident not in _JS_REGEX_PREV_KEYWORDS
            and prev_ident not in _JS_CONTROL_PAREN_KEYWORDS
        )
    return prev in {"number", "string", "template", "regex", "]", "postfix"}


def _scan_js_string(text: str, i: int, quote: str) -> tuple[int, str] | None:
    n = len(text)
    j = i + 1
    while j < n:
        ch = text[j]
        if ch == "\\":
            if j + 1 >= n:
                return None
            j += 2
            continue
        if ch == quote:
            return j + 1, text[i : j + 1]
        if ch in _JS_LINE_TERMINATORS:
            return None
        j += 1
    return None


def _scan_js_template(text: str, i: int) -> tuple[int, str] | None:
    """Scan JS template literal; fail closed on ambiguous / in expressions."""
    n = len(text)
    j = i + 1
    while j < n:
        ch = text[j]
        if ch == "\\":
            if j + 1 >= n:
                return None
            j += 2
            continue
        if ch == "`":
            return j + 1, text[i : j + 1]
        if ch == "$" and j + 1 < n and text[j + 1] == "{":
            j += 2
            depth = 1
            expr_prev = "start"
            expr_prev_ident = ""
            expr_paren_stack: list[str] = []
            expr_pending_control = False
            expr_gap_nl = False
            expr_after_dot = False
            while j < n and depth > 0:
                c = text[j]
                if _js_is_ws(c):
                    expr_gap_nl = expr_gap_nl or c in _JS_LINE_TERMINATORS
                    j += 1
                    continue
                if c == "/" and j + 1 < n and text[j + 1] == "/":
                    j += 2
                    while j < n and text[j] not in _JS_LINE_TERMINATORS:
                        j += 1
                    continue
                if c == "/" and j + 1 < n and text[j + 1] == "*":
                    end = text.find("*/", j + 2)
                    if end == -1:
                        return None
                    if any(term in text[j : end + 2] for term in _JS_LINE_TERMINATORS):
                        expr_gap_nl = True
                    j = end + 2
                    continue
                after_dot = expr_after_dot
                expr_after_dot = False
                if c == '"':
                    s = _scan_js_string(text, j, '"')
                    if s is None:
                        return None
                    j = s[0]
                    expr_prev = "string"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c == "'":
                    s = _scan_js_string(text, j, "'")
                    if s is None:
                        return None
                    j = s[0]
                    expr_prev = "string"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c == "`":
                    s = _scan_js_template(text, j)
                    if s is None:
                        return None
                    j = s[0]
                    expr_prev = "template"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c.isdigit() or (c == "." and j + 1 < n and text[j + 1].isdigit()):
                    nj = _scan_js_number(text, j)
                    if nj is None:
                        return None
                    j = nj
                    expr_prev = "number"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c.isalpha() or c in "_$":
                    k = j + 1
                    while k < n and (text[k].isalnum() or text[k] in "_$"):
                        k += 1
                    word = text[j:k]
                    j = k
                    expr_prev = "ident"
                    expr_pending_control = not after_dot and (
                        word in _JS_CONTROL_PAREN_KEYWORDS
                        or (word == "await" and expr_pending_control)
                    )
                    expr_prev_ident = "" if after_dot else word
                    expr_gap_nl = False
                    continue
                if c == "(":
                    expr_paren_stack.append(
                        "ctrl" if expr_pending_control else "normal"
                    )
                    j += 1
                    expr_prev = "op"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c == ")":
                    kind = expr_paren_stack.pop() if expr_paren_stack else "normal"
                    j += 1
                    expr_prev = ")_ctrl" if kind == "ctrl" else ")"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c == "[":
                    j += 1
                    expr_prev = "op"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c == "]":
                    j += 1
                    expr_prev = "]"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c == "{":
                    depth += 1
                    j += 1
                    expr_prev = "op"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c == "}":
                    depth -= 1
                    j += 1
                    if depth == 0:
                        break
                    expr_prev = "}"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c == "/":
                    is_regex = _js_slash_is_regex(expr_prev, expr_prev_ident)
                    if is_regex is None:
                        if (
                            expr_prev == ")"
                            and not expr_gap_nl
                            and j + 1 < n
                            and (_js_is_ws(text[j + 1]) or text[j + 1] == "=")
                        ):
                            is_regex = False
                        else:
                            return None
                    if (
                        is_regex is False
                        and expr_gap_nl
                        and expr_prev in _JS_EXPR_END | {")"}
                    ):
                        return None
                    if is_regex:
                        res = _scan_js_regex(text, j)
                        if res is None:
                            return None
                        j = res[0]
                        expr_prev = "regex"
                        expr_prev_ident = ""
                        expr_pending_control = False
                        expr_gap_nl = False
                        continue
                    if j + 1 < n and text[j + 1] == "=":
                        j += 2
                    else:
                        j += 1
                    expr_prev = "op"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c == ".":
                    if j + 2 < n and text[j + 1] == "." and text[j + 2] == ".":
                        j += 3
                        expr_prev = "op"
                        expr_prev_ident = ""
                        expr_pending_control = False
                        expr_gap_nl = False
                        continue
                    j += 1
                    expr_after_dot = True
                    expr_prev = "op"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                if c in (
                    "=",
                    "!",
                    "<",
                    ">",
                    "&",
                    "|",
                    "+",
                    "-",
                    "*",
                    "%",
                    "^",
                    "~",
                    "?",
                    ":",
                    ",",
                    ";",
                ):
                    k = j + 1
                    while k < n and text[k] in "=!<>&|+-*?":
                        if text[k] == "/":
                            break
                        k += 1
                    op = text[j:k]
                    j = k
                    postfix = (
                        op in ("++", "--")
                        and expr_prev in _JS_EXPR_END | {")", "}", ")_ctrl"}
                    ) or (
                        op == "!"
                        and _js_postfix_bang_prev(
                            expr_prev, expr_prev_ident, expr_gap_nl
                        )
                    )
                    if postfix:
                        expr_prev = "postfix"
                    else:
                        expr_prev = "op"
                    expr_prev_ident = ""
                    expr_pending_control = False
                    expr_gap_nl = False
                    continue
                j += 1
                expr_prev = "op"
                expr_prev_ident = ""
                expr_pending_control = False
                expr_gap_nl = False
            if depth != 0:
                return None
            continue
        j += 1
    return None


def _scan_js_regex(text: str, i: int) -> tuple[int, str] | None:
    """Scan /regex/flags starting at / (not // or /*)."""
    n = len(text)
    j = i + 1
    in_class = False
    while j < n:
        ch = text[j]
        if ch == "\\":
            if j + 1 >= n:
                return None
            j += 2
            continue
        if ch in _JS_LINE_TERMINATORS:
            return None
        if in_class:
            if ch == "]":
                in_class = False
            j += 1
            continue
        if ch == "[":
            in_class = True
            j += 1
            continue
        if ch == "/":
            j += 1
            while j < n and text[j].isalpha():
                j += 1
            return j, text[i:j]
        j += 1
    return None


_JS_CONTROL_PAREN_KEYWORDS = frozenset(
    {"if", "while", "for", "with", "catch", "switch"}
)


def _js_slash_is_regex(prev: str, prev_ident: str) -> bool | None:
    """True for regex, False for division, None for ambiguous."""
    if prev in ("start", "op"):
        return True
    if prev == "ident":
        return prev_ident in _JS_REGEX_PREV_KEYWORDS
    if prev in _JS_EXPR_END:
        return False
    if prev == ")_ctrl":
        return True
    if prev in (")", "}"):
        return None
    return None


def _scan_js_number(text: str, i: int) -> int | None:
    n = len(text)
    j = i
    if text[j] == "0" and j + 1 < n and text[j + 1] in "xXbBoO":
        j += 2
        while j < n and (text[j].isalnum() or text[j] == "_"):
            j += 1
        return j
    saw_dot = False
    saw_exp = False
    while j < n:
        ch = text[j]
        if ch.isdigit() or ch == "_":
            j += 1
            continue
        if ch == "." and not saw_dot and not saw_exp:
            if j + 1 < n and text[j + 1] == ".":
                break
            saw_dot = True
            j += 1
            continue
        if ch in ("e", "E") and not saw_exp:
            saw_exp = True
            j += 1
            if j < n and text[j] in ("+", "-"):
                j += 1
            continue
        break
    if j < n and text[j] == "n":
        j += 1
    return j if j > i else None


def strip_js_comments(text: str) -> str | None:
    """Strip JS/TS comments to a normalized skeleton. None on ambiguous/unterminated."""
    out: list[str] = []
    i = 0
    n = len(text)
    prev = "start"
    prev_ident = ""
    paren_stack: list[str] = []
    pending_control = False
    after_dot_flag = False
    gap = False
    gap_nl = False

    def mark_gap(has_nl: bool = False) -> None:
        nonlocal gap, gap_nl
        gap = True
        gap_nl = gap_nl or has_nl

    def flush() -> None:
        nonlocal gap, gap_nl
        _flush_gap(out, gap, gap_nl)
        gap = False
        gap_nl = False

    while i < n:
        ch = text[i]
        if _js_is_ws(ch):
            mark_gap(ch in _JS_LINE_TERMINATORS)
            i += 1
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            j = i + 2
            while j < n and text[j] not in _JS_LINE_TERMINATORS:
                j += 1
            mark_gap(False)
            i = j
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            end = text.find("*/", i + 2)
            if end == -1:
                return None
            mark_gap(any(term in text[i : end + 2] for term in _JS_LINE_TERMINATORS))
            i = end + 2
            continue
        after_dot = after_dot_flag
        after_dot_flag = False
        if ch == '"':
            res = _scan_js_string(text, i, '"')
            if res is None:
                return None
            flush()
            out.append(res[1])
            i = res[0]
            prev = "string"
            prev_ident = ""
            pending_control = False
            continue
        if ch == "'":
            res = _scan_js_string(text, i, "'")
            if res is None:
                return None
            flush()
            out.append(res[1])
            i = res[0]
            prev = "string"
            prev_ident = ""
            pending_control = False
            continue
        if ch == "`":
            res = _scan_js_template(text, i)
            if res is None:
                return None
            flush()
            out.append(res[1])
            i = res[0]
            prev = "template"
            prev_ident = ""
            pending_control = False
            continue
        if ch.isdigit() or (ch == "." and i + 1 < n and text[i + 1].isdigit()):
            j = _scan_js_number(text, i)
            if j is None:
                return None
            flush()
            out.append(text[i:j])
            i = j
            prev = "number"
            prev_ident = ""
            pending_control = False
            continue
        if ch.isalpha() or ch in "_$":
            j = i + 1
            while j < n and (text[j].isalnum() or text[j] in "_$"):
                j += 1
            word = text[i:j]
            flush()
            out.append(word)
            i = j
            prev = "ident"
            pending_control = not after_dot and (
                word in _JS_CONTROL_PAREN_KEYWORDS
                or (word == "await" and pending_control)
            )
            prev_ident = "" if after_dot else word
            continue
        if ch == "/":
            is_regex = _js_slash_is_regex(prev, prev_ident)
            if is_regex is None:
                # ambiguous normal ')' : allow common division forms `) /`, `)/=` on same line
                # control-flow ')' is resolved as )_ctrl (regex); '}' stays ambiguous.
                if (
                    prev == ")"
                    and not gap_nl
                    and i + 1 < n
                    and (_js_is_ws(text[i + 1]) or text[i + 1] == "=")
                ):
                    is_regex = False
                else:
                    return None
            # ASI: expr-end token/newline before / can start a regex statement.
            if is_regex is False and gap_nl and prev in _JS_EXPR_END | {")"}:
                return None
            if is_regex:
                res = _scan_js_regex(text, i)
                if res is None:
                    return None
                flush()
                out.append(res[1])
                i = res[0]
                prev = "regex"
                prev_ident = ""
                pending_control = False
                continue
            flush()
            if i + 1 < n and text[i + 1] == "=":
                out.append("/=")
                i += 2
            else:
                out.append("/")
                i += 1
            prev = "op"
            prev_ident = ""
            pending_control = False
            continue
        if ch == "(":
            flush()
            out.append(ch)
            i += 1
            paren_stack.append("ctrl" if pending_control else "normal")
            prev = "op"
            prev_ident = ""
            pending_control = False
            continue
        if ch in ("[", "{", ",", ";", ":", "?", "~", "^", "%"):
            flush()
            out.append(ch)
            i += 1
            prev = "op"
            prev_ident = ""
            pending_control = False
            continue
        if ch == ")":
            flush()
            out.append(ch)
            i += 1
            kind = paren_stack.pop() if paren_stack else "normal"
            prev = ")_ctrl" if kind == "ctrl" else ")"
            prev_ident = ""
            pending_control = False
            continue
        if ch == "]":
            flush()
            out.append(ch)
            i += 1
            prev = "]"
            prev_ident = ""
            pending_control = False
            continue
        if ch == "}":
            flush()
            out.append(ch)
            i += 1
            prev = "}"
            prev_ident = ""
            pending_control = False
            continue
        if ch == ".":
            if i + 2 < n and text[i + 1] == "." and text[i + 2] == ".":
                flush()
                out.append("...")
                i += 3
                prev = "op"
                prev_ident = ""
                pending_control = False
                continue
            flush()
            out.append(".")
            i += 1
            prev = "op"
            prev_ident = ""
            pending_control = False
            after_dot_flag = True
            continue
        if ch in ("=", "!", "<", ">", "&", "|", "+", "-", "*"):
            j = i + 1
            while j < n and text[j] in "=!<>&|+-*?":
                if text[j] == "/":
                    break
                j += 1
            op = text[i:j]
            op_gap_nl = gap_nl
            flush()
            out.append(op)
            i = j
            postfix = (
                op in ("++", "--") and prev in _JS_EXPR_END | {")", "}", ")_ctrl"}
            ) or (op == "!" and _js_postfix_bang_prev(prev, prev_ident, op_gap_nl))
            if postfix:
                prev = "postfix"
            else:
                prev = "op"
            prev_ident = ""
            pending_control = False
            continue
        flush()
        out.append(ch)
        i += 1
        prev = "op"
        prev_ident = ""
        pending_control = False
    return "".join(out)


_COMMENT_BOUNDARY = "\x00comment\x00"


def strip_css_comments(text: str) -> str | None:
    """Strip CSS /* */ comments to a normalized skeleton. None on unterminated comment/string."""
    out: list[str] = []
    i = 0
    n = len(text)
    gap = False
    gap_nl = False

    def mark_gap(has_nl: bool = False) -> None:
        nonlocal gap, gap_nl
        gap = True
        gap_nl = gap_nl or has_nl

    def flush() -> None:
        nonlocal gap, gap_nl
        _flush_gap(out, gap, gap_nl)
        gap = False
        gap_nl = False

    while i < n:
        ch = text[i]
        if ch in " \t\n\r":
            mark_gap(ch in "\n\r")
            i += 1
            continue
        if ch == "\\":
            # CSS escapes can spell identifiers like `url(` or hex-escaped
            # selectors; fail closed instead of guessing token boundaries.
            return None
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            end = text.find("*/", i + 2)
            if end == -1:
                return None
            after = end + 2
            prev_ws = gap or i == 0 or text[i - 1] in " \t\n\r\f"
            next_ws = after >= n or text[after] in " \t\n\r\f"
            if not prev_ws and not next_ws:
                # Removing a comment between non-whitespace token characters
                # can merge tokens (1/**/px vs 1px, url/*c*/(x)); keep a
                # constant non-whitespace boundary marker so comment text
                # changes still compare equal but insertion/removal never does.
                flush()
                out.append(_COMMENT_BOUNDARY)
            i = after
            continue
        if text[i : i + 4].lower() == "url(" and (
            i == 0 or not (text[i - 1].isalpha() or text[i - 1] in "_-")
        ):
            matched_url, url_end = _scan_css_unquoted_url(text, i + 4)
            if matched_url:
                if url_end is None:
                    return None
                flush()
                out.append(text[i:url_end])
                i = url_end
                continue
        if ch in ('"', "'"):
            res = _scan_js_string(text, i, ch)
            if res is None:
                return None
            flush()
            out.append(res[1])
            i = res[0]
            continue
        flush()
        out.append(ch)
        i += 1
    return "".join(out)


_HTML_TAG_NAME_RE = re.compile(r"^</?\s*([A-Za-z][A-Za-z0-9:-]*)")


def _scan_css_unquoted_url(text: str, start: int) -> tuple[bool, int | None]:
    """Scan an unquoted CSS url(...) token body (after `url(`).

    Returns (matched, end): matched=False for a quoted url() or an empty body
    (caller uses normal CSS scanning); matched=True with end=None means an
    invalid/unterminated unquoted URL and the caller must fail closed.
    """
    n = len(text)
    j = start
    while j < n and text[j] in " \t\n\r\f":
        j += 1
    if j >= n or text[j] in ('"', "'"):
        return False, None
    while j < n:
        ch = text[j]
        if ch == "\\":
            if j + 1 >= n:
                return True, None
            # CSS escape: hex escape consumes up to 6 hex digits + optional
            # single whitespace; otherwise the next character is escaped.
            k = j + 1
            if k < n and text[k] in "0123456789abcdefABCDEF":
                count = 0
                while k < n and count < 6 and text[k] in "0123456789abcdefABCDEF":
                    k += 1
                    count += 1
                if k < n and text[k] in " \t\n\r\f":
                    k += 1
                j = k
            else:
                j += 2
            continue
        if ch == ")":
            return True, j + 1
        if ch in " \t\n\r\f":
            # Trailing whitespace before `)` is allowed; any other character
            # after whitespace is an invalid URL token -> fail closed.
            while j < n and text[j] in " \t\n\r\f":
                j += 1
            if j < n and text[j] == ")":
                return True, j + 1
            return True, None
        if ch == "\n" or ch == "\r" or ch == "\f":
            return True, None
        j += 1
    return True, None


def _scan_html_tag(text: str, i: int) -> int | None:
    """Scan an HTML tag starting at '<', return index after '>' or None."""
    n = len(text)
    j = i + 1
    quote: str | None = None
    while j < n:
        ch = text[j]
        if quote is not None:
            if ch == quote:
                quote = None
            j += 1
            continue
        if ch in ('"', "'"):
            quote = ch
            j += 1
            continue
        if ch == ">":
            return j + 1
        j += 1
    return None


def _scan_vue_mustache(text: str, i: int) -> int | None:
    """Scan a Vue {{ ... }} mustache. Returns end index or None."""
    n = len(text)
    j = i + 2
    depth = 0
    while j < n:
        ch = text[j]
        if ch == "\\":
            if j + 1 >= n:
                return None
            j += 2
            continue
        if ch in ('"', "'"):
            s = _scan_js_string(text, j, ch)
            if s is None:
                return None
            j = s[0]
            continue
        if ch == "`":
            s = _scan_js_template(text, j)
            if s is None:
                return None
            j = s[0]
            continue
        if ch == "/" and j + 1 < n and text[j + 1] == "/":
            j += 2
            while j < n and text[j] not in _JS_LINE_TERMINATORS:
                j += 1
            continue
        if ch == "/" and j + 1 < n and text[j + 1] == "*":
            end = text.find("*/", j + 2)
            if end == -1:
                return None
            j = end + 2
            continue
        if ch == "{":
            depth += 1
            j += 1
            continue
        if ch == "}":
            if j + 1 < n and text[j + 1] == "}":
                if depth == 0:
                    return j + 2
                return None
            if depth > 0:
                depth -= 1
            j += 1
            continue
        j += 1
    return None


def _scan_rcdata(text: str, i: int, tag: str) -> int | None:
    """Return index after matching </tag ...> close, or None."""
    lower = text.lower()
    needle = f"</{tag.lower()}"
    j = i
    n = len(text)
    while j < n:
        pos = lower.find(needle, j)
        if pos == -1:
            return None
        after = pos + len(needle)
        if after <= n and (
            after == n or text[after] in (">", " ", "\t", "\n", "\r", "/")
        ):
            end = _scan_html_tag(text, pos)
            return end
        j = pos + 1
    return None


def strip_html_comments(text: str) -> str | None:
    """Strip HTML <!-- ... --> comments conservatively (Vue-template aware)."""
    out: list[str] = []
    i = 0
    n = len(text)
    gap = False
    gap_nl = False

    def mark_gap(has_nl: bool = False) -> None:
        nonlocal gap, gap_nl
        gap = True
        gap_nl = gap_nl or has_nl

    def flush() -> None:
        nonlocal gap, gap_nl
        _flush_gap(out, gap, gap_nl)
        gap = False
        gap_nl = False

    while i < n:
        if text.startswith("{{", i):
            end = _scan_vue_mustache(text, i)
            if end is None:
                return None
            flush()
            out.append(text[i:end])
            i = end
            continue
        if text.startswith("<!--", i):
            if text.startswith("<!-->", i):
                after = i + 5
            elif text.startswith("<!--->", i):
                after = i + 6
            else:
                end = text.find("-->", i + 4)
                if end == -1:
                    return None
                after = end + 3
            prev_ws = gap or i == 0 or text[i - 1] in " \t\n\r\f"
            next_ws = after >= n or text[after] in " \t\n\r\f"
            if not prev_ws and not next_ws:
                # Don't let a removed comment merge tag/entity syntax
                # (`<<!--c-->div>` -> `<div>`, `&amp<!--c-->;` -> `&amp;`).
                seg = i - 1
                while seg >= 0 and text[seg] not in " \t\n\r\f>":
                    seg -= 1
                left = text[seg + 1 : i]
                if (
                    any(ch in left for ch in "<&{}")
                    or text[after] in "<&{}"
                    or text[i - 1] in "<&{}"
                ):
                    flush()
                    out.append(_COMMENT_BOUNDARY)
            i = after
            continue
        ch = text[i]
        if (
            ch == "<"
            and i + 1 < n
            and (text[i + 1].isalpha() or text[i + 1] in ("/", "!", "?"))
        ):
            tag_end = _scan_html_tag(text, i)
            if tag_end is None:
                return None
            tag_text = text[i:tag_end]
            m = _HTML_TAG_NAME_RE.match(tag_text)
            tag_name = m.group(1).lower() if m else ""
            is_closing = tag_text.startswith("</")
            is_self_closing = tag_text.rstrip().endswith("/>")
            if tag_name == "pre" and not is_closing:
                # <pre> is a parsed element, not raw text; whitespace/comments
                # need real parsing, so fail closed conservatively (even when
                # the raw tag text ends in `/>`, which can be part of an
                # unquoted attribute value rather than a self-closing marker).
                return None
            if (
                is_self_closing
                and not is_closing
                and tag_name
                in (
                    "textarea",
                    "title",
                    "script",
                    "style",
                    "noscript",
                    "iframe",
                    "xmp",
                    "noembed",
                    "noframes",
                    "plaintext",
                )
            ):
                # `/>` can be part of an unquoted attribute value (e.g.
                # <textarea data-x=/>); HTML/Vue still enters raw/RCDATA.
                return None
            flush()
            out.append(tag_text)
            i = tag_end
            if (
                not is_closing
                and not is_self_closing
                and tag_name
                in (
                    "textarea",
                    "title",
                    "script",
                    "style",
                    "noscript",
                    "iframe",
                    "xmp",
                    "noembed",
                    "noframes",
                    "plaintext",
                )
            ):
                rcdata_end = _scan_rcdata(text, i, tag_name)
                if rcdata_end is None:
                    return None
                out.append(text[i:rcdata_end])
                i = rcdata_end
            continue
        if ch in " \t\n\r":
            mark_gap(ch in "\n\r")
            i += 1
            continue
        flush()
        out.append(ch)
        i += 1
    return "".join(out)


_VUE_OPEN_TAG_RE = re.compile(r"^<(template|script|style)(\s|>|/>)", re.IGNORECASE)
_VUE_CLOSE_TAG_RE = re.compile(r"^</(template|script|style)\s*>", re.IGNORECASE)


def _split_vue_sections(text: str) -> list[tuple[str, str]] | None:
    """Split Vue SFC into (kind, content) chunks. None if ambiguous."""
    tags: list[tuple[int, str, bool]] = []
    pos = 0
    for line in text.splitlines(keepends=True):
        m_close = _VUE_CLOSE_TAG_RE.match(line)
        m_open = _VUE_OPEN_TAG_RE.match(line)
        if m_close:
            tags.append((pos, m_close.group(1).lower(), True))
        elif m_open:
            tags.append((pos, m_open.group(1).lower(), False))
        pos += len(line)
    if not tags:
        return None
    sections: list[tuple[str, str]] = []
    cursor = 0
    i = 0
    n = len(text)
    while i < len(tags):
        tag_pos, name, is_close = tags[i]
        if is_close:
            return None
        if tag_pos > cursor:
            sections.append(("other", text[cursor:tag_pos]))
        j = i + 1
        close_idx = None
        while j < len(tags):
            if tags[j][1] == name and tags[j][2]:
                close_idx = j
                break
            if tags[j][1] == name and not tags[j][2]:
                return None
            j += 1
        if close_idx is None:
            return None
        close_pos = tags[close_idx][0]
        close_end = text.find("\n", close_pos)
        close_end = n if close_end == -1 else close_end + 1
        sections.append((name, text[tag_pos:close_end]))
        cursor = close_end
        i = close_idx + 1
    if cursor < n:
        sections.append(("other", text[cursor:]))
    for kind, chunk in sections:
        if kind == "other" and chunk.strip():
            return None
    return sections


def _split_vue_tag_lines(chunk: str) -> tuple[str, str, str] | None:
    lines = chunk.splitlines(keepends=True)
    if len(lines) < 2:
        return None
    return lines[0], "".join(lines[1:-1]), lines[-1]


def _vue_tag_lang(tag: str) -> tuple[bool, str | None]:
    """Parse the real `lang` attribute of a Vue opening tag.

    Returns (ok, lang). ok is False for ambiguous/duplicate lang declarations
    or malformed attributes so callers fail closed.
    """
    n = len(tag)
    ws = " \t\r\n\f"
    j = 1
    while j < n and tag[j] not in ws + "/>":
        j += 1
    found: str | None = None
    seen = False
    while j < n:
        while j < n and tag[j] in ws:
            j += 1
        if j >= n or tag[j] == ">":
            return True, found
        if tag[j] == "/":
            j += 1
            continue
        start = j
        while j < n and tag[j] not in ws + "=/>":
            j += 1
        if j == start:
            return False, None
        name = tag[start:j].lower()
        while j < n and tag[j] in ws:
            j += 1
        value: str | None = None
        if j < n and tag[j] == "=":
            j += 1
            while j < n and tag[j] in ws:
                j += 1
            if j >= n:
                return False, None
            if tag[j] in ('"', "'"):
                quote = tag[j]
                j += 1
                value_start = j
                while j < n and tag[j] != quote:
                    j += 1
                if j >= n:
                    return False, None
                value = tag[value_start:j]
                j += 1
            else:
                value_start = j
                while j < n and tag[j] not in ws + ">":
                    j += 1
                value = tag[value_start:j]
        if name == "lang":
            if seen:
                return False, None
            seen = True
            found = value.lower() if value is not None else None
    return True, found


def _vue_open_tag_text(chunk: str) -> str | None:
    """Return opening tag (<...>) or None if malformed/multi-line."""
    j = 0
    quote: str | None = None
    while j < len(chunk):
        ch = chunk[j]
        if quote is not None:
            if ch == quote:
                quote = None
            j += 1
            continue
        if ch in ('"', "'"):
            quote = ch
            j += 1
            continue
        if ch == ">":
            tag = chunk[: j + 1]
            if "\n" in tag or "\r" in tag:
                return None
            return tag
        j += 1
    return None


def _vue_section_lang_allowed(kind: str, lang: str | None) -> bool:
    if kind == "script":
        return lang in (None, "ts", "js")
    if kind == "style":
        return lang in (None, "css")
    if kind == "template":
        return lang in (None, "html")
    return False


def strip_vue_comments(text: str) -> str | None:
    """Strip Vue SFC comments (HTML comments + script/style section comments)."""
    sections = _split_vue_sections(text)
    if sections is None:
        return None
    out: list[str] = []
    for kind, chunk in sections:
        if kind == "other":
            out.append(chunk)
            continue
        parts = _split_vue_tag_lines(chunk)
        if parts is None:
            return None
        open_line, body, close_line = parts
        tag = _vue_open_tag_text(chunk)
        if tag is None:
            return None
        lang_ok, lang_name = _vue_tag_lang(tag)
        if not lang_ok or not _vue_section_lang_allowed(kind, lang_name):
            return None
        if kind == "template":
            stripped_body = strip_html_comments(body)
        elif kind == "script":
            stripped_body = strip_js_comments(body)
        elif kind == "style":
            stripped_body = strip_css_comments(body)
        else:
            return None
        if stripped_body is None:
            return None
        out.append(open_line)
        out.append(stripped_body.strip(" ") if stripped_body else stripped_body)
        out.append(close_line)
    return "".join(out)


def strip_comments_for_path(path: str, text: str) -> str | None:
    """Strip comments for a supported source file; None if unsupported/ambiguous."""
    ext = Path(path).suffix.lower()
    lang = _COMMENT_STRIP_LANG.get(ext)
    if lang is None:
        return None
    if lang == "rust":
        return strip_rust_comments(text)
    if lang == "js":
        return strip_js_comments(text)
    if lang == "vue":
        return strip_vue_comments(text)
    return None


def is_comment_only_file(
    path: str,
    base_sha: str,
    *,
    head_rev: str = "HEAD",
    git_bytes=git_output_bytes,
) -> bool:
    """True only when base/head_rev blobs differ by comments/doc comments only."""
    if Path(path).suffix.lower() not in _COMMENT_STRIP_LANG:
        return False
    base_blob = git_blob_bytes(base_sha, path, git_bytes=git_bytes)
    head_blob = git_blob_bytes(head_rev, path, git_bytes=git_bytes)
    if base_blob is None or head_blob is None:
        return False
    if _is_binary_blob(base_blob) or _is_binary_blob(head_blob):
        return False
    try:
        base_text = base_blob.decode("utf-8")
        head_text = head_blob.decode("utf-8")
    except UnicodeDecodeError:
        return False
    base_stripped = strip_comments_for_path(path, base_text)
    if base_stripped is None:
        return False
    head_stripped = strip_comments_for_path(path, head_text)
    if head_stripped is None:
        return False
    return base_stripped.strip(" ") == head_stripped.strip(" ")


def comment_only_files(
    files: list[str],
    base_sha: str,
    *,
    head_rev: str = "HEAD",
    git_bytes=git_output_bytes,
) -> frozenset[str]:
    """Subset of files whose committed base/head_rev diff is comment-only."""
    if not base_sha or not files:
        return frozenset()
    out: set[str] = set()
    for path in files:
        if is_comment_only_file(path, base_sha, head_rev=head_rev, git_bytes=git_bytes):
            out.add(path)
    return frozenset(out)


def changed_files(
    base_ref: str,
    *,
    git_text=git_output,
    git_bytes=git_output_bytes,
) -> tuple[str, list[str]]:
    status = git_text(["status", "--porcelain", "--untracked-files=no"])
    if status.returncode != 0:
        raise RuntimeError(f"git status failed: {status.stderr.strip()}")
    if status.stdout.strip():
        raise RuntimeError(
            "tracked worktree changes present; commit or stash first "
            "(CI parity needs the committed diff)"
        )
    merge_base = git_text(["merge-base", base_ref, "HEAD"])
    if merge_base.returncode != 0:
        raise RuntimeError(
            f"cannot resolve merge-base with {base_ref}: {merge_base.stderr.strip()}"
        )
    base_sha = merge_base.stdout.strip()
    diff = git_bytes(["diff", "--name-only", "--no-renames", "-z", base_sha, "HEAD"])
    if diff.returncode != 0:
        detail = diff.stderr.decode("utf-8", "replace").strip()
        raise RuntimeError(f"git diff failed: {detail}")
    return base_sha, parse_nul_paths(diff.stdout)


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

    filters = parse_ci_filters(WORKFLOW.read_text(encoding="utf-8"))
    check(
        "parses the full CI scope set",
        set(filters) == set(EXPECTED_SCOPES),
        f"parsed={sorted(filters)}",
    )
    check(
        "all CI scopes have a local mapping",
        (set(filters) - set(SCOPE_COMMANDS) - {"markdown"} - set(FULL_FALLBACK_SCOPES))
        == set(),
        sorted(
            set(filters)
            - set(SCOPE_COMMANDS)
            - {"markdown"}
            - set(FULL_FALLBACK_SCOPES)
        ),
    )
    check(
        "globstar matches root and nested markdown",
        glob_to_regex("**/*.md").match("TODO.md") is not None
        and glob_to_regex("**/*.md").match("docs/agents/x.md") is not None
        and glob_to_regex("**/*.md").match("src/foo.ts") is None,
    )
    check(
        "globstar matches zero or more vue path segments",
        glob_to_regex("src/**/*.vue").match("src/App.vue") is not None
        and glob_to_regex("src/**/*.vue").match("src/components/A.vue") is not None
        and glob_to_regex("src/**/*.vue").match("src/App.ts") is None,
    )
    check(
        "directory glob matches any file under it",
        glob_to_regex("scripts/**").match("scripts/todo-fold.py") is not None
        and glob_to_regex("scripts/**").match("scripts/nested/x.py") is not None
        and glob_to_regex("scripts/**").match("src/foo.py") is None,
    )
    non_ascii = parse_nul_paths("docs/café.md\0scripts/ok.py\0".encode())
    check(
        "nul path decoding keeps raw non-ASCII paths",
        non_ascii == ["docs/café.md", "scripts/ok.py"],
        non_ascii,
    )
    check(
        "non-ASCII docs path activates markdown scope",
        "markdown" in build_plan(filters, non_ascii, "BASE").active_scopes,
    )
    raw_non_utf8 = b"docs/caf\xe9.md\0scripts/ok.py\0"
    surrogate_paths = parse_nul_paths(raw_non_utf8)
    check(
        "non-UTF-8 path bytes decode via surrogateescape and round-trip",
        surrogate_paths == ["docs/caf\udce9.md", "scripts/ok.py"]
        and [path.encode("utf-8", "surrogateescape") for path in surrogate_paths]
        == [b"docs/caf\xe9.md", b"scripts/ok.py"],
        surrogate_paths,
    )
    check(
        "surrogateescaped docs path activates markdown scope",
        "markdown" in build_plan(filters, surrogate_paths, "BASE").active_scopes,
    )

    git_calls: list[list[str]] = []

    def fake_git_text(args: list[str]) -> subprocess.CompletedProcess[str]:
        git_calls.append(args)
        if args[0] == "status":
            return subprocess.CompletedProcess(args, 0, "", "")
        if args[0] == "merge-base":
            return subprocess.CompletedProcess(args, 0, "BASE_SHA\n", "")
        raise AssertionError(args)

    def fake_git_bytes(args: list[str]) -> subprocess.CompletedProcess[bytes]:
        git_calls.append(args)
        return subprocess.CompletedProcess(
            args,
            0,
            b"docs/caf\xe9.md\0docs/foo.rs\0src-tauri/src/foo.rs\0",
            b"",
        )

    base_sha, diff_paths = changed_files(
        "main", git_text=fake_git_text, git_bytes=fake_git_bytes
    )
    diff_active = compute_active_scopes(filters, diff_paths)
    diff_plan = build_plan(filters, diff_paths, "BASE")
    check(
        "changed_files pins git diff --name-only --no-renames -z invocation",
        base_sha == "BASE_SHA"
        and git_calls
        == [
            ["status", "--porcelain", "--untracked-files=no"],
            ["merge-base", "main", "HEAD"],
            ["diff", "--name-only", "--no-renames", "-z", "BASE_SHA", "HEAD"],
        ]
        and diff_paths == ["docs/caf\udce9.md", "docs/foo.rs", "src-tauri/src/foo.rs"]
        and diff_active == {"markdown", "rust", "review", "parity_ipc", "sql"}
        and diff_plan.mode == "full"
        and diff_plan.reason == "rust",
        (
            f"sha={base_sha} calls={git_calls} paths={diff_paths} "
            f"active={sorted(diff_active)} mode={diff_plan.mode} "
            f"reason={diff_plan.reason}"
        ),
    )

    def dirty_git_text(args: list[str]) -> subprocess.CompletedProcess[str]:
        return subprocess.CompletedProcess(args, 0, " M TODO.md\n", "")

    try:
        changed_files("main", git_text=dirty_git_text, git_bytes=fake_git_bytes)
        dirty_failed = False
    except RuntimeError as exc:
        dirty_failed = "tracked worktree changes present" in str(exc)
    check("changed_files fails closed on tracked worktree changes", dirty_failed)

    # Synthetic script/docs-only diff: scoped mode, executes the relevant
    # script/doc checks, skips Rust/frontend heavy slices.
    script_docs = ["scripts/todo-fold.py", "docs/agents/workflow-contract.md"]
    plan = build_plan(filters, script_docs, "BASE")
    cmds = [" ".join(cmd) for cmd in plan.commands]
    check(
        "script/docs diff is scoped",
        plan.mode == "scoped"
        and {"ruff", "markdown"} <= plan.active_scopes
        and "rust" not in plan.active_scopes
        and "frontend" not in plan.active_scopes,
        f"mode={plan.mode} active={sorted(plan.active_scopes)}",
    )
    check(
        "script/docs diff executes relevant checks and self-tests",
        "mise run lint:ruff" in cmds
        and "mise run lint:authoring" in cmds
        and "mise run lint:commit" in cmds
        and any("lint-markdown-changed.py --base BASE" in c for c in cmds),
        cmds,
    )
    check(
        "script/docs diff skips rust/clippy/frontend-helper slices",
        not any(
            any(heavy in cmd for heavy in HEAVY_SLICES) or "lint:full" in cmd
            for cmd in cmds
        ),
        cmds,
    )
    always_cmds = [" ".join(cmd) for cmd in ALWAYS_COMMANDS]
    check(
        "scoped plan includes every always-run command",
        all(cmd in cmds for cmd in always_cmds),
        [cmd for cmd in always_cmds if cmd not in cmds],
    )
    report = format_report(plan)
    skipped_part = report.split("lint-scoped: scopes skipped:", 1)[-1]
    check(
        "report states ran and skipped scopes",
        "lint-scoped: scopes ran: markdown, ruff" in report
        and "rust" in skipped_part
        and "frontend" in skipped_part
        and "skipped heavy slices: lint:test, lint:clippy, test:frontend-helpers"
        in report,
        report,
    )
    executed: list[str] = []
    rc = run_plan(
        plan,
        runner=lambda cmd: executed.append(" ".join(cmd)) or 0,
        out=lambda _line: None,
    )
    check(
        "scoped plan executes exactly the planned commands",
        rc == 0 and executed == cmds and "mise run lint:test" not in executed,
        executed,
    )
    failed_exec: list[str] = []
    rc_fail = run_plan(
        plan,
        runner=lambda cmd: failed_exec.append(" ".join(cmd)) or 7,
        out=lambda _line: None,
    )
    check(
        "failing command stops the plan and propagates exit code",
        rc_fail == 7 and failed_exec == cmds[:1],
        f"rc={rc_fail} executed={failed_exec}",
    )

    github_plan = build_plan(filters, [".github/dependabot.yml"], "BASE")
    github_cmds = [" ".join(cmd) for cmd in github_plan.commands]
    check(
        "yamllint+actions share one lint:yaml command",
        github_plan.mode == "scoped"
        and {"actions", "yamllint"} <= github_plan.active_scopes
        and github_cmds.count("mise run lint:yaml") == 1
        and "mise run lint:arbitre" in github_cmds,
        github_cmds,
    )

    docs_plan = build_plan(filters, ["README.md"], "BASE")
    docs_cmds = [" ".join(cmd) for cmd in docs_plan.commands]
    check(
        "docs-only diff runs markdown without ruff",
        docs_plan.mode == "scoped"
        and docs_plan.active_scopes == {"markdown"}
        and all("lint:ruff" not in cmd for cmd in docs_cmds),
        sorted(docs_plan.active_scopes),
    )

    full_cases = (
        ("rust source", "src-tauri/src/lib.rs"),
        ("rust manifest", "src-tauri/Cargo.toml"),
        ("frontend source", "src/App.vue"),
        ("frontend manifest", "package.json"),
        ("runall mise.toml", "mise.toml"),
        ("runall lint workflow", ".github/workflows/lint.yml"),
    )
    for label, path in full_cases:
        full_plan = build_plan(filters, [path], "BASE")
        check(
            f"{label} diff falls back to full gate",
            full_plan.mode == "full"
            and full_plan.commands == [["mise", "run", "lint:full"]]
            and full_plan.active_scopes == set(filters),
            f"mode={full_plan.mode} commands={full_plan.commands}",
        )
        if path == "mise.toml":
            check(
                "runall fallback reason names only runall",
                full_plan.reason == "runall",
                full_plan.reason,
            )

    audit_plan = build_plan(filters, ["scripts/cargo-audit-gate.py"], "BASE")
    audit_cmds = [" ".join(cmd) for cmd in audit_plan.commands]
    check(
        "audit script diff runs audit slice without rust tests",
        audit_plan.mode == "scoped"
        and "mise run lint:audit" in audit_cmds
        and "mise run lint:test" not in audit_cmds,
        audit_cmds,
    )

    try:
        parse_ci_filters("name: no-filter-block\n")
        missing_failed = False
    except ValueError:
        missing_failed = True
    check("missing filter block fails closed", missing_failed)

    commented = parse_ci_filters("filters: |\n  docs:\n    - 'docs/**' # inline note\n")
    check(
        "inline YAML comment suffix is stripped from filter patterns",
        commented == {"docs": ["docs/**"]}
        and glob_to_regex(commented["docs"][0]).match("docs/x.md") is not None,
        commented,
    )
    check(
        "strip_inline_comment pins quote-state handling",
        strip_inline_comment("'docs/ #x'") == "'docs/ #x'"
        and strip_inline_comment('"docs/ #x"') == '"docs/ #x"'
        and strip_inline_comment("'docs/**' # note") == "'docs/**'"
        and strip_inline_comment("docs/it's/** # note") == "docs/it's/**"
        and strip_inline_comment("'docs/it''s/**' # note") == "'docs/it''s/**'",
    )
    quoted_positive = parse_ci_filters(
        "filters: |\n"
        "  docs:\n"
        "    - 'scripts/**' # C:\\foo\n"
        "    - docs/it's/** # plain scalar apostrophe\n"
        "    - 'docs/it''s/**' # YAML '' escape\n"
    )
    check(
        "parse_ci_filters strips comments after quoted and plain scalars",
        quoted_positive == {"docs": ["scripts/**", "docs/it's/**", "docs/it's/**"]},
        quoted_positive,
    )
    malformed = (
        ("duplicate scope", "filters: |\n  a:\n    - 'x'\n  a:\n    - 'y'\n"),
        ("empty scope", "filters: |\n  a:\n  b:\n    - 'x'\n"),
        ("pattern before scope", "filters: |\n  - 'x'\n"),
        ("brace expansion", "filters: |\n  a:\n    - 'src/*.{ts,vue}'\n"),
        ("negation", "filters: |\n  a:\n    - '!docs/**'\n"),
        ("backslash escape", "filters: |\n  a:\n    - 'scripts/\\*.py'\n"),
        ("literal hash in pattern", "filters: |\n  a:\n    - 'docs/#x'\n"),
        ("in-quote space-hash", "filters: |\n  a:\n    - 'docs/ #x'\n"),
        ("unterminated quote", "filters: |\n  a:\n    - 'docs/**\n"),
    )
    for label, text in malformed:
        try:
            parse_ci_filters(text)
            rejected = False
        except ValueError:
            rejected = True
        check(f"malformed filter block rejected: {label}", rejected)

    # --- comment-only diff classification --------------------------------
    rust_base = "fn foo() {\n    let x = 1; // old\n    x\n}\n"
    rust_comment = "fn foo() {\n    let x = 1; // new\n    x\n}\n"
    rust_doc = "/// old doc\nfn foo() -> i32 { 1 }\n"
    rust_doc2 = "/// new doc\nfn foo() -> i32 { 1 }\n"
    rust_block = "fn foo() {\n    /* old */\n    1\n}\n"
    rust_block2 = "fn foo() {\n    /* new */\n    1\n}\n"
    rust_nested = "fn foo() { /* outer /* inner */ end */ 1 }\n"
    rust_nested2 = "fn foo() { /* changed /* inner */ end */ 1 }\n"
    check(
        "rust: line comment-only change strips equal",
        strip_rust_comments(rust_base) == strip_rust_comments(rust_comment)
        and strip_rust_comments(rust_base) is not None,
    )
    check(
        "rust: doc comment-only change strips equal",
        strip_rust_comments(rust_doc) is not None
        and strip_rust_comments(rust_doc) == strip_rust_comments(rust_doc2),
    )
    check(
        "rust: block comment-only change strips equal",
        strip_rust_comments(rust_block) is not None
        and strip_rust_comments(rust_block) == strip_rust_comments(rust_block2),
    )
    check(
        "rust: nested block comment strips equal",
        strip_rust_comments(rust_nested) is not None
        and strip_rust_comments(rust_nested) == strip_rust_comments(rust_nested2),
    )
    check(
        "rust: preserves string containing // and quotes",
        '"http://a//b"'
        in (strip_rust_comments('fn x() -> &\'static str { "http://a//b" }\n') or ""),
    )
    check(
        "rust: preserves raw string containing comment markers",
        'r#"// not comment /* */"#'
        in (
            strip_rust_comments('fn x() { let s = r#"// not comment /* */"#; }\n') or ""
        ),
    )
    check(
        "rust: char literal and lifetime do not confuse stripper",
        '"ok"'
        in (
            strip_rust_comments(
                "fn x<'a>(c: char) -> &'a str { let _ = '}'; \"ok\" }\n"
            )
            or ""
        )
        and "'}'"
        in (
            strip_rust_comments(
                "fn x<'a>(c: char) -> &'a str { let _ = '}'; \"ok\" }\n"
            )
            or ""
        ),
    )
    rust_code_change = "fn foo() {\n    let x = 2; // old\n    x\n}\n"
    check(
        "rust: code change is not comment-only",
        strip_rust_comments(rust_base) != strip_rust_comments(rust_code_change),
    )
    rust_code_and_comment = "fn foo() {\n    let x = 2; // changed\n    x\n}\n"
    check(
        "rust: code+comment change is not comment-only",
        strip_rust_comments(rust_base) != strip_rust_comments(rust_code_and_comment),
    )
    rust_attr = "#[derive(Debug)]\nstruct A;\n"
    rust_attr2 = "#[derive(Clone)]\nstruct A;\n"
    check(
        "rust: attribute change is not comment-only",
        strip_rust_comments(rust_attr) != strip_rust_comments(rust_attr2),
    )
    rust_sig = "fn foo(a: i32) -> i32 { a }\n"
    rust_sig2 = "fn foo(a: i64) -> i32 { a as i32 }\n"
    check(
        "rust: signature change is not comment-only",
        strip_rust_comments(rust_sig) != strip_rust_comments(rust_sig2),
    )
    rust_str_change_a = 'fn x() { let u = "http://a.com"; }\n'
    rust_str_change_b = 'fn x() { let u = "http://b.com"; }\n'
    check(
        "rust: string containing // change is not hidden",
        strip_rust_comments(rust_str_change_a)
        != strip_rust_comments(rust_str_change_b),
    )
    check(
        "rust: unterminated block comment fails closed",
        strip_rust_comments("fn x() { /* oops ") is None,
    )
    check(
        "rust: unterminated string fails closed",
        strip_rust_comments('fn x() { "oops }') is None,
    )

    ts_base = "export function f() {\n  // old\n  return 1;\n}\n"
    ts_comment = "export function f() {\n  // new\n  return 1;\n}\n"
    check(
        "ts: line comment-only change strips equal",
        strip_js_comments(ts_base) is not None
        and strip_js_comments(ts_base) == strip_js_comments(ts_comment),
    )
    ts_block = "export function f() { /* old */ return 1; }\n"
    ts_block2 = "export function f() { /* new */ return 1; }\n"
    check(
        "ts: block comment-only change strips equal",
        strip_js_comments(ts_block) is not None
        and strip_js_comments(ts_block) == strip_js_comments(ts_block2),
    )
    ts_code = "export function f() {\n  // old\n  return 2;\n}\n"
    check(
        "ts: code+comment change is not comment-only",
        strip_js_comments(ts_base) != strip_js_comments(ts_code),
    )
    ts_dec_a = "@Injectable()\nclass A {}\n"
    ts_dec_b = "@Injectable({ providedIn: 'root' })\nclass A {}\n"
    check(
        "ts: decorator/attribute change is not comment-only",
        strip_js_comments(ts_dec_a) != strip_js_comments(ts_dec_b),
    )
    ts_str_a = 'const u = "http://a.com";\n'
    ts_str_b = 'const u = "http://b.com";\n'
    check(
        "ts: string containing // change is not hidden",
        strip_js_comments(ts_str_a) != strip_js_comments(ts_str_b),
    )
    ts_template_a = "const u = `http://a.com`;\n"
    ts_template_b = "const u = `http://b.com`;\n"
    check(
        "ts: template literal containing // change is not hidden",
        strip_js_comments(ts_template_a) != strip_js_comments(ts_template_b),
    )
    check(
        "ts: unterminated block comment fails closed",
        strip_js_comments("/* oops") is None,
    )
    check(
        "ts: unterminated string fails closed",
        strip_js_comments('const x = "oops;') is None,
    )

    vue_base = (
        "<template>\n  <!-- old -->\n  <div>hi</div>\n</template>\n"
        '<script setup lang="ts">\n// old\nconst x = 1;\n</script>\n'
    )
    vue_comment = (
        "<template>\n  <!-- new -->\n  <div>hi</div>\n</template>\n"
        '<script setup lang="ts">\n// new\nconst x = 1;\n</script>\n'
    )
    check(
        "vue: html+script comment-only change strips equal",
        strip_vue_comments(vue_base) is not None
        and strip_vue_comments(vue_base) == strip_vue_comments(vue_comment),
    )
    vue_style_a = (
        "<template>\n  <div>hi</div>\n</template>\n"
        "<style>\n/* old */\n.a { color: red; }\n</style>\n"
    )
    vue_style_b = (
        "<template>\n  <div>hi</div>\n</template>\n"
        "<style>\n/* new */\n.a { color: red; }\n</style>\n"
    )
    check(
        "vue: style comment-only change strips equal",
        strip_vue_comments(vue_style_a) is not None
        and strip_vue_comments(vue_style_a) == strip_vue_comments(vue_style_b),
    )
    vue_attr_a = '<template>\n  <div class="a">hi</div>\n</template>\n'
    vue_attr_b = '<template>\n  <div class="b">hi</div>\n</template>\n'
    check(
        "vue: html attribute change is not comment-only",
        strip_vue_comments(vue_attr_a) != strip_vue_comments(vue_attr_b),
    )
    vue_code_a = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script setup lang="ts">\nconst x = 1;\n</script>\n'
    )
    vue_code_b = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script setup lang="ts">\nconst x = 2;\n</script>\n'
    )
    check(
        "vue: script code change is not comment-only",
        strip_vue_comments(vue_code_a) != strip_vue_comments(vue_code_b),
    )
    check(
        "vue: ambiguous/unclosed structure fails closed",
        strip_vue_comments("<template>\n<!-- oops\n</template>\n") is None,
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

    # Hardening pins (ticket 25): CSS url() verbatim, no comment gaps in
    # CSS/HTML, U+2028/U+2029 terminators, Vue abrupt comment closes, real
    # lang attributes, and legacy raw-text tags.
    css_url_old = ".a{background:url(/img/*old*/x.png)}"
    css_url_new = ".a{background:url(/img/*new*/x.png)}"
    css_url_stripped = strip_css_comments(css_url_old)
    check(
        "css: unquoted url() comment-like text is not stripped",
        css_url_stripped is not None
        and "/*old*/" in css_url_stripped
        and css_url_stripped != strip_css_comments(css_url_new),
    )
    css_escaped = ".a{background:url(/img/\\)/*x*/y.png)}"
    check(
        "css: escaped close paren in url() stays verbatim",
        strip_css_comments(css_escaped) is not None
        and "/*x*/" in (strip_css_comments(css_escaped) or ""),
    )
    check(
        "css: comment does not act as a newline gap",
        strip_css_comments(".a\n.b") is not None
        and strip_css_comments(".a/*\n*/.b") is not None
        and strip_css_comments(".a\n.b") != strip_css_comments(".a/*\n*/.b"),
    )
    check(
        "html: comment removed without whitespace gap",
        strip_html_comments("<div>a<!-- c -->b</div>") == "<div>ab</div>"
        and strip_html_comments("<div>a b</div>")
        != strip_html_comments("<div>a<!-- c -->b</div>"),
    )
    check(
        "html: pre elements fail closed instead of raw/comment stripping",
        strip_html_comments("<pre>a\nb</pre>") is None
        and strip_html_comments("<pre>a<!-- c -->b</pre>") is None
        and strip_vue_comments("<template>\n  <pre>a\nb</pre>\n</template>\n") is None,
    )
    css_digit_url_a = ".a{--x:1url(/*old*/x)}"
    css_digit_url_b = ".a{--x:1url(/*new*/x)}"
    check(
        "css: digit-prefixed url() token stays verbatim",
        strip_css_comments(css_digit_url_a) is not None
        and "/*old*/" in (strip_css_comments(css_digit_url_a) or "")
        and strip_css_comments(css_digit_url_a) != strip_css_comments(css_digit_url_b),
    )
    check(
        "css: escaped url() identifiers fail closed",
        strip_css_comments(".a{background:\\75rl(/*old*/x)}") is None
        and strip_css_comments(".a{background:u\\72l(/*old*/x)}") is None,
    )
    check(
        "html: pre with unquoted attribute ending in slash still fails closed",
        strip_html_comments("<pre data-x=/>a  b</pre>") is None
        and strip_html_comments("<pre data-x=foo/>a  b</pre>") is None,
    )
    check(
        "css: comment removal avoids merging tokens",
        strip_css_comments(".a{font-family:a/*c*/b}") is not None
        and strip_css_comments(".a{width:1/**/px}") is not None
        and strip_css_comments(".a{background:url/*c*/(x)}") is not None
        and strip_css_comments(".a{font-family:ab}")
        != strip_css_comments(".a{font-family:a/*c*/b}")
        and strip_css_comments(".a{width:1px}")
        != strip_css_comments(".a{width:1/**/px}")
        and strip_css_comments(".a{background:url(x)}")
        != strip_css_comments(".a{background:url/*c*/(x)}"),
    )
    css_url_multiline_a = ".a{background:url(\n  /img/*old*/x.png\n)}"
    css_url_multiline_b = css_url_multiline_a.replace("/*old*/", "/*new*/")
    check(
        "css: multiline unquoted url() is verbatim and old/new differ",
        strip_css_comments(css_url_multiline_a) is not None
        and "/*old*/" in (strip_css_comments(css_url_multiline_a) or "")
        and strip_css_comments(css_url_multiline_a)
        != strip_css_comments(css_url_multiline_b),
    )
    check(
        "html: comment removal avoids merging tag/entity/brace syntax",
        strip_html_comments("<<!-- c -->div>x</div>") is not None
        and strip_html_comments("&amp<!-- c -->;") is not None
        and strip_html_comments("{<!-- c -->{ a }}") is not None
        and strip_html_comments("<<!-- c -->div>x</div>")
        != strip_html_comments("<div>x</div>")
        and strip_html_comments("&amp<!-- c -->;") != strip_html_comments("&amp;")
        and strip_html_comments("{<!-- c -->{ a }}") != strip_html_comments("{{ a }}"),
    )
    tpl_prop_a = "const t = `${obj.return / 2}`;\nconst s = `// old`;\n"
    tpl_prop_b = tpl_prop_a.replace("// old", "// new")
    tpl_nonnull_a = "const t = `${value! / 2}`;\nconst s = `// old`;\n"
    tpl_nonnull_b = tpl_nonnull_a.replace("// old", "// new")
    check(
        "js: property/postfix slash in template expr keeps nested template content",
        strip_js_comments(tpl_prop_a) is not None
        and strip_js_comments(tpl_prop_a) != strip_js_comments(tpl_prop_b)
        and strip_js_comments(tpl_nonnull_a) is not None
        and strip_js_comments(tpl_nonnull_a) != strip_js_comments(tpl_nonnull_b),
    )
    red_js_prop_a = "if (obj.return / (a / b)) /=[//]/.test(s); foo();\n"
    red_js_prop_b = red_js_prop_a.replace("foo();", "bar();")
    red_js_ts_a = "if (value! / (a / b)) /=[//]/.test(s); foo();\n"
    red_js_ts_b = red_js_ts_a.replace("foo();", "bar();")
    red_js_ff_a = "if\f(ok) /=[//]/.test(s); foo();\n"
    red_js_ff_b = red_js_ff_a.replace("foo();", "bar();")
    check(
        "js: property/postfix division and ECMAScript whitespace pins differ",
        strip_js_comments(red_js_prop_a) is not None
        and strip_js_comments(red_js_prop_a) != strip_js_comments(red_js_prop_b)
        and strip_js_comments(red_js_ts_a) is not None
        and strip_js_comments(red_js_ts_a) != strip_js_comments(red_js_ts_b)
        and strip_js_comments(red_js_ff_a) is not None
        and strip_js_comments(red_js_ff_a) != strip_js_comments(red_js_ff_b),
    )
    red_bang_a = "function f(){ return !/=[//]/.test(s); foo(); }\n"
    red_bang_b = red_bang_a.replace("foo();", "bar();")
    red_asi_bang_a = "const a = foo\n!/[//]/.test(s); good();\n"
    red_asi_bang_b = red_asi_bang_a.replace("good();", "evil();")
    red_tpl_bang_a = "const t = `${typeof !/}/.test(s) + `//foo`}`;\n"
    red_tpl_bang_b = red_tpl_bang_a.replace("//foo", "//bar")
    red_dot_comment_a = "if (obj./*c*/return / (a / b)) /=[//]/.test(s); foo();\n"
    red_dot_comment_b = red_dot_comment_a.replace("foo();", "bar();")
    check(
        "js: prefix bang and comment between dot/property keep code differences",
        strip_js_comments(red_bang_a) is not None
        and strip_js_comments(red_bang_a) != strip_js_comments(red_bang_b)
        and strip_js_comments(red_asi_bang_a) is not None
        and strip_js_comments(red_asi_bang_a) != strip_js_comments(red_asi_bang_b)
        and strip_js_comments(red_tpl_bang_a) is not None
        and strip_js_comments(red_tpl_bang_a) != strip_js_comments(red_tpl_bang_b)
        and strip_js_comments(red_dot_comment_a) is not None
        and strip_js_comments(red_dot_comment_a)
        != strip_js_comments(red_dot_comment_b),
    )
    red_textarea_a = (
        "<template>\n  <textarea data-x=/><!-- old --></textarea>\n</template>\n"
    )
    red_textarea_b = red_textarea_a.replace("<!-- old -->", "<!-- new -->")
    check(
        "vue: textarea unquoted attr ending slash fails closed",
        strip_vue_comments(red_textarea_a) is None
        and strip_vue_comments(red_textarea_b) is None,
    )
    vue_ff_a = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script\flang="tsx">\n// old\nconst x = 1;\n</script>\n'
    )
    vue_ff_b = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script\flang="tsx">\n// new\nconst x = 1;\n</script>\n'
    )
    check(
        "vue: form-feed separated unsupported lang fails closed",
        strip_vue_comments(vue_ff_a) is None and strip_vue_comments(vue_ff_b) is None,
    )
    check(
        "vue: abrupt comment close does not hide following code",
        strip_vue_comments(
            "<template>\n<!--><div>{{ a }}</div><!-- d -->\n</template>\n"
        )
        != strip_vue_comments(
            "<template>\n<!--><div>{{ b }}</div><!-- d -->\n</template>\n"
        )
        and strip_vue_comments("<template>\n<!--><div>a</div>\n</template>\n")
        is not None,
    )
    js_u2028_a = "const a = 1; // note\u2028const b = 1;\n"
    js_u2028_b = "const a = 1; // note\u2028const b = 2;\n"
    js_u2029_a = "const a = 1; // note\u2029const b = 1;\n"
    js_u2029_b = "const a = 1; // note\u2029const b = 2;\n"
    check(
        "ts: U+2028/U+2029 terminate line comments",
        strip_js_comments(js_u2028_a) != strip_js_comments(js_u2028_b)
        and strip_js_comments(js_u2029_a) != strip_js_comments(js_u2029_b)
        and strip_js_comments(js_u2028_a) is not None
        and "const b = 2" in (strip_js_comments(js_u2028_b) or ""),
    )
    vue_lang_collision_a = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script data-x="lang=ts" lang="scss">\n// old\nconst x = 1;\n</script>\n'
    )
    vue_lang_collision_b = vue_lang_collision_a.replace("// old", "// new")
    check(
        "vue: data-x lang=ts does not mask real lang=scss",
        strip_vue_comments(vue_lang_collision_a) is None
        and not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_lang_collision_a.encode(),
                    "HEAD:src/App.vue": vue_lang_collision_b.encode(),
                }
            ),
        ),
    )
    vue_dup_lang_a = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script lang="ts" lang="js">\n// old\nconst x: number = 1;\n</script>\n'
    )
    vue_dup_lang_b = vue_dup_lang_a.replace("// old", "// new")
    check(
        "vue: duplicate lang attributes fail closed",
        strip_vue_comments(vue_dup_lang_a) is None
        and not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_dup_lang_a.encode(),
                    "HEAD:src/App.vue": vue_dup_lang_b.encode(),
                }
            ),
        ),
    )
    raw_iframe_a = "<template>\n<iframe><!-- old --></iframe>\n</template>\n"
    raw_iframe_b = raw_iframe_a.replace("<!-- old -->", "<!-- new -->")
    check(
        "vue: legacy iframe raw text is not comment-stripped",
        strip_vue_comments(raw_iframe_a) is not None
        and strip_vue_comments(raw_iframe_a) != strip_vue_comments(raw_iframe_b),
    )
    unknown_bytes_called: list[list[str]] = []

    def _never_blob(args: list[str]) -> subprocess.CompletedProcess[bytes]:
        unknown_bytes_called.append(args)
        raise AssertionError(args)

    check(
        "is_comment_only_file skips blob fetch for unsupported suffix",
        not is_comment_only_file("data/file.json", "BASE", git_bytes=_never_blob)
        and unknown_bytes_called == [],
    )

    rs_base_blob = b"fn foo() { 1 } // old\n"
    rs_head_blob = b"fn foo() { 1 } // new\n"
    rs_code_blob = b"fn foo() { 2 } // new\n"
    check(
        "is_comment_only_file true for comment-only .rs diff",
        is_comment_only_file(
            "src-tauri/src/foo.rs",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src-tauri/src/foo.rs": rs_base_blob,
                    "HEAD:src-tauri/src/foo.rs": rs_head_blob,
                }
            ),
        ),
    )
    check(
        "is_comment_only_file false for code+comment .rs diff",
        not is_comment_only_file(
            "src-tauri/src/foo.rs",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src-tauri/src/foo.rs": rs_base_blob,
                    "HEAD:src-tauri/src/foo.rs": rs_code_blob,
                }
            ),
        ),
    )
    check(
        "is_comment_only_file false for added file",
        not is_comment_only_file(
            "src-tauri/src/foo.rs",
            "BASE",
            git_bytes=_blob_map({"HEAD:src-tauri/src/foo.rs": rs_head_blob}),
        ),
    )
    check(
        "is_comment_only_file false for deleted file",
        not is_comment_only_file(
            "src-tauri/src/foo.rs",
            "BASE",
            git_bytes=_blob_map({"BASE:src-tauri/src/foo.rs": rs_base_blob}),
        ),
    )
    check(
        "is_comment_only_file false for binary blob",
        not is_comment_only_file(
            "src-tauri/src/foo.rs",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src-tauri/src/foo.rs": b"\x00// old\n",
                    "HEAD:src-tauri/src/foo.rs": b"\x00// new\n",
                }
            ),
        ),
    )
    check(
        "is_comment_only_file false for unknown extension",
        not is_comment_only_file(
            "data/file.json",
            "BASE",
            git_bytes=_blob_map(
                {"BASE:data/file.json": b"// old\n", "HEAD:data/file.json": b"// new\n"}
            ),
        ),
    )
    check(
        "is_comment_only_file false for invalid UTF-8 blob",
        not is_comment_only_file(
            "src-tauri/src/foo.rs",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src-tauri/src/foo.rs": b"\xff// old\n",
                    "HEAD:src-tauri/src/foo.rs": b"\xff// new\n",
                }
            ),
        ),
    )
    check(
        "comment_only_files returns only comment-only paths",
        comment_only_files(
            ["src-tauri/src/foo.rs", "src-tauri/src/bar.rs"],
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src-tauri/src/foo.rs": rs_base_blob,
                    "HEAD:src-tauri/src/foo.rs": rs_head_blob,
                    "BASE:src-tauri/src/bar.rs": rs_base_blob,
                    "HEAD:src-tauri/src/bar.rs": rs_code_blob,
                }
            ),
        )
        == frozenset(["src-tauri/src/foo.rs"]),
    )
    check(
        "comment_only_files honours explicit head_rev",
        comment_only_files(
            ["src-tauri/src/foo.rs"],
            "BASE",
            head_rev="TARGET",
            git_bytes=_blob_map(
                {
                    "BASE:src-tauri/src/foo.rs": rs_base_blob,
                    "TARGET:src-tauri/src/foo.rs": rs_head_blob,
                }
            ),
        )
        == frozenset(["src-tauri/src/foo.rs"])
        and comment_only_files(
            ["src-tauri/src/foo.rs"],
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src-tauri/src/foo.rs": rs_base_blob,
                    "TARGET:src-tauri/src/foo.rs": rs_head_blob,
                }
            ),
        )
        == frozenset(),
    )

    ts_base_blob = b"export function f() {\n  // old\n  return 1;\n}\n"
    ts_head_blob = b"export function f() {\n  // new\n  return 1;\n}\n"
    ts_code_blob = b"export function f() {\n  // new\n  return 2;\n}\n"
    check(
        "is_comment_only_file true for comment-only .ts diff",
        is_comment_only_file(
            "src/foo.ts",
            "BASE",
            git_bytes=_blob_map(
                {"BASE:src/foo.ts": ts_base_blob, "HEAD:src/foo.ts": ts_head_blob}
            ),
        ),
    )
    check(
        "is_comment_only_file false for code+comment .ts diff",
        not is_comment_only_file(
            "src/foo.ts",
            "BASE",
            git_bytes=_blob_map(
                {"BASE:src/foo.ts": ts_base_blob, "HEAD:src/foo.ts": ts_code_blob}
            ),
        ),
    )
    vue_base_blob = (
        b"<template>\n  <!-- old -->\n  <div>hi</div>\n</template>\n"
        b'<script setup lang="ts">\nconst x = 1;\n</script>\n'
    )
    vue_head_blob = (
        b"<template>\n  <!-- new -->\n  <div>hi</div>\n</template>\n"
        b'<script setup lang="ts">\nconst x = 1;\n</script>\n'
    )
    vue_code_blob = (
        b"<template>\n  <!-- old -->\n  <div>bye</div>\n</template>\n"
        b'<script setup lang="ts">\nconst x = 1;\n</script>\n'
    )
    check(
        "is_comment_only_file true for comment-only .vue diff",
        is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {"BASE:src/App.vue": vue_base_blob, "HEAD:src/App.vue": vue_head_blob}
            ),
        ),
    )
    check(
        "is_comment_only_file false for template code .vue diff",
        not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {"BASE:src/App.vue": vue_base_blob, "HEAD:src/App.vue": vue_code_blob}
            ),
        ),
    )

    rs_path = "src-tauri/src/foo.rs"
    ts_path = "src/utils/foo.ts"
    vue_path = "src/App.vue"
    comment_rust_plan = build_plan(
        filters, [rs_path], "BASE", comment_only=frozenset([rs_path])
    )
    comment_rust_cmds = [" ".join(c) for c in comment_rust_plan.commands]
    check(
        "comment-only .rs diff is scoped (skips heavy slices)",
        comment_rust_plan.mode == "scoped"
        and "rust" in comment_rust_plan.exempted_scopes
        and "mise run lint:full" not in comment_rust_cmds
        and not any("lint:test" in c for c in comment_rust_cmds)
        and not any("lint:clippy" in c for c in comment_rust_cmds),
        f"mode={comment_rust_plan.mode} exempted={sorted(comment_rust_plan.exempted_scopes)} cmds={comment_rust_cmds}",
    )
    check(
        "comment-only .rs diff still runs matching non-heavy scopes",
        "review" in comment_rust_plan.active_scopes
        and "mise run lint:review" in comment_rust_cmds,
        f"active={sorted(comment_rust_plan.active_scopes)} cmds={comment_rust_cmds}",
    )
    comment_ts_plan = build_plan(
        filters, [ts_path], "BASE", comment_only=frozenset([ts_path])
    )
    comment_ts_cmds = [" ".join(c) for c in comment_ts_plan.commands]
    check(
        "comment-only .ts diff is scoped (skips heavy slices)",
        comment_ts_plan.mode == "scoped"
        and "frontend" in comment_ts_plan.exempted_scopes
        and "mise run lint:full" not in comment_ts_cmds
        and "mise run lint:test" not in comment_ts_cmds,
        f"mode={comment_ts_plan.mode} exempted={sorted(comment_ts_plan.exempted_scopes)}",
    )
    comment_vue_plan = build_plan(
        filters, [vue_path], "BASE", comment_only=frozenset([vue_path])
    )
    comment_vue_cmds = [" ".join(c) for c in comment_vue_plan.commands]
    check(
        "comment-only .vue diff is scoped (skips heavy slices)",
        comment_vue_plan.mode == "scoped"
        and "frontend" in comment_vue_plan.exempted_scopes
        and "mise run lint:full" not in comment_vue_cmds
        and "mise run lint:test" not in comment_vue_cmds,
        f"mode={comment_vue_plan.mode} exempted={sorted(comment_vue_plan.exempted_scopes)}",
    )
    comment_report = format_report(comment_rust_plan)
    check(
        "comment-only plan report states exemption and skipped heavy slices",
        "lint-scoped: comment-only exempted heavy slices for scopes: rust (fast slices still run)"
        in comment_report
        and "skipped heavy slices: lint:test, lint:clippy, test:frontend-helpers"
        in comment_report,
        comment_report,
    )
    check(
        "comment-only .rs plan keeps lint:fmt and drops heavy slices",
        "mise run lint:fmt" in comment_rust_cmds
        and "mise run lint:test" not in comment_rust_cmds
        and "mise run lint:clippy" not in comment_rust_cmds,
        comment_rust_cmds,
    )
    check(
        "comment-only .ts plan keeps format+typecheck and drops heavy slices",
        "mise run lint:format" in comment_ts_cmds
        and "mise run lint:typecheck" in comment_ts_cmds
        and "mise run lint:test" not in comment_ts_cmds
        and "test:frontend-helpers" not in " ".join(comment_ts_cmds),
        comment_ts_cmds,
    )
    check(
        "comment-only .vue plan keeps format+typecheck and drops heavy slices",
        "mise run lint:format" in comment_vue_cmds
        and "mise run lint:typecheck" in comment_vue_cmds
        and "mise run lint:test" not in comment_vue_cmds
        and "test:frontend-helpers" not in " ".join(comment_vue_cmds),
        comment_vue_cmds,
    )
    rs_indent_a = b"fn foo() {\n\tlet x = 1;\n}\n"
    rs_indent_b = b"fn foo() {\n    let x = 1;\n}\n"
    ts_indent_a = b"export function f() {\n\treturn 1;\n}\n"
    ts_indent_b = b"export function f() {\n  return 1;\n}\n"
    check(
        "indentation-only edits classify as comment-only (skeleton-equal)",
        is_comment_only_file(
            "src-tauri/src/foo.rs",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src-tauri/src/foo.rs": rs_indent_a,
                    "HEAD:src-tauri/src/foo.rs": rs_indent_b,
                }
            ),
        )
        and is_comment_only_file(
            "src/foo.ts",
            "BASE",
            git_bytes=_blob_map(
                {"BASE:src/foo.ts": ts_indent_a, "HEAD:src/foo.ts": ts_indent_b}
            ),
        ),
    )
    indent_rust_plan = build_plan(
        filters, [rs_path], "BASE", comment_only=frozenset([rs_path])
    )
    indent_ts_plan = build_plan(
        filters, [ts_path], "BASE", comment_only=frozenset([ts_path])
    )
    check(
        "indentation-only plan same as comment-only (fast slices kept, heavy skipped)",
        "mise run lint:fmt" in [" ".join(c) for c in indent_rust_plan.commands]
        and "mise run lint:test" not in [" ".join(c) for c in indent_rust_plan.commands]
        and "mise run lint:format" in [" ".join(c) for c in indent_ts_plan.commands]
        and "mise run lint:typecheck" in [" ".join(c) for c in indent_ts_plan.commands]
        and "mise run lint:test" not in [" ".join(c) for c in indent_ts_plan.commands],
        {
            "rust": [" ".join(c) for c in indent_rust_plan.commands],
            "ts": [" ".join(c) for c in indent_ts_plan.commands],
        },
    )
    mixed_plan = build_plan(filters, [rs_path], "BASE", comment_only=frozenset())
    check(
        "non-comment .rs diff still falls back to full",
        mixed_plan.mode == "full" and mixed_plan.reason == "rust",
        f"mode={mixed_plan.mode} reason={mixed_plan.reason}",
    )
    two_rs = ["src-tauri/src/a.rs", "src-tauri/src/b.rs"]
    partial_plan = build_plan(
        filters, two_rs, "BASE", comment_only=frozenset(["src-tauri/src/a.rs"])
    )
    check(
        "mixed comment-only + code .rs files fall back to full",
        partial_plan.mode == "full" and partial_plan.reason == "rust",
        f"mode={partial_plan.mode} reason={partial_plan.reason}",
    )
    mixed_both = build_plan(
        filters,
        [rs_path, "scripts/lint-scoped.py"],
        "BASE",
        comment_only=frozenset([rs_path]),
    )
    check(
        "comment-only rs + changed script keeps rust exempted but stays scoped",
        mixed_both.mode == "scoped" and "rust" in mixed_both.exempted_scopes,
        f"mode={mixed_both.mode} reason={mixed_both.reason}",
    )
    runall_plan = build_plan(
        filters, ["mise.toml"], "BASE", comment_only=frozenset(["mise.toml"])
    )
    check(
        "runall is never exempted by comment-only classification",
        runall_plan.mode == "full" and runall_plan.reason == "runall",
        f"mode={runall_plan.mode} reason={runall_plan.reason}",
    )

    # --- Stage B fix-now findings ---------------------------------------
    # Finding 1: Vue template mustache/RCDATA must not hide code via comment stripping.
    vue_mustache_a = '<template>\n  <div>{{ "<!-- old -->" }}</div>\n</template>\n'
    vue_mustache_b = '<template>\n  <div>{{ "<!-- new -->" }}</div>\n</template>\n'
    check(
        "vue: mustache containing <!-- --> is not comment-only",
        not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_mustache_a.encode(),
                    "HEAD:src/App.vue": vue_mustache_b.encode(),
                }
            ),
        ),
    )
    vue_textarea_a = "<template>\n  <textarea><!--a--></textarea>\n</template>\n"
    vue_textarea_b = "<template>\n  <textarea><!--b--></textarea>\n</template>\n"
    check(
        "vue: RCDATA textarea comment-looking content is not comment-only",
        not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_textarea_a.encode(),
                    "HEAD:src/App.vue": vue_textarea_b.encode(),
                }
            ),
        ),
    )
    vue_title_a = "<template>\n  <title><!--a--></title>\n</template>\n"
    vue_title_b = "<template>\n  <title><!--b--></title>\n</template>\n"
    check(
        "vue: RCDATA title comment-looking content is not comment-only",
        not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_title_a.encode(),
                    "HEAD:src/App.vue": vue_title_b.encode(),
                }
            ),
        ),
    )

    # Finding 2: JSX/TSX fail closed.
    jsx_a = b"export function C() { return <div>http://example.com</div>; }\n"
    jsx_b = b"export function C() { return <div>http://other.com</div>; }\n"
    check(
        "tsx/jsx extension fails closed (not comment-only)",
        not is_comment_only_file(
            "src/Foo.tsx",
            "BASE",
            git_bytes=_blob_map({"BASE:src/Foo.tsx": jsx_a, "HEAD:src/Foo.tsx": jsx_b}),
        )
        and not is_comment_only_file(
            "src/Foo.jsx",
            "BASE",
            git_bytes=_blob_map({"BASE:src/Foo.jsx": jsx_a, "HEAD:src/Foo.jsx": jsx_b}),
        ),
    )
    vue_tsx = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script lang="tsx">\nexport default () => <div>http://a.com</div>\n</script>\n'
    )
    vue_tsx_b = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script lang="tsx">\nexport default () => <div>http://b.com</div>\n</script>\n'
    )
    check(
        "vue: script lang tsx/jsx fails closed",
        strip_vue_comments(vue_tsx) is None
        and not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_tsx.encode(),
                    "HEAD:src/App.vue": vue_tsx_b.encode(),
                }
            ),
        ),
    )

    # Finding 3: control-flow ) followed by regex is not misparsed as division.
    js_regex_after_if_a = "if (ok) /[//]/.test(first);\n"
    js_regex_after_if_b = "if (ok) /[//]/.test(second);\n"
    check(
        "js: regex after if(...) with // in class is not comment-only",
        not is_comment_only_file(
            "src/foo.ts",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/foo.ts": js_regex_after_if_a.encode(),
                    "HEAD:src/foo.ts": js_regex_after_if_b.encode(),
                }
            ),
        ),
    )
    js_div = "const x = (n) / 2;\n"
    js_div2 = "const x = (n) / 2; // note\n"
    check(
        "js: division after normal paren still strips normally",
        strip_js_comments(js_div) is not None
        and strip_js_comments(js_div) == strip_js_comments(js_div2),
    )

    # Finding 4: added/deleted comment lines are comment-only (skeleton compare).
    rs_no_comment = "fn foo() {\n    1\n}\n"
    rs_added_line = "fn foo() {\n    // note\n    1\n}\n"
    rs_trailing = "fn foo() {\n    1 // note\n}\n"
    check(
        "rust: added whole-line comment is comment-only",
        is_comment_only_file(
            "src-tauri/src/foo.rs",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src-tauri/src/foo.rs": rs_no_comment.encode(),
                    "HEAD:src-tauri/src/foo.rs": rs_added_line.encode(),
                }
            ),
        ),
    )
    check(
        "rust: added trailing comment is comment-only",
        is_comment_only_file(
            "src-tauri/src/foo.rs",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src-tauri/src/foo.rs": rs_no_comment.encode(),
                    "HEAD:src-tauri/src/foo.rs": rs_trailing.encode(),
                }
            ),
        ),
    )
    ts_no_comment = "export function f() {\n  return 1;\n}\n"
    ts_added_line = "export function f() {\n  // note\n  return 1;\n}\n"
    ts_trailing = "export function f() {\n  return 1; // note\n}\n"
    ts_deleted = "export function f() {\n  return 1;\n}\n"
    check(
        "ts: added/deleted comment lines are comment-only",
        is_comment_only_file(
            "src/foo.ts",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/foo.ts": ts_no_comment.encode(),
                    "HEAD:src/foo.ts": ts_added_line.encode(),
                }
            ),
        )
        and is_comment_only_file(
            "src/foo.ts",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/foo.ts": ts_no_comment.encode(),
                    "HEAD:src/foo.ts": ts_trailing.encode(),
                }
            ),
        )
        and is_comment_only_file(
            "src/foo.ts",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/foo.ts": ts_added_line.encode(),
                    "HEAD:src/foo.ts": ts_deleted.encode(),
                }
            ),
        ),
    )
    vue_no_comment = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script setup lang="ts">\nconst x = 1;\n</script>\n'
    )
    vue_added_comment = (
        "<template>\n  <!-- note -->\n  <div>hi</div>\n</template>\n"
        '<script setup lang="ts">\n// note\nconst x = 1;\n</script>\n'
    )
    check(
        "vue: added comment line is comment-only",
        is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_no_comment.encode(),
                    "HEAD:src/App.vue": vue_added_comment.encode(),
                }
            ),
        ),
    )

    # Fix 1: newline-preserving skeleton (ASI / pre) — semantic newline changes stay visible.
    ts_asi_a = "function f() {\n  return\n  1;\n}\n"
    ts_asi_b = "function f() {\n  return 1;\n}\n"
    check(
        "ts: ASI return newline vs same-line is not comment-only",
        not is_comment_only_file(
            "src/foo.ts",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/foo.ts": ts_asi_a.encode(),
                    "HEAD:src/foo.ts": ts_asi_b.encode(),
                }
            ),
        ),
    )
    vue_pre_a = "<template>\n  <pre>a\nb</pre>\n</template>\n"
    vue_pre_b = "<template>\n  <pre>a b</pre>\n</template>\n"
    check(
        "vue: <pre> newline vs space is not comment-only",
        not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_pre_a.encode(),
                    "HEAD:src/App.vue": vue_pre_b.encode(),
                }
            ),
        ),
    )

    # Fix 2: ASI line-break before / must not be parsed as division.
    ts_asi_regex_a = "let x = 1\n/[//]/.test(a)\n"
    ts_asi_regex_b = "let x = 1\n/[//]/.test(b)\n"
    check(
        "ts: ASI regex after line break is not comment-only",
        not is_comment_only_file(
            "src/foo.ts",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/foo.ts": ts_asi_regex_a.encode(),
                    "HEAD:src/foo.ts": ts_asi_regex_b.encode(),
                }
            ),
        ),
    )
    ts_break_regex_a = "while(c){break\n/[//]/.test(a)}\n"
    ts_break_regex_b = "while(c){break\n/[//]/.test(b)}\n"
    check(
        "ts: regex after break+newline is not comment-only",
        not is_comment_only_file(
            "src/foo.ts",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/foo.ts": ts_break_regex_a.encode(),
                    "HEAD:src/foo.ts": ts_break_regex_b.encode(),
                }
            ),
        ),
    )

    # Fix 3: Vue open-tag multi-line / unsupported lang fails closed.
    vue_multiline_tsx = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script\n  setup\n  lang="ts"\n>\n// old\nconst x: number = 1;\n</script>\n'
    )
    vue_multiline_tsx_b = vue_multiline_tsx.replace("// old", "// new")
    check(
        "vue: multi-line script lang tsx fails closed",
        not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_multiline_tsx.encode(),
                    "HEAD:src/App.vue": vue_multiline_tsx_b.encode(),
                }
            ),
        ),
    )
    vue_scss_a = '<template>\n  <div>hi</div>\n</template>\n<style lang="scss">\n/* old */\n.a { color: red; }\n</style>\n'
    vue_scss_b = vue_scss_a.replace("/* old */", "/* new */")
    check(
        "vue: style lang scss fails closed",
        not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_scss_a.encode(),
                    "HEAD:src/App.vue": vue_scss_b.encode(),
                }
            ),
        ),
    )
    vue_pug_a = '<template lang="pug">\n<!-- old -->\ndiv hi\n</template>\n'
    vue_pug_b = vue_pug_a.replace("<!-- old -->", "<!-- new -->")
    check(
        "vue: template lang pug fails closed",
        not is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_pug_a.encode(),
                    "HEAD:src/App.vue": vue_pug_b.encode(),
                }
            ),
        ),
    )
    vue_ts_ok = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script lang="ts">\n// a\nconst x: number = 1;\n</script>\n'
    )
    vue_ts_ok_b = (
        "<template>\n  <div>hi</div>\n</template>\n"
        '<script lang="ts">\n// b\nconst x: number = 1;\n</script>\n'
    )
    vue_scoped_ok = (
        "<template>\n  <div>hi</div>\n</template>\n"
        "<style scoped>\n/* a */\n.a { color: red; }\n</style>\n"
    )
    vue_scoped_ok_b = (
        "<template>\n  <div>hi</div>\n</template>\n"
        "<style scoped>\n/* b */\n.a { color: red; }\n</style>\n"
    )
    check(
        "vue: allowed langs (ts/scoped/none) still classify normally",
        is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_ts_ok.encode(),
                    "HEAD:src/App.vue": vue_ts_ok_b.encode(),
                }
            ),
        )
        and is_comment_only_file(
            "src/App.vue",
            "BASE",
            git_bytes=_blob_map(
                {
                    "BASE:src/App.vue": vue_scoped_ok.encode(),
                    "HEAD:src/App.vue": vue_scoped_ok_b.encode(),
                }
            ),
        ),
    )

    print(f"lint-scoped self-test: {passed}/{total} passed")
    return 0 if passed == total else 1


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    if args == ["--self-test"]:
        return self_test()
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", default=DEFAULT_BASE)
    parser.add_argument("--plan", action="store_true")
    parser.add_argument("--files", nargs="*", default=None)
    try:
        opts = parser.parse_args(args)
    except SystemExit as exc:
        return int(exc.code or 0)
    try:
        filters = parse_ci_filters(WORKFLOW.read_text(encoding="utf-8"))
        if opts.files is not None:
            base = opts.base
            files = list(opts.files)
            comment_only: frozenset[str] = frozenset()
        else:
            base, files = changed_files(opts.base)
            active = compute_active_scopes(filters, files)
            comment_only = (
                comment_only_files(files, base)
                if active & set(FULL_FALLBACK_SCOPES)
                else frozenset()
            )
        plan = build_plan(filters, files, base, comment_only=comment_only)
    except (OSError, ValueError, RuntimeError) as exc:
        print(f"lint-scoped: {exc}", file=sys.stderr)
        return 2
    if opts.plan:
        print(format_report(plan))
        for cmd in plan.commands:
            print(f"lint-scoped: command: {' '.join(cmd)}")
        return 0
    return run_plan(plan)


if __name__ == "__main__":
    sys.exit(main())
