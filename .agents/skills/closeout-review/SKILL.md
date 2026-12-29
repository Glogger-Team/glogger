---
name: closeout-review
description: "Closeout: bot-free final review pass over a frozen ticket range — chain-owning review slices, quote-verified triage, receipt-first fix batch, ledger close"
---

# Closeout review

## When to use

CodeRabbit is uninstalled (2026-11-24) — the final review is always a Closeout: explicitly written reviewer briefs verifying every fix holds, no quota, no polling, no verdict machinery. The repo workflow contract (`docs/agents/workflow-contract.md`, with root `AGENTS.md` guardrails) owns stage order, entry/exit bars, the small-ticket lane, backlog-home rules, and merge authorization; this skill is the Closeout review checklist and defers to the contract on conflict.

## Freeze first

- Freeze the target as `<merge-base(main, HEAD)>..HEAD` (record the HEAD SHA and clean tree). Reviewers read files at that revision; parent re-gates afterward. Never mix revisions.
- Parent measures the fact rows once and pastes the facts sheet into every brief; reviewers never re-run `git diff`, gates, or fact rows.
- Enumerate the full diff file list. Apply the lane: small-ticket lane uses one reviewer total (overriding the `agentCount` heuristic); larger ranges partition by data-flow chains (each reviewer owns one chain end to end), not by directory. Example partition: (1) ingest/parse chain, (2) dispatch+state chain, (3) orchestration/coordinator chain, (4) feature-domain chain, (5) schema/IPC/UI/docs chain. In sequential mode, dispatch reviewers one at a time — never fan out unless the active workflow allows it.

## Reviewer brief contract (read-only)

- Check only the intake categories: (1) behaviour nobody intended, (2) a claim code/docs make that code does not honour, (3) a gate whose documentation is stronger than its check. Accepted drift in `docs/architecture/ux-standards.md` and known backlog/TODO entries are not re-filed.
- Read-only, non-isolated `scout`/`reviewer`; skip gates/formatters/linters; read only the frozen revision.
- Two jobs: (a) verify every prior fix holds line by line against the code, and (b) a fresh chain-owning sweep for new or unintended behaviour in the final range. Behavior fixes require executed mutant evidence (pre-fix failure output pasted in the fix report), not read-through alone.
- Every finding lists severity, `file:line`, defect, evidence, proposed fix, and `verified` or `[INFERENCE]`, plus a sibling sweep (pattern + hit count). One verdict: `ship` / `ship-with-fixes` / `blocked`; an explicit fix-now vs backlog split; what could not be verified. Cross-file suspicions are handoff notes with evidence, not verdicts.

## Triage (parent, quote-verify before fixing)

- Re-read every quoted line in current code before accepting a finding; reject or re-scope stale/misquoted findings immediately.
- Match every finding against the posted PR ledger before touching code: new items get fixed with receipt-first batches; duplicates close by citation with the ledger entry — never re-fixed.
- Disposition each item: fix-now | backlog (an **Inbox capture** in `.scratch/inbox/<slug>.md`, TODO-shaped with suspects and Effort/Impact — not PR prose) | refuted (with evidence). Split multi-thread findings; never collapse.
- Confirm load-bearing assertions the reviewers make (all prod rows share one enum value, insert predicates include/exclude a context, lock readability vs loaded state, etc.).

## Fix batch

- One consolidated receipt-first batch: the author states one sweep receipt per finding (pattern + hit count across sibling arms/callers), plus the same-class sweep receipt, in the commit body.
- Fix-batch commits carry the ledger body (`Fixed` / `Backlog+inbox` / `Backlog+TODO` / `Refuted` with evidence). `Backlog+inbox` requires an actual TODO-shaped inbox bullet; `Backlog+TODO` requires an actual open `- [ ]` `TODO.md` entry — a PR-body line alone does not satisfy either.
- Any non-doc, non-comment-only commit past the freeze clears the pass and restarts at A; for a Closeout fix batch, the worker commits locally and A + full B (+ Red-team where the lane requires it) must pass on the new frozen HEAD before it is pushed, then Closeout re-checks that same HEAD. Docs-only and comment-only commits do not restart.
- Never stage files outside the verified set.

## Close

- Bar: 0 critical / 0 high / 0 fix-now mediums. Refutes close only on parent-verified citations (read-only grep of the claimed lines — workers invent nothing). Test-only deltas verify with the narrow module filter (`cargo test --lib <module>`, seconds) instead of the full suite.
- Marker `review-last` is local, optional quick-delta bookkeeping only — never pushed and never a readiness proof; full B always reviews the complete frozen `main..HEAD` range.
- Accepted non-blocking lows/follow-ups from any round are captured in the inbox per the backlog-home rule and folded into `TODO.md` (ticket docs-only closeout commit or `mise run todo:fold`) before reporting CLEAN or merge-ready.
- After the loop closes, post the per-item ledger as a PR comment. Report CLEAN and stop — merging requires a fresh explicit user instruction (exceptions: non-draft `*.md`-only same-repo PRs targeting `main` via `docs-automerge.yml` on green Lint; release version-sync PRs via `release.yml`).
