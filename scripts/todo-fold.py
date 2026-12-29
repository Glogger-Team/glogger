#!/usr/bin/env python3
"""Fold local .scratch/inbox captures into TODO.md as a docs-only PR.

Capture is local and uncommitted (`.scratch/inbox/*.md`, gitignored); this
script appends unmatched `- ` bullets to `TODO.md` as open `- [ ]` Backlog
entries (text verbatim) under a dated `## Inbox fold YYYY-MM-DD` heading
(above the dormant appendix), opens a docs-only PR, and lets
`.github/workflows/docs-automerge.yml` squash-merge it once the `Lint`
workflow succeeds. Idempotent: bullets already in `TODO.md` are pruned from
the inbox on the next run (no PR), so a closed fold PR loses nothing.

Runs from the main checkout on branch `main` with no tracked changes,
`.scratch/inbox/*.md` present, and local `main` at `origin/main` after a
fetch; fold-PR creation is skipped while any PR is open (fold or other).
The local `post-merge` and `post-rewrite` hooks installed by
`scripts/setup-hooks.py` (rebase pulls delegate `post-rewrite` to
`post-merge`) invoke it with `--from-hook` after `main` moves. Skips
silently when there is nothing to do. Commits/pushes with `--no-verify`
inside a throwaway worktree: the change is a mechanical docs append and
the PR's Lint run gates the auto-merge.

Usage:
  python scripts/todo-fold.py [--from-hook]
  python scripts/todo-fold.py --self-test
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from datetime import date, datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INBOX_REL = Path(".scratch") / "inbox"
FOLD_RECEIPT_REL = Path(".scratch") / "todo-fold-receipt.json"
TODO_NAME = "TODO.md"
FOLD_HEADING_PREFIX = "## Inbox fold "
FOLD_BRANCH_PREFIX = "docs/todo-fold-"
DORMANT_PREFIX = "## Dormant triggers"


def normalize(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip()


def bullet_text(line: str) -> str | None:
    if not line.startswith("- "):
        return None
    text = line[2:].strip()
    if text == "[ ]":
        return None
    if text.startswith("[ ] "):
        text = text[4:].strip()
    return text or None


def inbox_blocks(content: str) -> list[tuple[str, int, int]]:
    """Return (stitched text, start line, end line) per top-level bullet.

    Indented non-bullet lines are continuation lines stitched onto the
    preceding bullet; nested bullets stay ignored for capture text but remain
    inside the block's line range so pruning removes them with their parent.
    """
    content = content.lstrip("\ufeff")
    lines = content.splitlines()
    blocks: list[tuple[str, int, int]] = []
    i = 0
    while i < len(lines):
        text = bullet_text(lines[i])
        if text is None:
            i += 1
            continue
        start = i
        parts = [text]
        i += 1
        nested = False
        while i < len(lines):
            line = lines[i]
            if not line.strip() or not line[:1].isspace():
                break
            stripped = line.strip()
            if stripped.startswith("- "):
                nested = True
            elif not nested:
                parts.append(stripped)
            i += 1
        blocks.append((" ".join(parts).strip(), start, i))
    return blocks


def inbox_bullets(content: str) -> list[str]:
    return [text for text, _, _ in inbox_blocks(content)]


def todo_keys(content: str) -> set[str]:
    keys: set[str] = set()
    for line in content.splitlines():
        if line.startswith("- [ ] "):
            body = line[6:].strip()
        elif line.startswith("- "):
            body = line[2:].strip()
        else:
            continue
        if body:
            keys.add(normalize(body))
    return keys


def read_receipt(path: Path) -> set[str]:
    """Load folded inbox keys; missing file is empty, corrupt file fails closed."""
    if not path.is_file():
        return set()
    try:
        raw = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        raise RuntimeError(f"cannot read fold receipt {path}: {exc}") from exc
    if not isinstance(raw, list) or any(not isinstance(item, str) for item in raw):
        raise RuntimeError(f"invalid fold receipt {path}: expected JSON string list")
    return set(raw)


def write_receipt(path: Path, keys: set[str]) -> None:
    if not keys:
        if path.exists():
            path.unlink()
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = path.with_name(f"{path.name}.tmp")
    try:
        tmp_path.write_text(
            json.dumps(sorted(keys), indent=2) + "\n",
            encoding="utf-8",
            newline="\n",
        )
        tmp_path.replace(path)
    except Exception:
        try:
            tmp_path.unlink()
        except OSError:
            pass
        raise


def collect(
    file_contents: dict[Path, str], existing: set[str]
) -> tuple[set[str], list[str], dict[Path, list[str]]]:
    """Split inbox bullets into matched (already in TODO) and unique unmatched."""
    matched: set[str] = set()
    unmatched: list[str] = []
    seen: set[str] = set()
    per_file: dict[Path, list[str]] = {}
    for path, content in file_contents.items():
        bullets = inbox_bullets(content)
        per_file[path] = bullets
        for text in bullets:
            key = normalize(text)
            if key in existing:
                matched.add(key)
            elif key not in seen:
                seen.add(key)
                unmatched.append(text)
    return matched, unmatched, per_file


def foldable_unmatched(unmatched: list[str], receipt_keys: set[str]) -> list[str]:
    """Drop already-folded captures without treating them as prunable."""
    return [text for text in unmatched if normalize(text) not in receipt_keys]


def fold_todo(todo_text: str, unmatched: list[str], day: str) -> str:
    heading = f"{FOLD_HEADING_PREFIX}{day}"
    bullets = [f"- [ ] {text}" for text in unmatched]
    lines = todo_text.splitlines()
    if heading in lines:
        idx = lines.index(heading)
        end = len(lines)
        for j in range(idx + 1, len(lines)):
            if lines[j].startswith("## "):
                end = j
                break
        body_end = end
        while body_end > idx + 1 and not lines[body_end - 1].strip():
            body_end -= 1
        if body_end == idx + 1:
            new = lines[:body_end] + [""] + bullets
        else:
            new = lines[:body_end] + bullets
        if end < len(lines):
            new += [""] + lines[end:]
        return "\n".join(new) + "\n"
    dormant = next(
        (j for j, line in enumerate(lines) if line.startswith(DORMANT_PREFIX)),
        len(lines),
    )
    before = lines[:dormant]
    while before and not before[-1].strip():
        before.pop()
    after = lines[dormant:]
    new = before + ["", heading, ""] + bullets
    if after:
        new += [""] + after
    return "\n".join(new) + "\n"


def prune_content(content: str, matched: set[str]) -> str | None:
    """Drop matched bullets and their continuation lines; None if empty."""
    lines = content.splitlines()
    blocks = inbox_blocks(content)
    if not any(normalize(text) in matched for text, _, _ in blocks):
        return content
    out: list[str] = []
    pos = 0
    for text, start, end in blocks:
        out.extend(lines[pos:start])
        if normalize(text) not in matched:
            out.extend(lines[start:end])
        pos = end
    out.extend(lines[pos:])
    if not any(line.strip() for line in out):
        return None
    return "\n".join(out).rstrip() + "\n"


def run(
    cmd: list[str], cwd: Path, env: dict[str, str] | None = None
) -> subprocess.CompletedProcess[str]:
    proc = subprocess.run(
        cmd,
        cwd=str(cwd),
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
        env=env,
    )
    if proc.returncode != 0:
        detail = proc.stderr.strip() or proc.stdout.strip()
        raise RuntimeError(f"{' '.join(cmd)} failed: {detail}")
    return proc


def repo_slug(root: Path) -> str:
    remote = run(["git", "remote", "get-url", "origin"], root).stdout.strip()
    match = re.search(r"github\.com[:/]([^/]+/[^/]+?)(?:\.git)?$", remote)
    if not match:
        raise RuntimeError(f"cannot derive owner/repo from origin remote: {remote}")
    return match.group(1)


def fold_inbox(root: Path, from_hook: bool) -> int:
    def note(message: str) -> None:
        if not from_hook:
            print(message)

    branch_proc = run(["git", "rev-parse", "--abbrev-ref", "HEAD"], root)
    if branch_proc.stdout.strip() != "main":
        note("todo-fold: not on main; skipping.")
        return 0
    dirty = run(["git", "status", "--porcelain", "--untracked-files=no"], root)
    if dirty.stdout.strip():
        note("todo-fold: main checkout has tracked changes; skipping.")
        return 0
    inbox_dir = root / INBOX_REL
    if not inbox_dir.is_dir():
        return 0
    if not any(inbox_dir.glob("*.md")):
        return 0
    fetch = subprocess.run(
        ["git", "fetch", "origin", "main"],
        cwd=str(root),
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    if fetch.returncode != 0:
        note("todo-fold: cannot fetch origin/main; skipping.")
        return 0
    local_main = run(["git", "rev-parse", "main"], root).stdout.strip()
    origin_main = run(["git", "rev-parse", "origin/main"], root).stdout.strip()
    if local_main != origin_main:
        note("todo-fold: local main is not at origin/main; pull first, then fold.")
        return 0
    todo_path = root / TODO_NAME
    if not todo_path.is_file():
        raise RuntimeError(f"{TODO_NAME} not found at {root}")
    todo_text = todo_path.read_text(encoding="utf-8-sig")
    receipt_path = root / FOLD_RECEIPT_REL
    receipt_keys = read_receipt(receipt_path)
    existing = todo_keys(todo_text)
    files = sorted(inbox_dir.glob("*.md"))
    contents: dict[Path, str] = {}
    for path in files:
        try:
            contents[path] = path.read_text(encoding="utf-8-sig")
        except UnicodeDecodeError as exc:
            raise RuntimeError(f"cannot decode inbox capture {path}: {exc}") from exc
    matched, unmatched, per_file = collect(contents, existing)
    unmatched = foldable_unmatched(unmatched, receipt_keys)

    pruned_any = False
    for path, bullets in per_file.items():
        if not any(normalize(text) in matched for text in bullets):
            continue
        new_content = prune_content(contents[path], matched)
        if new_content is None:
            path.unlink()
        else:
            path.write_text(new_content, encoding="utf-8", newline="\n")
        pruned_any = True

    consumed_receipt = receipt_keys & matched
    if consumed_receipt:
        receipt_keys -= consumed_receipt
        write_receipt(receipt_path, receipt_keys)

    if not unmatched:
        if pruned_any:
            note("todo-fold: pruned folded captures; nothing new to fold.")
        return 0

    slug = repo_slug(root)
    open_prs = run(
        [
            "gh",
            "pr",
            "list",
            "--repo",
            slug,
            "--state",
            "open",
            "--limit",
            "1000",
            "--json",
            "headRefName",
            "--jq",
            ".[].headRefName",
        ],
        root,
    ).stdout
    branches = [name for name in open_prs.splitlines() if name]
    if any(name.startswith(FOLD_BRANCH_PREFIX) for name in branches):
        note("todo-fold: an open fold PR already exists; skipping.")
        return 0
    if branches:
        note("todo-fold: another PR is open; skipping.")
        return 0

    day = date.today().isoformat()
    heading = f"{FOLD_HEADING_PREFIX}{day}"
    new_todo = fold_todo(todo_text, unmatched, day)
    branch = f"{FOLD_BRANCH_PREFIX}{datetime.now().strftime('%Y%m%d-%H%M%S')}"
    tmp_parent = Path(tempfile.mkdtemp(prefix="glogger-todo-fold-"))
    worktree = tmp_parent / "wt"
    skip_hook_env = {**os.environ, "GLOGGER_SKIP_POST_CHECKOUT": "1"}
    try:
        run(
            ["git", "worktree", "add", "-b", branch, str(worktree), "main"],
            root,
            env=skip_hook_env,
        )
        (worktree / TODO_NAME).write_text(new_todo, encoding="utf-8", newline="\n")
        run(["git", "add", TODO_NAME], worktree)
        body = (
            f"Folded {len(unmatched)} inbox capture(s) into `{TODO_NAME}` "
            f"under `{heading}`."
        )
        run(
            [
                "git",
                "commit",
                "--no-verify",
                "-m",
                "docs: fold inbox captures",
                "-m",
                body,
            ],
            worktree,
        )
        run(
            ["git", "push", "--no-verify", "origin", f"HEAD:refs/heads/{branch}"],
            worktree,
        )
    finally:
        remove_ok = True
        if worktree.exists():
            removed = subprocess.run(
                ["git", "worktree", "remove", "--force", str(worktree)],
                cwd=str(root),
                capture_output=True,
                text=True,
                encoding="utf-8",
                check=False,
            )
            if removed.returncode != 0:
                remove_ok = False
                detail = removed.stderr.strip() or removed.stdout.strip()
                print(
                    f"todo-fold: warning: worktree remove failed for {worktree}: "
                    f"{detail}",
                    file=sys.stderr,
                )
        subprocess.run(
            ["git", "branch", "-D", branch],
            cwd=str(root),
            capture_output=True,
            check=False,
        )
        if remove_ok:
            shutil.rmtree(tmp_parent, ignore_errors=True)

    pr_body = (
        f"Folds {len(unmatched)} local inbox capture(s) into `{TODO_NAME}` under "
        f"`{heading}`.\n\nGenerated by `mise run todo:fold`; docs-only — "
        "`docs-automerge` squash-merges on green Lint."
    )
    new_receipt_keys = {normalize(text) for text in unmatched}
    receipt_keys |= new_receipt_keys
    try:
        write_receipt(receipt_path, receipt_keys)
        created = run(
            [
                "gh",
                "pr",
                "create",
                "--repo",
                slug,
                "--base",
                "main",
                "--head",
                branch,
                "--title",
                "docs: fold inbox captures",
                "--body",
                pr_body,
            ],
            root,
        )
    except Exception:
        receipt_keys -= new_receipt_keys
        try:
            write_receipt(receipt_path, receipt_keys)
        except Exception as receipt_exc:  # noqa: BLE001 - best-effort rollback
            print(
                f"todo-fold: warning: receipt rollback failed: {receipt_exc}",
                file=sys.stderr,
            )
        subprocess.run(
            ["git", "push", "--no-verify", "origin", "--delete", branch],
            cwd=str(root),
            capture_output=True,
            check=False,
        )
        raise
    print(created.stdout.strip())
    return 0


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

    notes = "# notes\n\n- first capture\n  - nested ignored\n- [ ] boxed capture\n"
    check(
        "inbox bullets",
        inbox_bullets(notes) == ["first capture", "boxed capture"],
        inbox_bullets(notes),
    )
    check(
        "bom tolerated",
        inbox_bullets("\ufeff- first\n- second\n") == ["first", "second"],
        inbox_bullets("\ufeff- first\n- second\n"),
    )
    todo = (
        "# TODO\n\n- [ ] Existing entry\n\n## Inbox fold 2026-01-02\n\n"
        "- Folded bullet\n\n## Dormant triggers\n\n- [ ] dormant\n"
    )
    keys = todo_keys(todo)
    check(
        "todo keys include entries and folded",
        {"Existing entry", "Folded bullet", "dormant"} <= keys,
        keys,
    )
    new = fold_todo(todo, ["New capture — Effort: Small | Impact: Low"], "2026-12-28")
    check(
        "insert before dormant",
        "## Inbox fold 2026-12-28\n\n- [ ] New capture — Effort: Small | Impact: Low\n\n"
        "## Dormant triggers" in new,
        new,
    )
    check("dormant preserved", "- [ ] dormant" in new)
    todo2 = (
        "# TODO\n\n- [ ] A\n\n## Inbox fold 2026-12-28\n\n- [ ] One\n\n"
        "## Dormant triggers\n\n- [ ] D\n"
    )
    new2 = fold_todo(todo2, ["Two"], "2026-12-28")
    check(
        "append same day",
        "## Inbox fold 2026-12-28\n\n- [ ] One\n- [ ] Two\n\n## Dormant" in new2,
        new2,
    )
    empty_heading = (
        "# TODO\n\n## Inbox fold 2026-12-28\n\n## Dormant triggers\n\n- [ ] D\n"
    )
    new3 = fold_todo(empty_heading, ["New"], "2026-12-28")
    check(
        "empty same-day heading keeps blank line",
        "## Inbox fold 2026-12-28\n\n- [ ] New\n\n## Dormant triggers" in new3,
        new3,
    )
    no_dormant = "# TODO\n\n- [ ] A\n"
    new4 = fold_todo(no_dormant, ["B"], "2026-12-28")
    check(
        "no dormant exact trailing newline",
        new4 == "# TODO\n\n- [ ] A\n\n## Inbox fold 2026-12-28\n\n- [ ] B\n",
        repr(new4),
    )
    pruned = prune_content("- keep me\n- drop me\n", {normalize("drop me")})
    check("prune removes matched", pruned == "- keep me\n", repr(pruned))
    check(
        "prune deletes bullet-only file",
        prune_content("- drop me\n", {normalize("drop me")}) is None,
    )
    kept = prune_content("# Notes\n\n- drop me\n\ntext\n", {normalize("drop me")})
    check(
        "prune keeps prose",
        kept is not None and "text" in kept and "drop me" not in kept,
        repr(kept),
    )
    matched, unmatched, _ = collect(
        {Path("a.md"): "- one\n- two\n", Path("b.md"): "- two\n- three\n"},
        {normalize("one")},
    )
    check(
        "collect dedupes and matches",
        matched == {normalize("one")} and unmatched == ["two", "three"],
        (matched, unmatched),
    )
    stitched = "- wrapped capture line one\n  continued line two\n- [ ] next capture\n"
    check(
        "continuation lines stitched",
        inbox_bullets(stitched)
        == ["wrapped capture line one continued line two", "next capture"],
        inbox_bullets(stitched),
    )
    pruned_cont = prune_content(
        stitched, {normalize("wrapped capture line one continued line two")}
    )
    check(
        "prune removes continuation with bullet",
        pruned_cont == "- [ ] next capture\n",
        repr(pruned_cont),
    )
    check(
        "bare checkbox capture ignored",
        inbox_bullets("- [ ]\n- [ ]   \n- [ ] real\n") == ["real"],
        inbox_bullets("- [ ]\n- [ ]   \n- [ ] real\n"),
    )
    nested_pruned = prune_content(
        "- first capture\n  - nested ignored\n- [ ] boxed capture\n",
        {normalize("first capture")},
    )
    check(
        "prune removes nested lines with bullet",
        nested_pruned == "- [ ] boxed capture\n",
        repr(nested_pruned),
    )
    with tempfile.TemporaryDirectory() as tmp:
        receipt = Path(tmp) / "receipt.json"
        check("missing receipt is empty", read_receipt(receipt) == set())
        write_receipt(receipt, {"a", "b"})
        receipt_keys = read_receipt(receipt)
        check("receipt round-trips", receipt_keys == {"a", "b"}, receipt_keys)
        matched_r, unmatched_r, _ = collect({Path("a.md"): "- a\n- c\n"}, set())
        foldable_r = foldable_unmatched(unmatched_r, receipt_keys)
        check(
            "receipt suppresses re-fold without pruning absent TODO entry",
            matched_r == set() and foldable_r == ["c"] and receipt_keys == {"a", "b"},
            (matched_r, foldable_r, receipt_keys),
        )
        matched_todo, _, _ = collect({Path("a.md"): "- a\n"}, {"a"})
        receipt_keys -= matched_todo
        write_receipt(receipt, receipt_keys)
        check(
            "TODO-present match prunes and consumes receipt key",
            matched_todo == {"a"} and read_receipt(receipt) == {"b"},
            (matched_todo, read_receipt(receipt)),
        )
        bad = Path(tmp) / "bad.json"
        bad.write_text("{", encoding="utf-8")
        try:
            read_receipt(bad)
            corrupt_failed = False
        except RuntimeError:
            corrupt_failed = True
        check("corrupt receipt fails closed", corrupt_failed)
        write_receipt(receipt, set())
        check("empty receipt deleted", not receipt.exists())
    print(f"todo-fold self-test: {passed}/{total} passed")
    return 0 if passed == total else 1


def main(argv: list[str] | None = None) -> int:
    args = (argv if argv is not None else sys.argv)[1:]
    if args == ["--self-test"]:
        return self_test()
    unknown = [arg for arg in args if arg != "--from-hook"]
    if unknown:
        print(f"todo-fold: unknown argument(s): {' '.join(unknown)}", file=sys.stderr)
        return 2
    try:
        return fold_inbox(ROOT, "--from-hook" in args)
    except Exception as exc:  # noqa: BLE001 - CLI boundary maps any failure to stderr
        print(f"todo-fold: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
