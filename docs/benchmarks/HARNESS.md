# Parallel benchmark harness

Repeatable protocol for comparing opencode-go subscription models on glogger.

## Roster source (authoritative, offline)

`~/.omp/agent/models.db`, table `model_cache`:

```sql
SELECT json_extract(value,'$.id') AS id
FROM model_cache, json_each(models)
WHERE provider_id LIKE 'opencode-go%'
ORDER BY 1;
```

30 IDs observed 2026-11-15. Active roles in `~/.omp/agent/config.yml`
(`modelRoles`: default muse-spark-1.3-contributor, task beam-free,
advisor iceman-contributor-free, judge jev-1.13-free).

## Launch (one service per model, all at once)

Prerequisites per round: all `bench-<model>` worktrees reset to the base
(`git checkout -- <tracked-files>` only — NEVER delete `target-bench/`;
it stays warm across rounds, deleted only when the base commit moves),
prompt file hash recorded, and one upfront `cargo fetch` from any
`src-tauri/` to warm the shared registry (kills package-cache lock waits).

```bash
export CARGO_TARGET_DIR="<wt>/src-tauri/target-bench"
omp --cwd "<wt>" --model "opencode-go/<id>" --thinking <level> \
  --yolo --no-title --max-time 30m -p "$(cat <prompt-file>)"
```

No `RUSTC_WRAPPER`/sccache in the recipe (measured 2026-11-15: 0% Rust
cache hits across worktrees — every rustc invocation embeds the worktree's
absolute `target-bench` path in `-L`/`--extern`/`--out-dir`, so keys never
match — plus one wrapper crash `0xfffffffe` on a clean tree; C/C++ hits
don't justify the flakiness). Speed comes from the warm `target-bench/`
instead. (`mise.toml` carries sccache for single-checkout dev iteration,
where paths are stable; opt in there with `RUSTC_WRAPPER=sccache`.)

- One supervised background service per model (visible in `proc://`,
  live output via `read proc://<name>/streams`).
- Launch at most TWO models concurrently — four-at-once trips per-model 429
  rate limits; queue the rest and start each as one exits.
- Per-worktree `CARGO_TARGET_DIR=<wt>/src-tauri/target-bench` isolates
  builds; `target-bench/` is untracked harness scratch, never scored.
  This explicit export is required: ticket lint/test cargo entry points
  (`mise run lint:clippy` / `lint:test`) route through
  `scripts/cargo-shared-target.py`, which uses a guarded shared per-user target
  (`~/.cache/glogger/cargo-target` default) for warm deps. The wrapper
  passthroughs when `CARGO_TARGET_DIR` is already set, so the benchmark export
  keeps benchmark builds/runs isolated from ticket worktrees.
- Same frozen prompt file for every run; record its sha256 per round.
- `--max-time 30m` bounds unattended runs; record wall time + exit per run.

## Scoring (gates first, then review)

Per worktree: `git status --porcelain` (exactly one modified file),
`git diff --stat`. Agents run `cargo test --lib <module>` in-turn (proof of
execution); the harness runs `cargo clippy --all-targets -- -D warnings`
at score time from `src-tauri/` with the worktree's `CARGO_TARGET_DIR`
(no need to spend agent wall time on the second world-build).
Rank: gates-pass first, then fewest review findings
(correct arm placement, channel gate, near-miss rejections, no out-of-scope
edits), then lower wall time. Cost/token per run IS recoverable post-hoc:
every launch appends to one session `.jsonl` under
`~/.omp/agent/sessions/-.omp-wt-<worktree>/`, and each message carries
`usage` (`input`/`output`/`cacheRead`/`cacheWrite`/`totalTokens` plus
`cost.total` USD — 0 on free-tier providers, where tokens are the proxy).
Snapshot cumulative totals before launch and subtract after; that delta is
the run's spend (sessions accumulate across sub-rounds per worktree, so a
single file total is NOT one run's cost).

## Anti-gaming (learned rounds 2–2b)

Low-effort runs may claim success while doing nothing — and one round-2b
transcript claimed a full diff + passing gates with a clean tree
(phantom-diff). Score the disk, never the transcript: a run counts only
with BOTH a tracked worktree diff AND fresh-compile proof, and the
transcript is evidence, not the artifact.
Fresh-compile proof WITHOUT nuking the warm cache: the prompt orders
`cargo clean -p glogger` (rebuild only the changed local crate, deps stay
warm) instead of deleting `target-bench/`, then `cargo test` in the same

## Gotchas

- Fresh worktree checkouts have no `node_modules` — `mise exec -- npm
  install` once per checkout, or the pre-push `lint:push` heavy slices fail
  at `lint:typecheck` (`vue-tsc` not recognized) and the push looks broken.
  (Root cause of the 2026-11-15 hook failure on this branch.)
- Ticket lint/test cargo (`mise run lint:clippy` / `lint:test`) uses a guarded
  shared per-user target dir (`~/.cache/glogger/cargo-target` by default,
  `scripts/cargo-shared-target.py`). The wrapper holds an OS lock across the
  cargo invocation and, on owner-worktree change (or missing owner stamp with
  existing artifacts), runs `cargo clean -p glogger` (dev+release) so stale
  workspace-root crate artifacts are not reused across worktrees; deps stay
  warm. Same-worktree repeats skip the clean. Raw `cargo` / tauri dev / release
  builds default to each worktree's own `src-tauri/target` (no global mise
  `CARGO_TARGET_DIR`). Benchmarks keep isolation by exporting
  `CARGO_TARGET_DIR=<wt>/src-tauri/target-bench` (wrapper passthrough).
- **Shared cache growth/cleanup:** the shared target dir accumulates dependency
  artifacts across worktrees; reclaim space by removing that directory while no
  guarded cargo runs (`rm -rf ~/.cache/glogger/cargo-target`, or the no-HOME
  fallback in the invoking checkout's `src-tauri/target`). A bare
  `cargo clean` / `cargo clean -p glogger` inside one worktree with the shared
  cache targeted wipes artifacts for every worktree (deps rebuild ~90s cold).
  An explicit `CARGO_TARGET_DIR` is an unguarded passthrough — pointing it at
  the shared cache bypasses the lock/owner guard; the wrapper must be run from
  `src-tauri` (mise sets `dir="src-tauri"`). Self-test:
  `python scripts/cargo-shared-target.py --self-test` (wired into
  `lint:authoring` and CI).
- **CI rust-cache/target notes:** `lint.yml` rust-tests pins
  `CARGO_TARGET_DIR: ${{ github.workspace }}/src-tauri/target`, matching the
  `rust-cache` workspace (`src-tauri`); `release-build.py` explicitly drops an
  empty inherited `CARGO_TARGET_DIR` and otherwise forwards the resolved path
  so `npm run tauri:build` bundles stay under the selected target dir (NSIS
  output under `<target>/release/bundle/nsis`). Live restore/save and bundle
  output remain to be confirmed on the next release/lint run.
