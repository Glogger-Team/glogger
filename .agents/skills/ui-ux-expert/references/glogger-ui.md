# glogger UI

Project-specific application of the general guidance. The repository docs are the source of truth; this file indexes them and records the traps that are easy to miss.

## Stack

- Tauri v2 desktop shell (WebView2 on Windows), desktop-first for 1920x1080+.
- Vue 3 + Pinia, no `vue-router` (views switched via provide/inject navigation, keep-alive by `v-if="visited.has(view)"` + `v-show` in `App.vue`).
- Tailwind v4, CSS-first (`@tailwindcss/vite`; no `tailwind.config.js` / `postcss.config.js`).
- Rust backend (`glogger_lib`) with SQLite; frontend talks over `invoke`.

## Read before UI work

- `docs/architecture/ux-standards.md` - navigation, layout, panes, keyboard, empty states, toasts, consistency checklist, `DataTable` rules, accepted drift.
- `docs/architecture/styling.md` and `docs/architecture/color-standards.md` - tokens and color rules.
- `docs/architecture/layout-patterns.md` - pane and shell patterns.
- `docs/architecture/shared-components.md` - the component inventory before hand-rolling anything.
- `docs/architecture/ux-composables.md` - keyboard, view prefs, toast and friends.
- `docs/architecture/typography-audit.md` - the type scale and its known exceptions.

## Non-negotiables for this app

- Use the full window width for data views; no centered mobile column, no `max-w-*` on data layouts without a readability reason.
- Prefer tables and horizontal metadata over stacked cards; compact row heights (`py-1`..`py-1.5`) and dense columns.
- Each pane scrolls independently; the page itself never scrolls. Content area fills the remaining viewport height.
- 1-, 2-, or 3-pane layouts: left = navigation/filter, center = main, right = detail. Side panes collapsible and remembered via `useViewPrefs`.
- Sticky menu bar and sub-screen tabs; tabs never scroll.
- Use shared primitives instead of new markup: `DataTable`, `EmptyState`, `TabBar`, entity inlines (`ItemInline`, `SkillInline`, `NpcInline`, `AreaInline`), `.btn`, `.input`, `.card`, `.tab`, `.error-box`.
- Gold is the primary accent (selection, active, primary action); green/red/blue/warning are semantic only.
- Type scale: `text-base` titles, `text-sm` body/labels, `text-xs` metadata, `text-[0.65rem]` fine print/section headers.
- Prefer `gap-*` over margins: `gap-4` sections, `gap-2` related, `gap-1`/`gap-1.5` tight groups.
- Empty states are specific: why it's empty and what to do next. Loading is a skeleton or inline spinner, never a blank pane.

## DataTable

A header-row + data-row grid MUST use `DataTable` (`src/components/Shared/DataTable.vue`): `compact`, `size="sm"`, `rowClickable` + `@row-click`, `rowClass`, `rowKey`, `@sort`, `loading`/`emptyText`/`emptyHint`, `emptyVariant="compact"`. The parent owns the scroll container. `rowClick` fires for every clicked row even without `rowClickable`, so a mixed-actionability grid re-checks the row in its handler. Raw `<table>` is only for the exemptions in the doc. Run `npm run check:grids` when touching a table.

## Keyboard and state

- `useKeyboard` composable: Up/Down (or W/S) list navigation, Left/Right (or A/D) pane focus, Shift+Left/Right (or Q/E) tab cycling, Esc priority: close detail -> deselect -> dismiss toast.
- Selected list item scrolls into view; active pane has a subtle indicator.
- Persist per-screen prefs (sort, filters, collapsed panes) via `useViewPrefs`; never persist transient selection, scroll position, or toast state.

## Vue traps (from AGENTS.md)

- SFC template root must be a single element: a comment before the root makes the root a Fragment and silently drops fallthrough attrs. Keep template comments inside the root.
- Inline type literals in template expressions fail `vue-tsc` (TS1005); shape rows in `computed`. `as number` / `as string` in slots is fine.
- Single-getter-array `watch(() => [...])` compares the array reference; use multi-source `watch([() => ...])` (`scripts/check-watch-forms.py` enforces).
- Every Pinia store needs an `acceptHMRUpdate` block; add it when touching a store.
- Never parse display-formatted time strings - parse machine formats, format at render.

## Verification

- Frontend gate: `npm run build` (`vue-tsc --noEmit && vite build`) - no frontend test runner beyond pure helper pins.
- Grid census: `npm run check:grids`.
- Rust: `cd src-tauri && cargo test --lib` and `cargo clippy --all-targets -- -D warnings`.
- Visual/live: use the `glogger-smoke` skill (WebView2 CDP on 9222, drive via `navigateToView`, assert render -> sort -> drill -> silence, `tab.errors()` empty).
- Markdown: lint changed docs through the `mise run lint:*` tasks.

## Review culture

- Accepted drift in `ux-standards.md` is decided; do not re-file it.
- Every finding needs file:line evidence and a same-class sibling sweep. Quote the code, not the transcript.
- Distinguish what you ran from what you infer.
