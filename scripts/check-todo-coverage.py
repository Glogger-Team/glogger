#!/usr/bin/env python3
"""Audit TODO.md open backlog entries against local tickets and the board.

Report-gated and dormant-trigger sections are intentionally ignored: those
entries wait on game-export fields or a named trigger and do not need an
active ticket. Every other open `- [ ]` entry should be covered by a local
ticket under `.scratch/**/issues/` (not `retired/`), and each matched ticket
should appear on `.scratch/board.md` so the orchestration board reflects it.

Run from the main checkout (or pass --root / --todo / --scratch / --board):
    python scripts/check-todo-coverage.py
    mise run todo:coverage

Exit 0 when every actionable entry is covered and its ticket is on the board;
exit 1 with actionable lines otherwise. --self-test pins parser/matcher/system
behavior with temporary fixtures.
"""

from __future__ import annotations

import argparse
import re
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent

IGNORED_SECTION_RE = re.compile(r"report-gated|dormant triggers", re.IGNORECASE)

STOPWORDS = frozenset(
    {
        "the",
        "and",
        "for",
        "with",
        "that",
        "this",
        "from",
        "into",
        "when",
        "where",
        "which",
        "while",
        "have",
        "has",
        "not",
        "are",
        "was",
        "were",
        "will",
        "should",
        "must",
        "only",
        "also",
        "than",
        "then",
        "they",
        "them",
        "their",
        "there",
        "here",
        "been",
        "being",
        "after",
        "before",
        "without",
        "within",
        "per",
        "each",
        "all",
        "any",
        "can",
        "could",
        "may",
        "might",
        "need",
        "needs",
        "add",
        "adds",
        "added",
        "use",
        "uses",
        "using",
        "used",
        "make",
        "makes",
        "keep",
        "keeps",
        "still",
        "more",
        "most",
        "less",
        "least",
        "same",
        "other",
        "others",
        "first",
        "second",
        "third",
        "new",
        "old",
        "via",
        "but",
        "its",
        "it's",
        "on",
        "in",
        "to",
        "of",
        "as",
        "at",
        "by",
        "or",
        "is",
        "be",
        "if",
        "it",
        "an",
        "a",
        "effort",
        "impact",
        "low",
        "medium",
        "high",
        "suspects",
        "file",
        "files",
        "docs",
        "doc",
        "test",
        "tests",
        "check",
        "checks",
        "update",
        "updates",
        "fix",
        "fixes",
        "bug",
        "issue",
        "item",
        "items",
        "entry",
        "entries",
        "line",
        "lines",
        "todo",
    }
)

TOKEN_RE = re.compile(r"[A-Za-z0-9]+")


@dataclass(frozen=True)
class TodoEntry:
    line: int
    section: str
    text: str
    tokens: frozenset[str]


@dataclass(frozen=True)
class Ticket:
    path: str
    title: str
    tokens: frozenset[str]


def tokenize(text: str) -> frozenset[str]:
    return frozenset(
        tok.lower()
        for tok in TOKEN_RE.findall(text)
        if len(tok) >= 3 and tok.lower() not in STOPWORDS
    )


def parse_todo(text: str) -> list[TodoEntry]:
    entries: list[TodoEntry] = []
    section = "(top)"
    for line_no, line in enumerate(text.splitlines(), 1):
        if line.startswith("## "):
            section = line[3:].strip()
            continue
        if line.startswith("- [ ] "):
            body = line[6:].strip()
            entries.append(
                TodoEntry(
                    line=line_no,
                    section=section,
                    text=body,
                    tokens=tokenize(body),
                )
            )
    return entries


def actionable_entries(entries: list[TodoEntry]) -> list[TodoEntry]:
    return [entry for entry in entries if not IGNORED_SECTION_RE.search(entry.section)]


