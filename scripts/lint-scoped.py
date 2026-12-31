#!/usr/bin/env python3
"""Path-scoped local Stage A gate: mirror CI's lint path-filter scopes.

Reads the inline `filters: |` block in `.github/workflows/lint.yml` (the
single source of path scopes), classifies the committed branch diff
(`git diff <merge-base(base, HEAD)>..HEAD`), and runs only the slices whose
scope is active plus the always-run slices. Any rust, frontend, or runall
scope (including Rust/frontend manifests and repo config) falls back to
`mise run lint:full`, so Rust tests, clippy, frontend helper tests, and the
rest of the full/CI-parity set still run for those diffs.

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
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = ROOT / ".github" / "workflows" / "lint.yml"
DEFAULT_BASE = "origin/main"

# Heavy slices skipped on a script/docs-only diff. Any rust/frontend/runall
# scope takes the full fallback instead, so these never run standalone.
HEAVY_SLICES = ("lint:test", "lint:clippy", "test:frontend-helpers")

# CI scopes that force the full gate locally (Cargo/npm manifests are
# matched by these scopes' own filter patterns).
FULL_FALLBACK_SCOPES = ("rust", "frontend", "runall")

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


def build_plan(filters: dict[str, list[str]], files: list[str], base: str) -> Plan:
    all_scopes = set(filters)
    active = compute_active_scopes(filters, files)
    heavy = sorted(active & set(FULL_FALLBACK_SCOPES))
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
    unknown = active - set(SCOPE_COMMANDS) - {"markdown"}
    if unknown:
        raise ValueError(f"unmapped CI scope(s): {', '.join(sorted(unknown))}")
    commands: list[list[str]] = []
    seen: set[tuple[str, ...]] = set()
    for cmd in ALWAYS_COMMANDS:
        key = tuple(cmd)
        if key not in seen:
            seen.add(key)
            commands.append(list(cmd))
    for scope in sorted(active):
        for cmd in _scope_commands(scope, base):
            key = tuple(cmd)
            if key not in seen:
                seen.add(key)
                commands.append(cmd)
    return Plan(
        mode="scoped",
        base=base,
        files=list(files),
        active_scopes=active,
        all_scopes=all_scopes,
        commands=commands,
        reason="script/docs-only scopes",
    )


def format_report(plan: Plan) -> str:
    ran = ", ".join(sorted(plan.active_scopes)) or "(none)"
    skipped = ", ".join(sorted(plan.all_scopes - plan.active_scopes)) or "(none)"
    lines = [
        (
            f"lint-scoped: mode: {plan.mode} (base {plan.base}; "
            f"{len(plan.files)} changed file(s))"
        ),
        f"lint-scoped: scopes ran: {ran}",
        f"lint-scoped: scopes skipped: {skipped}",
    ]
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
        else:
            base, files = changed_files(opts.base)
        plan = build_plan(filters, files, base)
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
