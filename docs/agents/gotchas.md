# Gotchas (disclosed detail)

`AGENTS.md` keeps the load-bearing rule and a pointer. The incident detail lives here so it does not spend context on every turn.

## Exec bit on Windows

Files created by tooling land at mode 644. Keep new scripts at 755 with `git update-index --chmod=+x`; `check-exec-bit.py` also fails a 755→644 flip in the staged or unstaged diff. On Windows worktree files are always 644, so any re-staging records 644. Set the bit after the last staging operation and confirm with `git ls-files -s` before the commit lands — a pre-draft `+x` does not survive the commit helper's re-staging. A lost bit fails the job with exit 126. The full commit ritual is in `skill://windows-selective-commit-exec-bit`.

## Selective-commit tooling sees only tracked edits

The commit helper stages lines from `edit` operations made by you and your subagents. Shell-applied changes (linter `--fix`, one-off scripts) are invisible and get silently left out, so the pre-commit hook fails on a partial selection. Make committable changes with `edit`; if a shell autofix already ran, replay its hunks through `edit` before committing (the sim-D round had two failed hook runs before the replay). When committing directly from the real index with the exec-bit workaround, the shell-applied formatting is included in the staged bytes.

## Structural edits to `scripts/check-tauri-commands.py`

Line-range patches drift fast in this file: a stale tag or an endpoint inside an expression has produced rejected edits and syntax breaks more than once. For a structural change, read the whole function, replace it in one edit, then run the script, `python scripts/check-tauri-commands.py --self-test`, `ruff format --check`, and `ruff check --extend-select EXE scripts/` before the next edit. The self-test fixture proves eight named mutants still fail; it does not cover every assertion.

## Startup benchmark

Never rewind the live Release DB or point live settings at a copied DB. Use `skill://glogger-startup-benchmark`: copy the Release DB with `sqlite3.Connection.backup()`, set `db_path` only in the Dev profile, start the worktree Vite server on port 1420, launch the release exe with `GLOGGER_STARTUP_PROFILE=1`, kill only the spawned PID tree, then restore Dev settings and delete the copied DB.
