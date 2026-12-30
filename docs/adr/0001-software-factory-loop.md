# Software factory loop: local inbox, tickets, small-ticket lane, docs auto-merge

`TODO.md` is tracked and `main` is PR-protected, so capturing an idea during a ticket meant a branch and a PR; in practice captures either got jammed into the open PR or lost. Handing a `Large` or multi-part backlog entry straight to one worker produced oversized PRs, and the fixed four-stage review loop made batching economically rational. We split capture from curation (local gitignored `.scratch/inbox/` folded into `TODO.md` by closeout commits or `mise run todo:fold`), made a **Ticket** (one worktree, one PR) the unit of work with local specs and blocking edges, scaled review down for small tickets (≤500 changed lines and no risk class: A + one-reviewer B + Closeout, no Red-team), and auto-merge docs-only PRs once the `Lint` workflow succeeds — the agent-workflow exception to "merging is a fresh user instruction" (release-tag version-sync PRs are separately auto-merged by `release.yml`).

## Considered Options

- **GitHub issues as the inbox** — rejected: the repo reserves issues for user and non-contributor reports, and local capture needs no network.
- **Keep the strict four-stage loop for every PR and use stacked PRs** — rejected as the default: fixed per-PR review cost kept pushing work into batches; stacked PRs remain available for genuinely multi-ticket features.
- **Require the lint checks in the ruleset so `--auto` waits for CI** — rejected: a `workflow_run` merge workflow leaves the ruleset untouched.
- **Move inbox files to a pending area while the fold PR is open** — rejected: dedupe against `TODO.md` is stateless; a closed fold PR keeps its captures in the inbox (nothing deleted), and the local `.scratch/todo-fold-receipt.json` receipt suppresses re-folding them until the PR merges (clear the keys to retry).

## Consequences

- Review depth depends on the frozen diff's size and risk classes; the risk-class list lives in the workflow contract (`docs/agents/workflow-contract.md`).
- Any non-draft `*.md`-only PR from a same-repo branch targeting `main` merges without human review once `Lint` is green; hand review is for non-docs PRs.
- The inbox is machine-local and not shared across worktrees, so worker briefs carry its absolute path.
- `Slice` in `GLOSSARY.md` keeps its lint meaning; the unit of work is a **Ticket**.