def load_tickets(scratch_root: Path) -> list[Ticket]:
    tickets: list[Ticket] = []
    for path in sorted(scratch_root.glob("**/issues/*.md")):
        if "retired" in path.parts or not path.is_file():
            continue
        content = path.read_text(encoding="utf-8", errors="replace")
        title = next(
            (
                line[2:].strip()
                for line in content.splitlines()
                if line.startswith("# ")
            ),
            path.stem,
        )
        rel = path.relative_to(scratch_root).as_posix()
        stem = re.sub(r"^\d+-", "", path.stem)
        # Match on the title, stem, and explicit Backlog line only: full-body
        # tokenization lets shared boilerplate (Effort/Impact/Suspects, file
        # lists) misattribute unrelated TODO entries to arbitrary tickets.
        backlog_lines = [
            line
            for line in content.splitlines()
            if line.startswith(("**Backlog:**", "**Backlog**:"))
        ]
        tickets.append(
            Ticket(
                path=rel,
                title=title,
                tokens=tokenize(f"{title} {stem} {' '.join(backlog_lines)}"),
            )
        )
    return tickets


def best_ticket(entry: TodoEntry, tickets: list[Ticket]) -> Ticket | None:
    best: Ticket | None = None
    best_score = 0
    for ticket in tickets:
        score = len(entry.tokens & ticket.tokens)
        if score > best_score:
            best, best_score = ticket, score
    if best is None:
        return None
    # Short entries need 1–2 shared significant tokens; any longer entry needs
    # at least 3 so a single topical word ("statehelm", "static", "pin") cannot
    # misattribute an unrelated TODO bullet to an existing ticket.
    if len(entry.tokens) <= 2:
        needed = 1
    elif len(entry.tokens) <= 4:
        needed = 2
    else:
        needed = 3
    return best if best_score >= needed else None


def audit(
    todo_text: str, scratch_root: Path, board_text: str | None
) -> tuple[list[TodoEntry], list[tuple[TodoEntry, Ticket | None]], list[str]]:
    entries = parse_todo(todo_text)
    actionable = actionable_entries(entries)
    tickets = load_tickets(scratch_root)
    misses: list[tuple[TodoEntry, Ticket | None]] = []
    matched_tickets: dict[str, Ticket] = {}
    for entry in actionable:
        ticket = best_ticket(entry, tickets)
        if ticket is None:
            misses.append((entry, None))
        else:
            matched_tickets[ticket.path] = ticket
    board_missing: list[str] = []
    if board_text is not None:
        for ticket in sorted(matched_tickets.values(), key=lambda t: t.path):
            if ticket.path not in board_text:
                board_missing.append(ticket.path)
    return actionable, misses, board_missing


def report(
    actionable: list[TodoEntry],
    misses: list[tuple[TodoEntry, Ticket | None]],
    board_missing: list[str],
) -> int:
    print(
        f"todo-coverage: checked {len(actionable)} actionable TODO entr"
        f"{'y' if len(actionable) == 1 else 'ies'}; "
        f"unticketed={len(misses)} board-missing={len(board_missing)}"
    )
    for entry, _ in misses:
        snippet = entry.text if len(entry.text) <= 100 else entry.text[:97] + "..."
        print(
            f"unticketed: TODO.md:{entry.line} [{entry.section}] {snippet} "
            f"-- add a .scratch/<topic>/issues/<NN>-*.md ticket and board row"
        )
    for path in board_missing:
        print(
            f"board-missing: {path} -- add a frontier row in .scratch/board.md "
            f"(see workflow-contract § Fold)"
        )
    return 1 if misses or board_missing else 0


