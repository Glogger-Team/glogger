# Issue tracker: GitHub

Issues and specs for this repo live as GitHub issues. Use the `gh` CLI for issue mutations (`create`/`comment`/`edit`/`close`) and `read issue://<number>` for cached issue reads; harness tool routing lives in `docs/agents/workflow-contract.md`.

## Conventions

- **Create an issue**: `gh issue create -R Glogger-Team/glogger --title "..." --body "..."`. Use a heredoc for multi-line bodies.
- **Scope**: issues are for user and non-contributor reports (bugs, triage of incoming reports). AI work follow-ups and internal captures go to the local inbox / `TODO.md` — never file them as issues.
- **Read an issue**: `read issue://<number>` (cached); fall back to `gh issue view <number> --json number,title,body,labels,comments` when the resource cache cannot answer.
- **List issues**: `gh issue list --state open --limit 1000 --json number,title,body,labels,comments --jq '[.[] | {number, title, body, labels: [.labels[].name], comments: [.comments[].body]}]'` with appropriate `--label` and `--state` filters. `gh issue list` defaults to 30 entries — when results must be exhaustive, keep the explicit `--limit` (or page) and confirm the count covers the tracker.
- **Make an issue a sub-issue of a parent**: `gh issue create --parent <parent> -R Glogger-Team/glogger ...`, or `gh issue edit <parent> --add-sub-issue <child> -R Glogger-Team/glogger` afterwards (`gh` 2.94+). Older `gh`: `gh api --method POST repos/<owner>/<repo>/issues/<parent>/sub_issues -F sub_issue_id=<child-db-id>` (database id, as in **Blocking** below). Without sub-issues, put `Part of #<parent>` at the top of the child body.
- **Blocking**: GitHub's **native issue dependencies**, the canonical, UI-visible representation. Add an edge with `gh issue create --blocked-by <n>,<n> -R Glogger-Team/glogger ...` or `gh issue edit <child> --add-blocked-by <blocker> -R Glogger-Team/glogger` (`gh` 2.94+). Older `gh`: `gh api --method POST repos/<owner>/<repo>/issues/<child>/dependencies/blocked_by -F issue_id=<blocker-db-id>`, where `<blocker-db-id>` is the blocker's numeric **database id** (`gh api repos/<owner>/<repo>/issues/<n> --jq .id`, _not_ the `#number` or `node_id`). Where dependencies aren't available, fall back to a `Blocked by: #<n>, #<n>` line at the top of the child body. A ticket is unblocked when every blocker is closed.
- **Count open blockers**: `gh api repos/<owner>/<repo>/issues/<n> --jq .issue_dependencies_summary.blocked_by` (open blockers only; 0 means startable). `gh issue view <n> --json blockedBy` also lists closed blockers, so filter it: `--jq '[.blockedBy.nodes[] | select(.state == "OPEN")] | length'`.
- **Comment on an issue**: `gh issue comment <number> -R Glogger-Team/glogger --body "..."`
- **Apply / remove labels**: `gh issue edit <number> -R Glogger-Team/glogger --add-label "..."` / `--remove-label "..."`
- **Close**: post the explanation with `gh issue comment <number> -R Glogger-Team/glogger --body "..."`, then `gh issue close <number> -R Glogger-Team/glogger`. On an already-closed issue, `gh issue close --comment` drops the comment and still exits 0.

`gh` infers the repo from `git remote -v` for read-only commands. Never rely on
that inference for writes: pass `-R <owner>/<repo>` explicitly (see below).

File issues only into the user's own repo. Never file into `mattpocock/skills` (the repo these skills come from) unless the user owns it. In a fork, `gh` can default to the upstream parent, so every mutating `gh` command in this file (`create`, `comment`, `edit --add-label/--remove-label`, `close`) must pass `-R <owner>/<repo>` explicitly; if a command defaults the repo instead, verify and pin the target with `gh repo view --json nameWithOwner` before the first write of the session and confirm it with the user if it is not their repo.

## Pull requests as a triage surface

**PRs as a request surface: no.** _(Set to `yes` if this repo treats external PRs as feature requests; `/triage` reads this flag.)_

When set to `yes`, PRs run through the same labels and states as issues, using the `gh pr` equivalents:

- **Read a PR**: `read pr://<number>` for state/reviews/merge state and `read pr://<number>/diff` for the diff (harness-native routing; see `docs/agents/workflow-contract.md`).
- **List external PRs for triage**: use the `github` tool; read-only `gh pr list` is routed to the dedicated tools.
- **Comment / label / close**: `gh pr comment -R Glogger-Team/glogger`, `gh pr edit -R Glogger-Team/glogger --add-label`/`--remove-label`, `gh pr close -R Glogger-Team/glogger`.

GitHub shares one number space across issues and PRs, so a bare `#42` may be either: resolve with `read pr://42` and fall back to `read issue://42`.

## When a skill says "publish to the issue tracker"

Create a GitHub issue.

## When a skill says "fetch the relevant ticket"

Read it as in **Read an issue** above.

## Wayfinding operations

Used by `/wayfinder`. The **map** is a single issue with **child** issues as tickets.

- **Map**: a single issue labelled `wayfinder:map`, holding the Notes / Decisions-so-far / Fog body. `gh issue create --label wayfinder:map -R Glogger-Team/glogger`.
- **Child ticket**: an issue linked to the map as a GitHub sub-issue (see **Make an issue a sub-issue of a parent**). Where sub-issues aren't enabled, add the child to a task list in the map body and put `Part of #<map>` at the top of the child body. Labels: `wayfinder:<type>` (`research`/`prototype`/`grilling`/`task`). Once claimed, the ticket is assigned to the driving dev.
- **Blocking**: see **Blocking** under Conventions.
- **Frontier query**: list the map's open children (`gh issue list --state open`, scoped to the map's sub-issues / task list), drop any with an open blocker (see **Count open blockers**, or an open issue in the `Blocked by` line) or an assignee; first in map order wins.
- **Claim**: `gh issue edit <n> -R Glogger-Team/glogger --add-assignee @me`, the session's first write.
- **Resolve**: `gh issue comment <n> -R Glogger-Team/glogger --body "<answer>"`, then `gh issue close <n> -R Glogger-Team/glogger`, then append a context pointer (gist + link) to the map's Decisions-so-far.
