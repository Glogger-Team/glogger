# Deferred Tuning — `feat/books-watcher`

Items found during the 2026-10-04 review round (commit `d1533ec` and
predecessors) that are deliberate, documented deferrals: each one needs
real-world data or a subjective call before it can be tuned. Work them
one at a time while using the app day-to-day.

Related plan files: none yet — promote an item to its own
`docs/plans/*.md` if it grows beyond a checklist.

---

## 1. Rez dedup 30-second window — RETIRED 2026-11-24 (guard + item removed)

**Why retired:** the pair the window guarded never occurs. Corpus census over the live ChatLogs (712 pet-rez lines; 3,482 comes-back-to-life lines; zero same-target pairs, case-insensitive, any file or gap): pets never emit a comes-back line, player rezzes carry no caster line. The window function, the per-target timestamp map (live coordinator, dispatch, scan, replay-guard harness, tests), and the suppression tests are deleted; rez persistence keeps only the row-key replay guard. If the game ever emits both phrasings for one rez, re-add a window behind a live capture.

---

## 2. Brewing bulk scan — memory vs. report volume

**Where:** `src-tauri/src/db/brewing_commands.rs` — Phase 1 of
`scan_all_snapshots_for_brewing` materializes every report's full
`raw_json` + all parsed `BrewingItem` vecs simultaneously (previously
one report at a time). The all-or-nothing Phase 3 transaction is an
improvement and should be kept regardless.

**Why deferred:** Memory scales with total report JSON size. Whether
that matters depends on real report counts/sizes on the user's
machine — pure tuning, no correctness bug.

**Concrete open items:**

- [x] **Measured 2026-10-13 — leave as-is.** On the real dev DB
      (`%APPDATA%/glogger.Dev/glogger.db`, 149 MB): **12 report rows,
      158 KB average `raw_json`, 1.79 MB total** — an order of magnitude
      under the "low tens of MB" threshold, so Phase 1's all-at-once
      materialization stays. Re-measure with
      `SELECT COUNT(*), AVG(LENGTH(raw_json)), SUM(LENGTH(raw_json))/1048576.0
      FROM character_item_snapshots` if report volume grows.
- [ ] If it grows past that: batch the scan (transaction per ~50
      reports, parsing inside each batch window). Keep the
      error-all-or-nothing semantics per batch, and keep Phase 1's
      read-connection scoping (read conns dropped before any `await`
      — that pattern was verified safe; don't regress it).
- [x] TOCTOU between read/write phases is nominal (values captured
      once, report rows are write-once) — no action needed, noted
      here so nobody "fixes" it into a re-read later.

---

## 3. ChatMessageList activeDay scroll reset — nextTick race

**Status: superseded 2026-10-12 (Session 38, `d4b83a0` + `a54817d`).** The day-log jump rewrite
replaced this path. Current shape in [ChatMessageList.vue](../../src/components/Chat/ChatMessageList.vue):

- The `dateNav.activeDay` watcher is `{ flush: 'post' }`, so it *does* see the jump's `highlightId`
  prop. It returns early only for a fresh, unconsumed highlight (the row's own scroll-into-view owns
  the position); once that highlight is consumed, a later day change resets normally.
- A `dayResetPending` flag hands the position to the `messages` watcher on the next window arrival, so
  the parent's late `messages` assignment can no longer re-clamp a reset that fired against the old
  scroll height — which is the failure this item described.
- A replacement landing while its tab is `v-show`-hidden is deferred, not discarded: the last visible
  `scrollTop`, first row id and row offsets are cached on scroll **and** at every `messages` watcher
  pre-flush while the list has layout, then replayed by the container's `ResizeObserver` on reveal,
  so a reader returning to the tab keeps their place instead of landing unanchored.

Items below are kept for reference only; re-verify live before touching this path again (the app has
no test for it). The "no scroll fight" constraint still holds and is now enforced by that flag.

**Where:** `src/components/Chat/ChatMessageList.vue` — the `watch` on
`props.dateNav?.activeDay` (~L330) that resets `scrollTop = 0` after a
day jump / "Back to Live".

**Why deferred:** The watcher awaits a single `nextTick()` before
resetting, but the parent (ChatSearchView) assigns `messages` only
after its own `await invoke(...)` resolves. If the parent's assignment
lands *after* this watcher's nextTick fires, the reset hits the OLD
scroll height and the newly rendered list can re-clamp `scrollTop` to
non-zero — day-jump would land mid-list. Intermittent by nature; not
statically provable. Needs live observation.

**Concrete open items (all moot — kept for reference):**

- [x] Repro attempt: slow network/dev-tools throttling + jump to a day
      far from the current window; check whether the list sometimes
      opens mid-list instead of at the top. Desc AND asc sort orders
      (top of window is the anchor either way — verified).
- [x] If it reproduces: preferred fix is watching both sources —
      `watch([() => props.dateNav?.activeDay.value, () => props.messages],
      ...)` so the reset runs only after BOTH change; alternative is
      double `nextTick`. **Not needed** — the `dayResetPending` flag is
      the chosen mechanism instead.
- [x] Known-good today (verified in review): no live conflict with the
      `messages.length`/`highlightId` watchers (no view passes
      `auto-scroll`; context mode clears highlightId before the day
      jump). If a future view passes both `auto-scroll` and `date-nav`,
      re-check ordering here.
- [x] Do NOT add a scroll fight: any fix must keep the
      "scroll to highlight" watcher winning when `highlightId` is set.
      **Still true** — the guard is the conditional early `return` on an
      unconsumed `highlightId`, not an unconditional one. The lost-anchor
      fallback takes the last preserved predecessor at/above the viewport top
      (`atOrAbove.last`), falling back to the nearest row from below when the
      viewport-top row was dropped — never blindly the first surviving row.
