#!/usr/bin/env python3
"""Safely inventory and clean the local gitignored `.scratch` workspace.

Retention rules (also printed by --help):
- Ephemeral (removable with --apply): top-level regular files in `.scratch`
  matching `pr-body.md` / `pr-body-<slug>.md` (PR body drafts),
  `pr-*-comment*.md` (PR closeout/comment drafts), or
  `pr-create-*.json` (PR create payload drafts).
- Protected (never deleted): `board.md`, `inbox/`, `PROMPTS.md`, `prompts/`,
  `notes.md`, `notes/`, `briefs/`, `spec.md`, `todo-fold-receipt.json`, and
  top-level feature directories containing `issues/` or `spec.md` (active
  specs/tickets).
- Unrecognized (never deleted; reported): everything else (backups, review
  logs, unknown files/directories, nested drafts).

Default invocation is a dry run that lists candidates and protected entries
without deleting anything. `--apply` deletes only recognized ephemeral files
and reports counts for deleted, protected, unrecognized, and failed entries.

Usage:
  python scripts/scratch-cleanup.py [--apply] [--root DIR]
  python scripts/scratch-cleanup.py --self-test
"""

from __future__ import annotations

import argparse
import contextlib
import io
import os
import re
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRATCH_NAME = ".scratch"
PR_BODY_RE = re.compile(r"^pr-body(?:-[A-Za-z0-9._-]+)?\.md$")
PR_COMMENT_RE = re.compile(r"^pr-[A-Za-z0-9._-]+-comment(?:-[A-Za-z0-9._-]+)?\.md$")
PR_CREATE_RE = re.compile(r"^pr-create(?:-[A-Za-z0-9._-]+)?\.json$")
PROTECTED_NAMES = {
    "board.md",
    "prompts.md",
    "notes.md",
    "spec.md",
    "todo-fold-receipt.json",
}
PROTECTED_DIRS = {"inbox", "prompts", "notes", "briefs"}
RETENTION_HELP = """retention rules:
  ephemeral   top-level .scratch/pr-body*.md, pr-*-comment*.md, pr-create-*.json drafts (deleted with --apply)
  protected   board.md, inbox/, PROMPTS.md, prompts/, notes.md, notes/, briefs/,
              spec.md, todo-fold-receipt.json, and feature dirs with issues/ or spec.md
  unrecognized  everything else (never deleted; reported for manual review)"""


@dataclass
class Classification:
    ephemeral: list[Path] = field(default_factory=list)
    protected: list[Path] = field(default_factory=list)
    unrecognized: list[Path] = field(default_factory=list)


def classify_entry(path: Path) -> str:
    name = path.name
    lower = name.lower()
    if path.is_symlink():
        return "unrecognized"
    if path.is_file() and (
        PR_BODY_RE.match(name) or PR_COMMENT_RE.match(name) or PR_CREATE_RE.match(name)
    ):
        return "ephemeral"
    if path.is_dir():
        if lower in PROTECTED_DIRS:
            return "protected"
        if (path / "issues").is_dir() or (path / "spec.md").is_file():
            return "protected"
        return "unrecognized"
    if lower in PROTECTED_NAMES:
        return "protected"
    return "unrecognized"


def classify(scratch: Path) -> Classification:
    result = Classification()
    entries = sorted(scratch.iterdir(), key=lambda p: p.name)
    for path in entries:
        kind = classify_entry(path)
        if kind == "ephemeral":
            result.ephemeral.append(path)
        elif kind == "protected":
            result.protected.append(path)
        else:
            result.unrecognized.append(path)
    return result


def display_name(path: Path) -> str:
    return f"{path.name}/" if path.is_dir() and not path.is_symlink() else path.name


def print_err(message: str) -> None:
    print(message, file=sys.stderr)


