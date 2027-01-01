---
name: herdr-app-workers
description: "Launching and supervising observable omp worker agents via hc + herdr-app (this machine's backend, not the herdr TUI server)"
---

# Driving observable workers: hc runs, herdr-app shows

Workflow/review rules (tickets, stages, merge authorization) live in `docs/agents/workflow-contract.md`; this skill covers the hc/herdr-app mechanics only. Run `hc`/`herdr-app` in the embedded bash shell.

This machine's backend is herdr-core (`hc`) + herdr-app — NOT the `herdr` TUI-server model. Never use `herdr pane|agent|worktree|status`, `herdr server ...`, or `herdr event listen` here: that server is not running and starting it is wrong. `hc` runs persistent terminals; `herdr-app` only arranges what the person sees.

## Launch a worker (interactive omp, always watchable)

No templates are installed (`hc templates` is empty), so launch omp directly. Write the full brief to a file first (slices start blank), then pass it as a quoted argv element (`@"<brief-abs-path>"`):

```sh
hc run --bg --name <slug> --cwd <worktree-win-path> omp "@<brief-abs-path>"
```

- Always `--bg` (foreground streams the whole screen into your output).
- Always `--name` + exact scope in the brief; put the first task in `run` (a `send` to a booting agent can be dropped).
- Label the worker for the glogger board join as soon as `run` returns its address: `hc label <t> ticket=<NN>` (also accepts `agent=<AgentName>` or `branch=<branch>`). The `glogger-board` herdr-app panel joins live agents to `.scratch/board.md` rows by label, `--name`, renamed tab (`ticket NN`), or cwd inside the row's worktree branch; labels keep the join working after the worktree column is `cleaned`.
- The brief here is argv in a plain launch, so `first_message.sent` does not apply — `hc --skill` documents that field for template/task launches only; verify uptake with `hc read`.
- Never one-shot print mode (`-p`): agents must stay watchable and steerable.

Brief contract (self-contained): goal + TODO origin, touch-ONLY file list, sibling files as explicit non-goals, never edit `TODO.md` at capture/implementation time (the ticket's docs-only closeout fold is the sanctioned exception, per the workflow contract, and only after `python scripts/todo-fold.py --check-closeout` shows no other open PR touches `TODO.md` — otherwise defer that hunk per the contract's single-owner rule; report backlog captures as inbox bullets in the handoff instead), gates (Stage A gate per `docs/agents/workflow-contract.md`: `mise run lint:scoped` for script/docs-only diffs and comment-only `.rs`/`.ts`/`.vue` diffs — heavy slices exempted, fast slices still run; `mise run lint:full` otherwise, + pre-commit self-review checklist), commit own hunks only via the commit tool (one small commit, `fix:`/`impv:` prefix), end with a HANDOFF summary then idle.

## Monitor, steer, collect

```sh
hc wait <name>                 # until it stops working or exits (never sleep/poll)
hc read --lines 100 <name>     # screen + history
hc send <name> "..."           # steer; hc interrupt <name> stops its turn
```

`hc wait` returning is a check-in, not proof — `read` before judging done.

## Visible placement (when the user asked to watch)

Source of truth: `hc --skill` (run/read/send/wait/kill/label) and `herdr-app --skill` (spaces/tabs/panes). Re-read when unsure.

- Preferred: label at launch. `hc label <t> herdr.space=<space-id> herdr.tab=<tab-id>` (IDs from `herdr-app ls`) places the worker visibly in that tab — verified live 2026-11-24 (throwaway `t108` landed in tab "1"). Put it in the same turn as `run`. Labels DO move; the old "metadata-only" claim was disproven by that test.
- Retro-adoption (worker already running): `pane.split` spawns a FRESH shell and cannot attach an existing worker — split, then attach with `herdr-app do terminal.show --terminal <t> --pane <new-pane>` (expect `{"ok": true}`), one split-then-show per pane, in the user's current tab. Get full pane IDs from `herdr-app ls`.
- Never a new tab unless asked; never touch the parent's own pane.

## Show the person (optional garnish, never the work itself)

```sh
herdr-app ls                   # spaces > tabs > terminals (+ pane IDs)
herdr-app do tab.new --name "<label>"
herdr-app do pane.split '{"direction":"right","pane":"p12"}'
```

Never bare `herdr-app` (opens/raises the window). Never stop, signal, or restart the person's app or core. Confirm shapes with `herdr-app commands`.

## Teardown (results read first)

`hc kill <t>` + `hc rm <t>`, then plain git: `git worktree remove --force <path>`, `git branch -D <slice>`, confirm with `git worktree list`.