def self_test() -> int:
    checks: list[tuple[str, bool]] = []

    def check(name: str, ok: bool) -> None:
        checks.append((name, ok))
        print(f"{'PASS' if ok else 'FAIL'}: {name}")

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        scratch = root / ".scratch"
        (scratch / "alpha" / "issues").mkdir(parents=True)
        (scratch / "retired" / "old" / "issues").mkdir(parents=True)
        ticket = scratch / "alpha" / "issues" / "01-area-filter.md"
        ticket.write_text(
            "# 01 — Alpha ticket\n\n"
            "**Backlog:** Character Quest Needs filter to a single area\n",
            encoding="utf-8",
        )
        retired = scratch / "retired" / "old" / "issues" / "02-area-filter.md"
        retired.write_text("# Retired area filter ticket\n", encoding="utf-8")
        other = scratch / "beta" / "issues" / "03-beta-ticket.md"
        other.parent.mkdir(parents=True)
        other.write_text(
            "# 03 — Beta ticket\n\n**Backlog**: Legacy widget marker\n",
            encoding="utf-8",
        )

        todo = (
            "# TODO\n\n"
            "## Report-gated / blocked on game export fields\n"
            "- [ ] Report-gated thing about area filter\n\n"
            "## Dormant triggers (revisit only when the trigger fires)\n"
            "- [ ] Dormant area filter trigger\n\n"
            "## Active backlog\n"
            "- [ ] Character Quest Needs filter to a single area\n"
            "- [ ] Totally uncovered widget frobnicator\n"
            "- [ ] Widget frobnicator coverage report details\n"
        )
        board = "- `alpha/issues/01-area-filter.md` — area filter\n"
        entries = parse_todo(todo)
        active = actionable_entries(entries)
        check("parses all open bullets", len(entries) == 5)
        check("ignores report-gated and dormant sections", len(active) == 3)
        tickets = load_tickets(scratch)
        check(
            "loads only non-retired tickets",
            [t.path for t in tickets]
            == ["alpha/issues/01-area-filter.md", "beta/issues/03-beta-ticket.md"],
        )
        check(
            "tokenizes both **Backlog:** and **Backlog**: lines",
            "character" in tickets[0].tokens and "legacy" in tickets[1].tokens,
        )
        actionable, misses, board_missing = audit(todo, scratch, board)
        check(
            "covered bullet matches ticket; two-token boilerplate overlap does not",
            len(actionable) == 3
            and [e.text for e, _ in misses]
            == [
                "Totally uncovered widget frobnicator",
                "Widget frobnicator coverage report details",
            ],
        )
        check("matched ticket on board has no warning", board_missing == [])
        _, _, missing_board = audit(todo, scratch, "no row here\n")
        check(
            "matched ticket absent from board flagged",
            missing_board == ["alpha/issues/01-area-filter.md"],
        )
        check(
            "report returns 1 for unticketed entries",
            report(actionable, misses, board_missing) == 1,
        )
        clean_todo = todo.replace(
            "- [ ] Totally uncovered widget frobnicator\n", ""
        ).replace("- [ ] Widget frobnicator coverage report details\n", "")
        clean_actionable, clean_misses, clean_missing = audit(
            clean_todo, scratch, board
        )
        check(
            "report returns 0 when covered and on board",
            report(clean_actionable, clean_misses, clean_missing) == 0,
        )

    failed = [name for name, ok in checks if not ok]
    print(
        f"check-todo-coverage self-test: {len(checks) - len(failed)}/{len(checks)} passed"
    )
    return 1 if failed else 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", default=str(REPO_ROOT))
    parser.add_argument("--todo")
    parser.add_argument("--scratch")
    parser.add_argument("--board")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    root = Path(args.root).resolve()
    todo_path = Path(args.todo) if args.todo else root / "TODO.md"
    scratch_root = Path(args.scratch) if args.scratch else root / ".scratch"
    board_path = Path(args.board) if args.board else scratch_root / "board.md"
    try:
        todo_text = todo_path.read_text(encoding="utf-8")
    except OSError as exc:
        print(f"todo-coverage: cannot read {todo_path}: {exc}", file=sys.stderr)
        return 1
    board_text = None
    if board_path.exists():
        try:
            board_text = board_path.read_text(encoding="utf-8")
        except OSError as exc:
            print(f"todo-coverage: cannot read {board_path}: {exc}", file=sys.stderr)
            return 1
    actionable, misses, board_missing = audit(todo_text, scratch_root, board_text)
    return report(actionable, misses, board_missing)


if __name__ == "__main__":
    raise SystemExit(main())
