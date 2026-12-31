---
name: glogger-sequential-todo-item
description: "Execute one glogger backlog/Ticket item sequentially without hc/omp workers: direct worktree edits, commit split, clean-tree lint gate, sequential B + Closeout reviewers, PR and cleanup"
---

# Glogger sequential TODO item loop (no fan-out)

Use when the user says to work glogger backlog items one at a time, or explicitly vetoes more workers/fan-out. Workflow/review rules (stages, ordering, small-ticket lane, closeout ledger, backlog folds, merge-authorization exceptions, pre-commit checklist) are owned by `docs/agents/workflow-contract.md` in the glogger repo; root `AGENTS.md` holds hard guardrails + pointers. Read the contract from the ticket worktree before relying on stage details.

1. **Verify merge, then sync + cleanup**: never trust "I merged N" without checking `read pr://<N>` (or `gh pr view N -R Glogger-Team/glogger --json state,mergedAt,mergeCommit`). If still OPEN: report the exact state (`state`, `mergedAt`, checks/mergeable) and don't cut the next worktree from stale main; only merge yourself on a fresh explicit instruction naming the PR (`gh pr merge N -R Glogger-Team/glogger --squash --delete-branch`). Once merged: fast-forward local `main` from `origin/main` (embedded bash git), remove the merged item's worktree/branch (`git worktree remove --force`, `git branch -D`, `git worktree prune`). Never spawn `hc run`/`omp` workers.
2. **Post-merge fold PR**: ff-ing main can trigger the post-merge/post-rewrite hook (`mise run todo:fold`), which opens a docs-only PR when no PR is open and local `main` is at `origin/main`. Wait for it to auto-merge on green Lint (or if no fold PR), sync main again, and cut the next worktree from the post-fold head — cutting pre-fold risks adjacent-line conflicts in `TODO.md`.
3. **Cut one worktree**: `mise run worktree feature/<slug> main` from the main checkout (`git worktree list` confirms base = current origin/main). Read files from the worktree path before editing.
4. **Implement directly**: in the solo ticket worktree, batch independent, non-overlapping edits in one turn (multiple files, or non-overlapping hunks in one file); the one-edit-per-hunk / verify-after-each-edit rule is for shared/concurrent writers or after an edit failure, per `docs/agents/workflow-contract.md`, and content-addressed edit verification with re-read-on-conflict still applies. Keep `TODO.md` deletion for the docs-only closeout commit after the code commit (or include it when the change is already doc-oriented per the ticket). Use `commit.draft({ repo: worktree })` + `.only(...)` + `.commit(subject, [bullets])` (code prefix for code, docs prefix for TODO closeout).
5. **Gate**: on a clean tree run the Stage A gate — `mise run lint:scoped` for script/docs-only diffs (scope rules in `docs/agents/workflow-contract.md`; rust/frontend/runall scopes (Cargo/npm manifests included) fall back to `lint:full`), otherwise `mise run lint:full`. Key trap: `lint:parity-push` refuses uncommitted push-gated config (e.g. `TODO.md`, `AGENTS.md`, `docs/index.md`), so commit everything first, then run; if a gate fails, fix and amend/new commit. Also run targeted tests (e.g. `node --test src/composables/...`, `npm run build`, `cargo test --lib <filter>`) before committing.
6. **Small-ticket lane**: ≤500 changed lines + no risk class = A + one sequential `reviewer` B task (never fan out; give frozen HEAD/SHA, facts sheet, scope; tell it not to rerun gates or git diff) + fix any fix-now findings + push branch (pre-push hook runs `lint:push`) + open PR with prefix in title + one fresh sequential `reviewer` Closeout task over the final range. Docs-only fixes after B do not restart; behavior fixes do. Otherwise run the full loop (B full → Red-team → Closeout) per the contract.
7. **Accepted lows**: put every non-blocking Closeout/B low into `.scratch/inbox/<slug>.md` as a TODO-shaped `- [ ]` bullet with Effort/Impact and Suspects; post-merge hook folds them.
8. **Stop at PR-ready**: non-docs PR requires a fresh explicit user merge instruction; report PR URL, commit(s), exact checks run after the last edit and results, review verdicts, and evidence gaps honestly. Docs-only `*.md` PRs auto-merge on green Lint; wait for merge, then sync main and cleanup worktree/branch before the next item. Report any managed-skill refresh as an environment follow-up outside the PR.

## Harness tool routing (oh-my-pi, this machine)

Authoritative matrix: `docs/agents/workflow-contract.md` § Harness-native tool routing. Summary:

- `bash` is omp's embedded bash 5.3 engine (not PowerShell); `git` is an in-process builtin under `bash.gitGuard`; `git`, `npm`, `node`, `python`, `mise` resolve directly. Do not wrap ordinary git in `eval` Node `execSync`.
- Read-only git inspection: `read git://status`, `git://log`, `git://diff`, `git://commit/<rev>`, `git://show/<rev>:<path>`, `git://branch/<name>`, `git://tag/<name>`.
- Files/search: `read`/`grep`/`glob`/`find`. Shell `cat`/`grep`/`rg`/`find` blocks are intentional `bashInterceptor` routing — use the tools, never work around them.
- GitHub: `github` tool (repo/file/search/PR create/update/checkout/push/run_watch) and cached `read pr://<N>` / `pr://<N>/diff` / `issue://<N>`. Keep bash `gh` for merge, check watch, and event listen only.
- Selective commits: eval `commit` namespace (`commit.draft()`).
- Durable handoff: keep `.scratch/board.md` current with the frontier and `.scratch/<feature>/issues/` local tickets; `.scratch` is gitignored. Never spawn hc/omp workers without a fresh explicit user instruction.

Useful references: `? I merged ... move on to the next one` = expect one item finished to PR-ready/merged before the next. Avoid claiming checks not rerun after final edit.