def apply_cleanup(
    classification: Classification, unlink_fn=None, err=print_err
) -> tuple[list[Path], list[tuple[Path, str]]]:
    unlink_fn = unlink_fn or (lambda path: path.unlink())
    deleted: list[Path] = []
    failed: list[tuple[Path, str]] = []
    for path in classification.ephemeral:
        try:
            unlink_fn(path)
        except OSError as exc:
            failed.append((path, str(exc)))
            err(f"scratch-cleanup: failed to delete {path}: {exc}")
        else:
            deleted.append(path)
    return deleted, failed


def run_cleanup(
    scratch: Path,
    *,
    apply: bool = False,
    out=print,
    err=print_err,
    unlink_fn=None,
) -> int:
    if not scratch.exists():
        out(f"scratch-cleanup: no {SCRATCH_NAME} workspace at {scratch}; nothing to do")
        return 0
    if not scratch.is_dir():
        err(f"scratch-cleanup: {scratch} exists but is not a directory")
        return 2
    classified = classify(scratch)
    deleted: list[Path] = []
    failed: list[tuple[Path, str]] = []
    if apply:
        deleted, failed = apply_cleanup(classified, unlink_fn=unlink_fn, err=err)
        out("scratch-cleanup: apply")
        out(f"ephemeral deleted ({len(deleted)}):")
        for path in deleted:
            out(f"  {display_name(path)}")
    else:
        out("scratch-cleanup: dry run (pass --apply to delete ephemeral files)")
        out(f"ephemeral would delete ({len(classified.ephemeral)}):")
        for path in classified.ephemeral:
            out(f"  {display_name(path)}")
    if failed:
        out(f"failed ({len(failed)}):")
        for path, _detail in failed:
            out(f"  {display_name(path)}")
    out(f"protected preserved ({len(classified.protected)}):")
    for path in classified.protected:
        out(f"  {display_name(path)}")
    out(f"unrecognized left untouched ({len(classified.unrecognized)}):")
    for path in classified.unrecognized:
        out(f"  {display_name(path)}")
    out(
        "summary: "
        f"ephemeral={len(classified.ephemeral)} "
        f"protected={len(classified.protected)} "
        f"unrecognized={len(classified.unrecognized)} "
        f"deleted={len(deleted)} failed={len(failed)}"
    )
    return 1 if failed else 0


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

    def collect_output(fn) -> tuple[int, str, str]:
        out_lines: list[str] = []
        err_lines: list[str] = []
        rc = fn(out_lines.append, err_lines.append)
        return rc, "\n".join(out_lines), "\n".join(err_lines)

    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        scratch = base / ".scratch"
        # Absent workspace: clean no-op.
        rc, out, _err = collect_output(lambda o, e: run_cleanup(scratch, out=o, err=e))
        check(
            "absent scratch is a clean no-op",
            rc == 0 and "nothing to do" in out,
            out,
        )
        # Empty workspace: clean no-op with zero counts.
        scratch.mkdir()
        rc, out, _err = collect_output(lambda o, e: run_cleanup(scratch, out=o, err=e))
        check(
            "empty scratch reports zero counts",
            rc == 0 and "ephemeral=0 protected=0 unrecognized=0" in out,
            out,
        )
        # Populate every classification class.
        files = {
            "pr-body-demo.md": "draft\n",
            "pr-body.md": "draft\n",
            "pr-695-closeout-comment.md": "comment\n",
            "pr-696-comment.md": "comment\n",
            "pr-create-demo.json": "{}\n",
            "board.md": "board\n",
            "PROMPTS.md": "prompts\n",
            "notes.md": "notes\n",
            "spec.md": "spec\n",
            "todo-fold-receipt.json": "[]\n",
            "weird.txt": "unknown\n",
            "pr-body-demo.txt": "not a draft\n",
        }
        for name, content in files.items():
            (scratch / name).write_text(content, encoding="utf-8")
        for rel in (
            "inbox/capture.md",
            "briefs/brief.md",
            "notes/nested.md",
            "prompts/prompt.md",
            "feature-a/issues/01.md",
            "feature-b/spec.md",
            "feature-b/issues/02.md",
            "feature-c/spec.md",
            "managed-skills-backup-x/SKILL.md",
            "review/pr-body-nested.md",
        ):
            path = scratch / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("x\n", encoding="utf-8")
        link_supported = True
        try:
            os.symlink(scratch / "weird.txt", scratch / "pr-body-link.md")
        except OSError:
            link_supported = False
        classified = classify(scratch)
        check(
            "ephemeral classification covers PR body/comment/create drafts",
            [p.name for p in classified.ephemeral]
            == [
                "pr-695-closeout-comment.md",
                "pr-696-comment.md",
                "pr-body-demo.md",
                "pr-body.md",
                "pr-create-demo.json",
            ],
            [p.name for p in classified.ephemeral],
        )
        check(
            "protected classification covers board/inbox/prompts/notes/briefs/receipt/specs",
            {p.name for p in classified.protected}
            == {
                "board.md",
                "PROMPTS.md",
                "notes.md",
                "spec.md",
                "todo-fold-receipt.json",
                "inbox",
                "briefs",
                "notes",
                "prompts",
                "feature-a",
                "feature-b",
                "feature-c",
            },
            sorted(p.name for p in classified.protected),
        )
        expected_unrecognized = {
            "weird.txt",
            "pr-body-demo.txt",
            "managed-skills-backup-x",
            "review",
        }
        if link_supported:
            expected_unrecognized.add("pr-body-link.md")
        check(
            "unrecognized classification covers unknown/backups/review/nested drafts",
            {p.name for p in classified.unrecognized} == expected_unrecognized,
            sorted(p.name for p in classified.unrecognized),
        )
        if link_supported:
            check(
                "symlink named like a draft stays unrecognized and target preserved",
                (scratch / "pr-body-link.md").is_symlink()
                and (scratch / "weird.txt").is_file(),
            )
        # Snapshot every non-ephemeral file before any operation so each
        # later check proves protected + unrecognized preservation.
        protected_snapshot = {
            p.relative_to(scratch).as_posix(): p.read_bytes()
            for p in scratch.rglob("*")
            if p.is_file()
            and p.relative_to(scratch).parts[0]
            not in {
                "pr-695-closeout-comment.md",
                "pr-696-comment.md",
                "pr-body-demo.md",
                "pr-body.md",
                "pr-create-demo.json",
            }
        }

        def preserved() -> bool:
            return all(
                (scratch / rel).is_file() and (scratch / rel).read_bytes() == data
                for rel, data in protected_snapshot.items()
            )

        # Dry run: lists entries, deletes nothing.
        rc, out, _err = collect_output(lambda o, e: run_cleanup(scratch, out=o, err=e))
        check(
            "dry run lists candidates and protected entries without deleting",
            rc == 0
            and "dry run" in out
            and "pr-body-demo.md" in out
            and "board.md" in out
            and "inbox/" in out
            and "weird.txt" in out
            and "managed-skills-backup-x/" in out
            and "protected preserved" in out
            and "unrecognized left untouched" in out
            and "deleted=0" in out
            and (scratch / "pr-body-demo.md").is_file()
            and (scratch / "pr-body.md").is_file()
            and preserved(),
            out,
        )
        # Apply with an injected unlink failure: only the failing draft stays,
        # the other ephemeral file is deleted, and nothing protected/unknown
        # is touched.
        calls: list[str] = []

        def fail_first_unlink(path: Path) -> None:
            calls.append(path.name)
            if path.name == "pr-body-demo.md":
                raise OSError("injected unlink failure")
            path.unlink()

        rc, out, err = collect_output(
            lambda o, e: run_cleanup(
                scratch, apply=True, out=o, err=e, unlink_fn=fail_first_unlink
            )
        )
        check(
            "apply failure reports error, keeps failed draft, deletes the rest",
            rc == 1
            and calls
            == [
                "pr-695-closeout-comment.md",
                "pr-696-comment.md",
                "pr-body-demo.md",
                "pr-body.md",
                "pr-create-demo.json",
            ]
            and (scratch / "pr-body-demo.md").is_file()
            and not (scratch / "pr-body.md").exists()
            and "failed to delete" in err
            and "deleted=4 failed=1" in out,
            f"rc={rc} calls={calls} err={err} out={out}",
        )
        check(
            "apply failure leaves protected and unrecognized entries untouched",
            preserved(),
        )
        # Apply success removes the remaining draft and is idempotent.
        rc, out, _err = collect_output(
            lambda o, e: run_cleanup(scratch, apply=True, out=o, err=e)
        )
        check(
            "apply deletes only recognized ephemeral drafts",
            rc == 0
            and not (scratch / "pr-body-demo.md").exists()
            and "deleted=1 failed=0" in out
            and "protected preserved" in out
            and "board.md" in out
            and "weird.txt" in out
            and preserved(),
            out,
        )
        rc, out, _err = collect_output(
            lambda o, e: run_cleanup(scratch, apply=True, out=o, err=e)
        )
        check(
            "second apply is a clean no-op",
            rc == 0 and "ephemeral=0" in out and "deleted=0" in out and preserved(),
            out,
        )
        # CLI boundary: default dry run, --apply removes only ephemeral files.
        cli_root = base / "cli-root"
        cli_scratch = cli_root / SCRATCH_NAME
        cli_scratch.mkdir(parents=True)
        (cli_scratch / "pr-body-cli.md").write_text("draft\n", encoding="utf-8")
        (cli_scratch / "board.md").write_text("board\n", encoding="utf-8")
        out_buf = io.StringIO()
        err_buf = io.StringIO()
        with (
            contextlib.redirect_stdout(out_buf),
            contextlib.redirect_stderr(err_buf),
        ):
            rc = main(["--root", str(cli_root)])
        check(
            "main default is dry run",
            rc == 0
            and "dry run" in out_buf.getvalue()
            and (cli_scratch / "pr-body-cli.md").is_file(),
            f"rc={rc} out={out_buf.getvalue()!r} err={err_buf.getvalue()!r}",
        )
        out_buf = io.StringIO()
        err_buf = io.StringIO()
        with (
            contextlib.redirect_stdout(out_buf),
            contextlib.redirect_stderr(err_buf),
        ):
            rc = main(["--root", str(cli_root), "--apply"])
        check(
            "main --apply deletes only recognized ephemeral draft",
            rc == 0
            and not (cli_scratch / "pr-body-cli.md").exists()
            and (cli_scratch / "board.md").is_file()
            and "deleted=1 failed=0" in out_buf.getvalue(),
            f"rc={rc} out={out_buf.getvalue()!r} err={err_buf.getvalue()!r}",
        )
        # A non-directory .scratch fails closed.
        weird_root = base / "weird-root"
        weird_root.mkdir()
        (weird_root / SCRATCH_NAME).write_text("not a dir\n", encoding="utf-8")
        rc, _out, err = collect_output(
            lambda o, e: run_cleanup(weird_root / SCRATCH_NAME, out=o, err=e)
        )
        check(
            "non-directory scratch fails closed",
            rc == 2 and "not a directory" in err,
            f"rc={rc} err={err}",
        )
    print(f"scratch-cleanup self-test: {passed}/{total} passed")
    return 0 if passed == total else 1


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    if args == ["--self-test"]:
        return self_test()
    parser = argparse.ArgumentParser(
        description=__doc__.splitlines()[0],
        epilog=RETENTION_HELP,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        "--apply",
        action="store_true",
        help="delete recognized ephemeral files (default: dry run)",
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=ROOT,
        help="repo root containing .scratch (default: this repo)",
    )
    try:
        opts = parser.parse_args(args)
    except SystemExit as exc:
        return int(exc.code or 0)
    return run_cleanup(opts.root / SCRATCH_NAME, apply=opts.apply)


if __name__ == "__main__":
    sys.exit(main())
