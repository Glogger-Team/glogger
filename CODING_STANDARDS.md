# Coding standards (review-time)

Judgement rules for the reviewer. Mechanical rules live in `mise.toml` lint slices and the scripts they run.

## Lint changes carry a negative mutant

When a change adds or edits an assertion in `scripts/check-*.py`, the commit body names the mutant it kills: the exact source shape that passed before and fails after, plus the command that showed both results. A string-presence check with no negative mutant is a fix-now finding under intake category 3 (gate weaker than its doc).

`python scripts/check-tauri-commands.py --self-test` is the worked example. It builds synthetic sources and proves that a missing trigger, comment-faked macro table, added case arm, dual wiring, second domain derivation, missing completion emit, and non-emitting poem step all fail.

## Script failure branches carry an executed fault-injection self-test

New or changed failure/rollback branches in helper scripts (exception handlers, rollback/cleanup blocks, fallback exits) ship with an executed self-test that injects the failing operation and asserts the observable aftermath: prior state restored, side effects skipped, warning or error emitted, cleanup still run. Source-text-only checks (grep/string presence on the script) are not a substitute — they pass when the branch is unreachable or the cleanup order is wrong. Prefer a cheap injection seam (an injectable writer/runner function defaulting to the real one, or a failing tool shim on `PATH`) over brittle source inspection.

`scripts/todo-fold.py --self-test` is the worked example: an injected receipt-writer failure covers consume-write ordering, pre-PR receipt-write rollback, and rollback-failure warning; an injected runner fails `gh pr create`; each drill asserts its observable aftermath (inbox/receipt preservation before pruning; branch/worktree cleanup for PR-path failures) against a real temp git repo and bare origin.

## Doc claims name the exact path

When a change describes a failure path, name which branch emits, which branch logs only, and what replays next launch. An unqualified claim over a mixed-path implementation is a fix-now finding.

Accepted drift stays in `docs/architecture/ux-standards.md`; do not re-file items listed there.
