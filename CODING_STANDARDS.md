# Coding standards (review-time)

Judgement rules for the reviewer. Mechanical rules live in `mise.toml` lint slices and the scripts they run.

## Lint changes carry a negative mutant

When a change adds or edits an assertion in `scripts/check-*.py`, the commit body names the mutant it kills: the exact source shape that passed before and fails after, plus the command that showed both results. A string-presence check with no negative mutant is a fix-now finding under intake category 3 (gate weaker than its doc).

`python scripts/check-tauri-commands.py --self-test` is the worked example. It builds synthetic sources and proves that a missing trigger, comment-faked macro table, added case arm, dual wiring, second domain derivation, missing completion emit, and non-emitting poem step all fail.

## Doc claims name the exact path

When a change describes a failure path, name which branch emits, which branch logs only, and what replays next launch. An unqualified claim over a mixed-path implementation is a fix-now finding.

Accepted drift stays in `docs/architecture/ux-standards.md`; do not re-file items listed there.
