---
name: windows-selective-commit-exec-bit
description: "Commit an executable script from a Windows checkout without tripping check-exec-bit or losing 755 modes"
---

# Selective commit exec-bit on Windows (core.fileMode=false)

Use when `check-exec-bit.py` blocks `100755 -> 100644` on Windows, or `git ls-files -s` reports `100644` for a `#!/usr/bin/env` script that must stay executable.

## Why it happens

NTFS has no executable bit and Windows checkouts use `core.fileMode=false`, so the worktree file reads as 644 and edit/commit tooling that re-stages from the worktree records 644. `check-exec-bit.py` reads the staged diff/index and fails the pre-commit hook. Leave `core.fileMode` false — setting it true dirties every 755 script with mode-only diffs.

## Recipe

Commit non-script changes first (via the eval `commit` namespace as usual), then handle the executable script as the sole staged change:

1. Stage the script's content: `git add <script>`.
2. Set the mode in the real index AFTER the last staging operation:
   `git update-index --chmod=+x <script>`.
3. Confirm the index holds `100755`:
   `git ls-files -s -- <script>` shows `100755 <blob> 0 <path>`.
   Nothing else may be staged (`git diff --cached --name-only` is just that file).
4. Commit the verified index directly with no pathspec and hooks enabled:
   `git commit -F <msgfile>` (never `-a`, never `--no-verify`).
   Do NOT use a pathspec commit (`git commit -- <path>` / `git commit -F msg -- <path>`): it builds a temporary index from the worktree and re-stages the script as 100644 even when the real index showed 100755 (verified by a local probe on 2026-12-29: plain `git commit` kept `100755`, `git commit -- s.sh` produced `100644`).
   Do NOT use `commit.draft()` for this file on Windows: it re-stages from the worktree as 644 and drops `+x`.
5. Verify post-commit:
   - `git ls-tree HEAD -- <script>` shows `100755 blob`.
   - `git status --porcelain` shows no staged/unstaged changes for the script.
   - hooks pass and `git log --oneline -1` is the new commit.
6. If a script was already committed as 644: restore with `git update-index --chmod=+x <script>` from a clean state (or `git add` + `update-index`), commit with the same plain no-pathspec recipe, and verify `git ls-tree`. Never use `--no-verify` to bypass `check-exec-bit.py`.

Leave content-empty `package-lock.json` CRLF phantoms (`M` with empty `git diff`) alone — npm side effect, out of scope, uncommitted. The local `review-last` tag is bookkeeping only and must never be pushed.
