# glogger

Local-first Project Gorgon log ingester and dashboard (Tauri v2 + Vue 3): watches game logs, parses into SQLite, renders inventory/crafting/survey/economy views.

## Language

**Slice**:
One `mise run lint:*` entry plus the CI job that runs it. A unit of work is a **Ticket**, never a slice.
_Avoid_: check, gate, job

**Scope**:
The path set deciding whether a slice runs on a given PR.
_Avoid_: filter, paths, target

### Workflow

**Ticket**:
One independently shippable unit of work that owns one worktree and one pull request; the unit a **Backlog entry** is decomposed into.
_Avoid_: slice, sprint, task

**Backlog entry**:
One open item of curated work in `TODO.md`; the ledger line a **Ticket** closes.
_Avoid_: issue, slice

**Inbox capture**:
A raw, uncategorised note recorded outside version control, waiting to be folded into a **Backlog entry**.
_Avoid_: TODO, ticket

### Quest state

**Turn-in-ready**:
Every item objective is covered by items the character holds in inventory and storage; makes no claim about objectives glogger cannot check.
_Avoid_: completable, finishable, ready, done

**Completable**:
A quest whose every objective is satisfied, so it can be handed in at its **Turn-in NPC**. Glogger cannot see per-objective progress or verify non-item objectives, so stock coverage alone never proves this state.
_Avoid_: turn-in-ready, handed in

**Turn-in NPC**:
The character who accepts a finished quest. Distinct from the quest's area, which only says where the quest takes place.
_Avoid_: quest area, quest location
