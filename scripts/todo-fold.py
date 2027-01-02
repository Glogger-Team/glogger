#!/usr/bin/env python3
"""Fold local .scratch/inbox captures into TODO.md as a docs-only PR.

Capture is local and uncommitted (`.scratch/inbox/*.md`, gitignored); this
script appends unmatched `- ` bullets to `TODO.md` as open `- [ ]` Backlog
entries (text verbatim) under a dated `## Inbox fold YYYY-MM-DD` heading
(above the dormant appendix), opens a docs-only PR, and lets
`.github/workflows/docs-automerge.yml` squash-merge it once the `Lint`
workflow succeeds. Idempotent: bullets already in `TODO.md` are pruned from
the inbox on the next run (no PR). Folded bullets are recorded in the local
`.scratch/todo-fold-receipt.json` receipt, which suppresses re-folding them
until the PR merges — captures from an unmerged or closed fold PR stay in
the inbox but are not re-folded unless their receipt keys are cleared.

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
  python scripts/todo-fold.py --check-closeout [--branch BRANCH] [--base REF] [--force]
  python scripts/todo-fold.py --self-test

`--check-closeout` is the single-owner guard for the ticket PR's docs-only
closeout commit: it exits 1 when another open PR already touches `TODO.md`,
telling the worker to defer its `TODO.md` hunk or rebase before push. The
owner query runs before the branch-changes-TODO check, so it also blocks
the documented "before adding the hunk" flow. `--force` overrides the
owner block (warning; use only when the owner PR is long-lived/tabled and
the user approved). It fails open (exit 0 with a warning) when git/gh
cannot be queried (including a missing `gh` binary or a query timeout),
or when HEAD is detached (pass `--branch`).
"""

from __future__ import annotations

import contextlib
import io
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
    cmd: list[str],
    cwd: Path,
    env: dict[str, str] | None = None,
    timeout: float | None = None,
) -> subprocess.CompletedProcess[str]:
    proc = subprocess.run(
        cmd,
        cwd=str(cwd),
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
        env=env,
        timeout=timeout,
    )
    if proc.returncode != 0:
        detail = proc.stderr.strip() or proc.stdout.strip()
        raise RuntimeError(f"{' '.join(cmd)} failed: {detail}")
    return proc


def repo_slug(root: Path, run_fn=run) -> str:
    remote = run_fn(["git", "remote", "get-url", "origin"], root).stdout.strip()
    match = re.search(r"github\.com[:/]([^/]+/[^/]+?)(?:\.git)?$", remote)
    if not match:
        raise RuntimeError(f"cannot derive owner/repo from origin remote: {remote}")
    return match.group(1)


def parse_open_prs(raw: str) -> list[dict]:
    try:
        data = json.loads(raw or "[]")
    except json.JSONDecodeError as exc:
        raise RuntimeError(f"cannot parse gh pr list JSON: {exc}") from exc
    if not isinstance(data, list) or any(not isinstance(item, dict) for item in data):
        raise RuntimeError("invalid gh pr list JSON: expected list of objects")
    return data


def pr_file_paths(pr: dict) -> list[str]:
    files = pr.get("files")
    if not isinstance(files, list):
        return []
    paths: list[str] = []
    for item in files:
        path = item.get("path") if isinstance(item, dict) else item
        if isinstance(path, str) and path:
            paths.append(path)
    return paths


def other_todo_prs(prs: list[dict], branch: str) -> list[tuple[int, str]]:
    """Open PRs other than `branch` whose changed files include TODO.md."""
    owners: list[tuple[int, str]] = []
    for pr in prs:
        head = pr.get("headRefName")
        if not isinstance(head, str) or head == branch:
            continue
        if TODO_NAME not in pr_file_paths(pr):
            continue
        number = pr.get("number")
        owners.append((number if isinstance(number, int) else 0, head))
    return sorted(owners)


def branch_touches_todo(root: Path, base: str, run_fn=run) -> bool:
    status = run_fn(["git", "status", "--porcelain", "--", TODO_NAME], root).stdout
    if status.strip():
        return True
    merge_base = run_fn(["git", "merge-base", base, "HEAD"], root).stdout.strip()
    diff = run_fn(
        ["git", "diff", "--name-only", f"{merge_base}..HEAD", "--", TODO_NAME], root
    ).stdout
    return bool(diff.strip())


GH_QUERY_TIMEOUT = 20.0


def _run_gh_query(run_fn, root: Path, cmd: list[str]) -> str:
    if run_fn is run:
        return run(cmd, root, timeout=GH_QUERY_TIMEOUT).stdout
    return run_fn(cmd, root).stdout


def check_todo_closeout(
    root: Path,
    *,
    branch: str | None = None,
    base: str = "origin/main",
    force: bool = False,
    run_fn=run,
) -> int:
    """Fail closed (exit 1) when another open PR already touches TODO.md.

    TODO.md closeout edits are single-owner: at most one open PR may carry a
    TODO.md hunk at a time. The owner query runs before the branch-changes
    check so the guard also applies before the hunk is added. Fails open
    (exit 0 with a warning) when git/gh cannot be queried so an offline
    worker is never blocked.
    """
    fail_open = (RuntimeError, OSError, subprocess.TimeoutExpired)
    if branch is None:
        try:
            branch = run_fn(
                ["git", "rev-parse", "--abbrev-ref", "HEAD"], root
            ).stdout.strip()
        except fail_open as exc:
            print(
                "todo-fold: check-closeout: cannot resolve current branch "
                f"({exc}); skipping."
            )
            return 0
    if branch == "HEAD":
        print(
            "todo-fold: check-closeout: detached HEAD — cannot identify the "
            "current branch; pass --branch BRANCH or verify manually that no "
            "other open PR touches "
            f"{TODO_NAME}; skipping."
        )
        return 0
    if force:
        print(
            "todo-fold: check-closeout: --force overriding the single-owner "
            f"check; verify by hand that no other open PR touches {TODO_NAME} "
            "before pushing."
        )
        return 0
    try:
        slug = repo_slug(root, run_fn)
        raw = _run_gh_query(
            run_fn,
            root,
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
                "number,headRefName,files",
            ],
        )
        owners = other_todo_prs(parse_open_prs(raw), branch)
    except fail_open as exc:
        print(
            "todo-fold: check-closeout: cannot query open PRs "
            f"({exc}); failing open — verify no other open PR touches "
            f"{TODO_NAME} before pushing."
        )
        return 0
    if owners:
        refs = ", ".join(f"#{number} ({head})" for number, head in owners)
        print(
            f"todo-fold: check-closeout: another open PR touches {TODO_NAME}: {refs}. "
            "TODO.md closeout edits are single-owner: defer your TODO.md hunk to a "
            "post-merge docs commit/PR after that PR lands, or wait for it to merge "
            "and rebase (keeping main's deletions + your bullet's removal) before "
            "push — see docs/agents/workflow-contract.md § Ticket and backlog workflow."
        )
        return 1
    try:
        touches = branch_touches_todo(root, base, run_fn)
    except fail_open as exc:
        print(
            f"todo-fold: check-closeout: cannot diff against {base} ({exc}); skipping."
        )
        return 0
    if not touches:
        print(
            f"todo-fold: check-closeout: no other open PR touches {TODO_NAME}; "
            f"branch does not change {TODO_NAME}; clear."
        )
        return 0
    print(f"todo-fold: check-closeout: no other open PR touches {TODO_NAME}; clear.")
    return 0


def fold_inbox(
    root: Path,
    from_hook: bool,
    *,
    run_fn=run,
    write_receipt_fn=write_receipt,
) -> int:
    def note(message: str) -> None:
        if not from_hook:
            print(message)

    branch_proc = run_fn(["git", "rev-parse", "--abbrev-ref", "HEAD"], root)
    if branch_proc.stdout.strip() != "main":
        note("todo-fold: not on main; skipping.")
        return 0
    dirty = run_fn(["git", "status", "--porcelain", "--untracked-files=no"], root)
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
    local_main = run_fn(["git", "rev-parse", "main"], root).stdout.strip()
    origin_main = run_fn(["git", "rev-parse", "origin/main"], root).stdout.strip()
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

    # Consume receipt keys BEFORE pruning captures. If the receipt write
    # fails, the inbox files stay intact: pruning first then failing would
    # leave stale suppression keys on disk for captures already deleted,
    # silently suppressing a future identical capture.
    consumed_receipt = receipt_keys & matched
    if consumed_receipt:
        receipt_keys -= consumed_receipt
        write_receipt_fn(receipt_path, receipt_keys)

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

    if not unmatched:
        if pruned_any:
            note("todo-fold: pruned folded captures; nothing new to fold.")
        return 0

    slug = repo_slug(root, run_fn)
    open_prs = run_fn(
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
        run_fn(
            ["git", "worktree", "add", "-b", branch, str(worktree), "main"],
            root,
            env=skip_hook_env,
        )
        (worktree / TODO_NAME).write_text(new_todo, encoding="utf-8", newline="\n")
        run_fn(["git", "add", TODO_NAME], worktree)
        body = (
            f"Folded {len(unmatched)} inbox capture(s) into `{TODO_NAME}` "
            f"under `{heading}`."
        )
        run_fn(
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
        run_fn(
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
        write_receipt_fn(receipt_path, receipt_keys)
        created = run_fn(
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
            write_receipt_fn(receipt_path, receipt_keys)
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

    # Executable failure-path drills for fold_inbox against a real temp git
    # repo + bare origin. gh commands are intercepted by an injected runner
    # and receipt writes by an injected writer, so no source inspection or
    # real network/GitHub call is involved.
    def clean_git_env() -> dict[str, str]:
        # Strip GIT_* exported by an outer commit/hook; scratch repos must
        # not inherit the caller's index/worktree context.
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update(
            GIT_AUTHOR_NAME="Test",
            GIT_AUTHOR_EMAIL="t@t",
            GIT_COMMITTER_NAME="Test",
            GIT_COMMITTER_EMAIL="t@t",
        )
        return env

    @contextlib.contextmanager
    def patched_environ(env: dict[str, str]):
        old = os.environ.copy()
        os.environ.clear()
        os.environ.update(env)
        try:
            yield
        finally:
            os.environ.clear()
            os.environ.update(old)

    def git_out(args: list[str], cwd: Path) -> str:
        proc = subprocess.run(
            ["git", *args],
            cwd=str(cwd),
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
            env=clean_git_env(),
        )
        return proc.stdout

    def make_fold_repo(
        tmp: Path,
        *,
        todo: str = "# TODO\n\n- [ ] Existing\n",
        inbox: str = "- New capture\n",
        receipt: set[str] | None = None,
    ) -> tuple[Path, Path]:
        env = clean_git_env()
        bare = tmp / "origin.git"
        repo = tmp / "repo"
        repo.mkdir()
        subprocess.run(
            ["git", "init", "--bare", "-q", str(bare)],
            check=True,
            env=env,
            capture_output=True,
        )
        subprocess.run(
            ["git", "init", "-q", "-b", "main"],
            cwd=repo,
            check=True,
            env=env,
            capture_output=True,
        )
        subprocess.run(
            ["git", "config", "user.email", "t@t"],
            cwd=repo,
            check=True,
            env=env,
        )
        subprocess.run(
            ["git", "config", "user.name", "t"],
            cwd=repo,
            check=True,
            env=env,
        )
        (repo / TODO_NAME).write_text(todo, encoding="utf-8", newline="\n")
        inbox_dir = repo / ".scratch" / "inbox"
        inbox_dir.mkdir(parents=True)
        (inbox_dir / "notes.md").write_text(inbox, encoding="utf-8", newline="\n")
        if receipt is not None:
            (repo / FOLD_RECEIPT_REL).write_text(
                json.dumps(sorted(receipt)), encoding="utf-8", newline="\n"
            )
        subprocess.run(
            ["git", "add", TODO_NAME],
            cwd=repo,
            check=True,
            env=env,
            capture_output=True,
        )
        subprocess.run(
            ["git", "commit", "-qm", "init"],
            cwd=repo,
            check=True,
            env=env,
            capture_output=True,
        )
        subprocess.run(
            ["git", "remote", "add", "origin", str(bare)],
            cwd=repo,
            check=True,
            env=env,
            capture_output=True,
        )
        subprocess.run(
            ["git", "push", "-q", "-u", "origin", "main"],
            cwd=repo,
            check=True,
            env=env,
            capture_output=True,
        )
        return repo, bare

    def fake_runner(*, fail_pr_create: bool = False):
        def runner(cmd, cwd, env=None):
            if cmd[:3] == ["git", "remote", "get-url"]:
                return subprocess.CompletedProcess(
                    cmd, 0, stdout="https://github.com/Test/Repo.git\n", stderr=""
                )
            if cmd[:3] == ["gh", "pr", "list"]:
                return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")
            if cmd[:3] == ["gh", "pr", "create"]:
                if fail_pr_create:
                    raise RuntimeError("gh pr create failed: injected")
                return subprocess.CompletedProcess(
                    cmd,
                    0,
                    stdout="https://github.com/Test/Repo/pull/1\n",
                    stderr="",
                )
            return run(cmd, cwd, env)

        return runner

    def fold_branches(cwd: Path) -> list[str]:
        out = git_out(["branch", "--list", "docs/todo-fold-*"], cwd)
        return [
            line.replace("* ", "").strip() for line in out.splitlines() if line.strip()
        ]

    def worktree_registered_count(repo: Path) -> int:
        return sum(
            1
            for line in git_out(["worktree", "list", "--porcelain"], repo).splitlines()
            if line.startswith("worktree ")
        )

    def cleanup_intact(repo: Path, bare: Path) -> bool:
        return (
            not fold_branches(repo)
            and not fold_branches(bare)
            and worktree_registered_count(repo) == 1
        )

    # Receipt consume write failure happens before inbox pruning: the
    # capture and the on-disk receipt keys stay intact for a later retry.
    with tempfile.TemporaryDirectory() as tmp:
        repo, _bare = make_fold_repo(
            Path(tmp),
            todo="# TODO\n\n- [ ] Already folded\n",
            inbox="- Already folded\n",
            receipt={"Already folded"},
        )

        def fail_consume(path: Path, keys: set[str]) -> None:
            raise OSError("injected consume receipt write failure")

        with patched_environ(clean_git_env()):
            try:
                fold_inbox(
                    repo,
                    False,
                    run_fn=fake_runner(),
                    write_receipt_fn=fail_consume,
                )
                consume_raised = False
            except OSError:
                consume_raised = True
        inbox_path = repo / ".scratch" / "inbox" / "notes.md"
        check(
            "consume receipt write failure preserves inbox capture",
            consume_raised
            and inbox_path.is_file()
            and "Already folded" in inbox_path.read_text(encoding="utf-8"),
            f"raised={consume_raised} exists={inbox_path.is_file()}",
        )
        check(
            "consume receipt write failure keeps receipt keys on disk",
            read_receipt(repo / FOLD_RECEIPT_REL) == {"Already folded"},
        )

    # Pre-PR receipt write failure: rollback write runs, remote branch and
    # local worktree/branch are cleaned up.
    with tempfile.TemporaryDirectory() as tmp:
        repo, bare = make_fold_repo(Path(tmp))
        receipt_calls: list[set[str]] = []

        def fail_first_receipt(path: Path, keys: set[str]) -> None:
            receipt_calls.append(set(keys))
            if len(receipt_calls) == 1:
                raise OSError("injected pre-PR receipt write failure")
            write_receipt(path, keys)

        with patched_environ(clean_git_env()):
            try:
                fold_inbox(
                    repo,
                    False,
                    run_fn=fake_runner(),
                    write_receipt_fn=fail_first_receipt,
                )
                pre_pr_raised = False
            except OSError:
                pre_pr_raised = True
        check(
            "pre-PR receipt write failure re-raises and rolls back",
            pre_pr_raised
            and len(receipt_calls) == 2
            and not (repo / FOLD_RECEIPT_REL).exists(),
            f"raised={pre_pr_raised} calls={receipt_calls}",
        )
        check(
            "pre-PR receipt write failure cleans branch and worktree",
            cleanup_intact(repo, bare),
        )

    # PR create failure: receipt rolls back to its prior keys and cleanup
    # deletes the pushed remote branch too.
    with tempfile.TemporaryDirectory() as tmp:
        repo, bare = make_fold_repo(Path(tmp), receipt={"prior key"})
        with patched_environ(clean_git_env()):
            try:
                fold_inbox(repo, False, run_fn=fake_runner(fail_pr_create=True))
                pr_failed = False
            except RuntimeError as exc:
                pr_failed = "injected" in str(exc)
        check(
            "PR create failure rolls receipt back to prior keys",
            pr_failed and read_receipt(repo / FOLD_RECEIPT_REL) == {"prior key"},
            f"failed={pr_failed}",
        )
        check(
            "PR create failure deletes remote branch and worktree",
            cleanup_intact(repo, bare),
        )

    # Rollback write failure: warning is printed, the original error still
    # propagates, and branch/worktree cleanup still runs.
    with tempfile.TemporaryDirectory() as tmp:
        repo, bare = make_fold_repo(Path(tmp))

        def always_fail_receipt(path: Path, keys: set[str]) -> None:
            raise OSError("injected receipt write failure")

        stderr = io.StringIO()
        with patched_environ(clean_git_env()), contextlib.redirect_stderr(stderr):
            try:
                fold_inbox(
                    repo,
                    False,
                    run_fn=fake_runner(),
                    write_receipt_fn=always_fail_receipt,
                )
                rollback_raised = False
            except OSError:
                rollback_raised = True
        check(
            "rollback failure warns and re-raises",
            rollback_raised and "receipt rollback failed" in stderr.getvalue(),
            stderr.getvalue(),
        )
        check(
            "rollback failure still deletes remote branch and worktree",
            cleanup_intact(repo, bare),
        )

    # Success path: TODO/receipt written, local branch + worktree removed,
    # pushed PR branch left on origin for the open PR.
    with tempfile.TemporaryDirectory() as tmp:
        repo, bare = make_fold_repo(Path(tmp))
        with patched_environ(clean_git_env()):
            rc = fold_inbox(repo, False, run_fn=fake_runner())
        remote_branches = fold_branches(bare)
        folded_todo = (
            git_out(["show", f"refs/heads/{remote_branches[0]}:{TODO_NAME}"], bare)
            if len(remote_branches) == 1
            else ""
        )
        check(
            "fold success writes TODO and receipt",
            rc == 0
            and "- [ ] New capture" in folded_todo
            and read_receipt(repo / FOLD_RECEIPT_REL) == {normalize("New capture")},
            f"branches={remote_branches} folded={folded_todo!r}",
        )
        check(
            "fold success cleans local branch and worktree",
            rc == 0
            and not fold_branches(repo)
            and len(fold_branches(bare)) == 1
            and worktree_registered_count(repo) == 1,
            f"local={fold_branches(repo)} remote={fold_branches(bare)}",
        )
    # Closeout single-owner guard pins (pure parsing + injected runner; no
    # network or gh call in self-test).
    parsed_prs = parse_open_prs(
        json.dumps(
            [
                {
                    "number": 3,
                    "headRefName": "feature/one",
                    "files": [{"path": "TODO.md"}, {"path": "scripts/todo-fold.py"}],
                },
                {
                    "number": 4,
                    "headRefName": "feature/two",
                    "files": [{"path": "README.md"}],
                },
                {
                    "number": 5,
                    "headRefName": "feature/three",
                    "files": [{"path": "TODO.md"}],
                },
            ]
        )
    )
    check(
        "closeout guard finds other TODO PRs",
        other_todo_prs(parsed_prs, "feature/three") == [(3, "feature/one")],
        other_todo_prs(parsed_prs, "feature/three"),
    )
    try:
        parse_open_prs("{not json")
        bad_pr_json = False
    except RuntimeError:
        bad_pr_json = True
    check("closeout guard rejects invalid gh JSON", bad_pr_json)

    def fake_closeout_runner(
        *,
        branch="feature/mine",
        status="",
        committed="",
        prs="[]",
        fail_gh=None,
        fail_branch=False,
        fail_merge_base=False,
    ):
        def runner(cmd, cwd, env=None):
            if cmd[:2] == ["git", "rev-parse"] and "--abbrev-ref" in cmd:
                if fail_branch:
                    raise RuntimeError("not a git repository")
                return subprocess.CompletedProcess(
                    cmd, 0, stdout=f"{branch}\n", stderr=""
                )
            if cmd[:2] == ["git", "status"]:
                return subprocess.CompletedProcess(cmd, 0, stdout=status, stderr="")
            if cmd[:2] == ["git", "merge-base"]:
                if fail_merge_base:
                    raise RuntimeError("no merge base")
                return subprocess.CompletedProcess(
                    cmd, 0, stdout="base123\n", stderr=""
                )
            if cmd[:2] == ["git", "diff"]:
                return subprocess.CompletedProcess(cmd, 0, stdout=committed, stderr="")
            if cmd[:3] == ["git", "remote", "get-url"]:
                return subprocess.CompletedProcess(
                    cmd,
                    0,
                    stdout="https://github.com/Test/Repo.git\n",
                    stderr="",
                )
            if cmd[:3] == ["gh", "pr", "list"]:
                if fail_gh is not None:
                    raise fail_gh
                return subprocess.CompletedProcess(cmd, 0, stdout=prs, stderr="")
            raise AssertionError(f"unexpected command: {cmd}")

        return runner

    def run_guard(runner, force=False):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = check_todo_closeout(Path("."), force=force, run_fn=runner)
        return rc, out.getvalue()

    other_todo_prs_json = json.dumps(
        [
            {
                "number": 7,
                "headRefName": "feature/other",
                "files": [{"path": "TODO.md"}],
            }
        ]
    )
    rc, out = run_guard(
        fake_closeout_runner(status=" M TODO.md\n", prs=other_todo_prs_json)
    )
    check(
        "closeout guard blocks when another PR owns TODO.md",
        rc == 1 and "#7" in out and "defer" in out,
        f"rc={rc} out={out!r}",
    )
    rc, out = run_guard(
        fake_closeout_runner(status="", committed="", prs=other_todo_prs_json)
    )
    check(
        "closeout guard blocks before the branch adds a TODO.md hunk",
        rc == 1 and "#7" in out,
        f"rc={rc} out={out!r}",
    )
    rc, out = run_guard(fake_closeout_runner(status="", committed="", prs="[]"))
    check(
        "closeout guard clear when no owner and branch untouched",
        rc == 0 and "does not change TODO.md" in out,
        f"rc={rc} out={out!r}",
    )
    rc, out = run_guard(fake_closeout_runner(committed="TODO.md\n", prs="[]"))
    check(
        "closeout guard passes when no other PR touches TODO.md",
        rc == 0 and "no other open PR" in out,
        f"rc={rc} out={out!r}",
    )
    rc, out = run_guard(
        fake_closeout_runner(
            status=" M TODO.md\n",
            prs=json.dumps(
                [
                    {
                        "number": 8,
                        "headRefName": "feature/mine",
                        "files": [{"path": "TODO.md"}],
                    },
                    {
                        "number": 9,
                        "headRefName": "feature/docs",
                        "files": [{"path": "README.md"}],
                    },
                ]
            ),
        )
    )
    check(
        "closeout guard ignores own PR and non-TODO PRs",
        rc == 0 and "no other open PR" in out,
        f"rc={rc} out={out!r}",
    )
    rc, out = run_guard(
        fake_closeout_runner(status=" M TODO.md\n", fail_gh=RuntimeError("gh exited 1"))
    )
    check(
        "closeout guard fails open when gh query fails",
        rc == 0 and "failing open" in out,
        f"rc={rc} out={out!r}",
    )
    rc, out = run_guard(
        fake_closeout_runner(status=" M TODO.md\n", fail_gh=FileNotFoundError("gh"))
    )
    check(
        "closeout guard fails open when gh binary is missing",
        rc == 0 and "failing open" in out,
        f"rc={rc} out={out!r}",
    )
    rc, out = run_guard(
        fake_closeout_runner(
            status=" M TODO.md\n",
            fail_gh=subprocess.TimeoutExpired(["gh", "pr", "list"], 20),
        )
    )
    check(
        "closeout guard fails open when gh query times out",
        rc == 0 and "failing open" in out,
        f"rc={rc} out={out!r}",
    )
    # Real wiring: _run_gh_query passes GH_QUERY_TIMEOUT to run(), and run()
    # forwards timeout to subprocess.run (raising TimeoutExpired).
    saved_run = globals()["run"]
    recorded_timeouts: list[float | None] = []

    def _recording_run(cmd, cwd, env=None, timeout=None):
        recorded_timeouts.append(timeout)
        return subprocess.CompletedProcess(cmd, 0, "[]", "")

    globals()["run"] = _recording_run
    try:
        out = _run_gh_query(run, Path("."), ["gh", "pr", "list"])
        check(
            "_run_gh_query passes GH_QUERY_TIMEOUT to run",
            out == "[]" and recorded_timeouts == [GH_QUERY_TIMEOUT],
            f"out={out!r} timeouts={recorded_timeouts!r}",
        )
    finally:
        globals()["run"] = saved_run
    try:
        run(
            [sys.executable, "-c", "import time; time.sleep(0.5)"],
            Path("."),
            timeout=0.05,
        )
        timed_out = False
    except subprocess.TimeoutExpired:
        timed_out = True
    check("run forwards timeout to subprocess.run", timed_out)
    rc, out = run_guard(fake_closeout_runner(fail_branch=True))
    check(
        "closeout guard fails open when current branch cannot be resolved",
        rc == 0 and "cannot resolve current branch" in out,
        f"rc={rc} out={out!r}",
    )
    rc, out = run_guard(fake_closeout_runner(branch="HEAD"))
    check(
        "closeout guard fails open on detached HEAD",
        rc == 0 and "--branch" in out,
        f"rc={rc} out={out!r}",
    )
    rc, out = run_guard(
        fake_closeout_runner(status="", committed="TODO.md\n", fail_merge_base=True)
    )
    check(
        "closeout guard fails open when git diff against base fails",
        rc == 0 and "cannot diff against" in out,
        f"rc={rc} out={out!r}",
    )
    rc, out = run_guard(
        fake_closeout_runner(status=" M TODO.md\n", prs=other_todo_prs_json),
        force=True,
    )
    check(
        "closeout guard --force overrides an owner PR with a warning",
        rc == 0 and "overriding" in out,
        f"rc={rc} out={out!r}",
    )
    check(
        "closeout guard parses --branch/--base",
        parse_check_closeout_args(["--branch", "feature/x", "--base", "main"])
        == ("feature/x", "main", False),
    )
    check(
        "closeout guard parses --force",
        parse_check_closeout_args(["--force"]) == (None, "origin/main", True),
    )
    try:
        parse_check_closeout_args(["--branch"])
        missing_branch_value = False
    except ValueError:
        missing_branch_value = True
    check("closeout guard rejects missing option value", missing_branch_value)
    try:
        parse_check_closeout_args(["--bogus"])
        unknown_arg = False
    except ValueError:
        unknown_arg = True
    check("closeout guard rejects unknown arguments", unknown_arg)
    print(f"todo-fold self-test: {passed}/{total} passed")
    return 0 if passed == total else 1


def parse_check_closeout_args(args: list[str]) -> tuple[str | None, str, bool]:
    branch: str | None = None
    base = "origin/main"
    force = False
    i = 0
    while i < len(args):
        arg = args[i]
        if arg in ("--branch", "--base"):
            if i + 1 >= len(args):
                raise ValueError(f"todo-fold: {arg} requires a value")
            if arg == "--branch":
                branch = args[i + 1]
            else:
                base = args[i + 1]
            i += 2
            continue
        if arg == "--force":
            force = True
            i += 1
            continue
        raise ValueError(f"todo-fold: unknown argument(s): {arg}")
    return branch, base, force


def main(argv: list[str] | None = None) -> int:
    args = (argv if argv is not None else sys.argv)[1:]
    if args == ["--self-test"]:
        return self_test()
    if "--check-closeout" in args:
        rest = [arg for arg in args if arg != "--check-closeout"]
        try:
            branch, base, force = parse_check_closeout_args(rest)
        except ValueError as exc:
            print(str(exc), file=sys.stderr)
            return 2
        try:
            return check_todo_closeout(ROOT, branch=branch, base=base, force=force)
        except Exception as exc:  # noqa: BLE001 - CLI boundary maps any failure to stderr
            print(f"todo-fold: {exc}", file=sys.stderr)
            return 1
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
