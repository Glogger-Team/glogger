# UI/UX primary sources for glogger desktop screens

**Purpose:** What primary sources should drive review and iteration of glogger's
dense desktop screens (especially Character → Quests / the turn-in planner),
beyond what `docs/architecture/ux-standards.md` already defines. Findings only;
no code changes.

**Scope note:** WCAG 2.2 is written for web content, but glogger renders a Vue
UI inside a Tauri WebView, so its measurable criteria (contrast, resize, focus,
target size) apply to the on-screen pixels. [INFERENCE — the criterion text does
not mention desktop apps; the WebView rendering model is the bridge.]

## Source table

| Source (owner) | What it owns | Citation | Why it matters here |
| --- | --- | --- | --- |
| W3C WCAG 2.2, REC 2024-12-12 (W3C) | 1.4.3 contrast 4.5:1 / 3:1 large; 1.4.4 resize to 200% without loss of content or function; 2.4.7 focus indicator visible; 2.4.11 focused component not entirely hidden by author content; 2.5.8 pointer targets 24x24 CSS px or 24px-circle spacing; 2.4.6 headings/labels describe purpose | <https://www.w3.org/TR/WCAG22/>; anchors: `#contrast-minimum`, `#resize-text`, `#focus-visible`, `#focus-not-obscured-minimum`, `#target-size-minimum`, `#headings-and-labels`; understanding pages at <https://www.w3.org/WAI/WCAG22/Understanding/> | Objective, testable thresholds for the reported tiny-text, long-route, and label problems. 2.5.8's *Essential* exception explicitly names interactive data visualizations where targets are necessarily dense — glogger's tables lean on that, not on hand-waving. |
| Nielsen Norman Group, *10 Usability Heuristics for User Interface Design* (Jakob Nielsen, 1994; last reviewed 2024-01-30) | #1 visibility of system status; #2 match system ↔ real world; #4 consistency and standards; #5 error prevention; #6 recognition over recall; #7 efficiency/shortcuts; #8 aesthetic/minimalist ("every extra unit of information … competes with the relevant units"); #9 recognize, diagnose, recover from errors | <https://www.nngroup.com/articles/ten-usability-heuristics/> | Heuristic lens for the crowded Active tab, misleading labels, and reporting errors the user cannot act on. Primary source (Nielsen's own article), not a summary. |
| Vite docs — Hot Module Replacement (Vite) | HMR applies updates "without reloading the page or blowing away application state"; first-party Vue SFC integration | <https://vite.dev/guide/features#hot-module-replacement> | Explains *why* a false error can survive an HMR pass: new code beside old component/store state. |
| Vue 3 official Style Guide (Vue) | Priority A–D rule categories; "mindful deviations are encouraged" with a good reason | <https://vuejs.org/style-guide/> | Supports the repo's own conventions where they are deliberate, without treating the guide as a mandate to restyle. |
| Tailwind CSS v4 `font-size` docs (Tailwind Labs) | `text-xs` = 12px, `text-sm` = 14px, `text-base` = 16px; arbitrary values via `text-[<value>]` | <https://tailwindcss.com/docs/font-size> | Turns "tiny text" into a concrete token question (`text-xs` vs `text-sm`) against the repo's actual classes. |
| glogger `docs/architecture/ux-standards.md` | Desktop-first, full-width, information-dense; no page-level scrollbar, each pane owns its overflow; wheel follows hover; list focus follows selection; left/center/right pane ownership; "tell the user why [a region] is empty and what they can do" | `docs/architecture/ux-standards.md:13`, `:44-68`, `:87-100`, `:199-203` | The repo's contract; this file adds primary-source backing, not a second contract. |
| glogger `AGENTS.md` | Every Pinia store needs `acceptHMRUpdate`; HMR can unmount a widget when a composable export + consumer change in one pass — verify with a reload; grid census gate | `AGENTS.md:52`, `:197`, `:205`, `:214` | Authoritative local rules for the stale-HMR problem and the table census. |
| glogger `src/composables/useKeyboard.ts` | Actual keybind behavior; selected row scrolled into view with `scrollIntoView({ block: "nearest" })` | `src/composables/useKeyboard.ts:41-135`, especially `:77-82` | The code that must keep working when a list/route is added or restyled. |
| glogger `scripts/check-grid-standards.py` | Machine-enforced raw-`<table>` census and the explicit exemption list | `scripts/check-grid-standards.py:2`, `:12-22`; gate at `AGENTS.md:197` (`npm run check:grids`) | Density changes that add a raw table are a gate failure, not a style opinion. |

## Concrete rules that apply to glogger

### Text size and legibility

1. Primary values and row labels should be `text-sm` (14px) or larger; `text-xs`
   (12px) is for secondary metadata only, never the only copy of a value.
   Tailwind v4 documents the three sizes; WCAG 1.4.4 requires resize to 200%
   without loss of content or function. [INFERENCE — neither source mandates a
   14px floor; it is the practical reading of the two together against the
   repo's `text-xs` rows, e.g. `src/components/Character/WorkOrdersTodoPanel.vue:93,165`.]
2. Normal text ≥ 4.5:1 contrast, large text (≈18px / 14px bold) ≥ 3:1 (WCAG
   1.4.3). Check any new `text-muted` / `text-dim` token against
   `docs/architecture/color-standards.md`.
3. A visible focus indicator is required (WCAG 2.4.7), and the focused item may
   not be *entirely* hidden by author-created content (WCAG 2.4.11) — sticky
   group headers and tab bars in dense panes are exactly the risk case the
   WCAG understanding page calls out (F110: sticky header/footer hiding focus).

### Dense lists, routes, and overflow

1. Every long list or route gets **its own** scroll container with a visible
   affordance; there is no page-level scrollbar and the wheel follows the hover
   target (`ux-standards.md:13`, `:88-90`). Existing patterns to copy:
   `src/components/Dashboard/widgets/TripPlannerWidget.vue:79`
   (`overflow-y-auto max-h-64`) and `src/components/Inventory/ConsolidateTab.vue:116`
   (`max-h-32 overflow-y-auto`). [INFERENCE — attributing the reported "missing
   scrollbar on a long route" symptom to this pane-overflow rule rather than to
   a new pattern.]
2. Keyboard selection must scroll the selected row into view
   (`useKeyboard.ts:77-82`); WCAG 2.4.11 adds that the focused row must not be
   fully hidden. Preserve both when adding a route step list.
3. Clickable rows and icon buttons need ≥ 24x24 CSS px hit areas, or the
   24px-circle spacing exception (WCAG 2.5.8). Dense tables are served by the
   criterion's *Essential* exception, but icon-only controls are not — give them
   real targets. WCAG's example about author-modified scrollbars also argues
   for spacing around a custom scrollbar.

### Pane ownership and screen density

1. Left = navigation/selection, center = main content, right = contextual
   detail; side panes collapsible via `useViewPrefs` (`ux-standards.md:92-100`).
   A crowded Active tab is a pane doing two jobs: move secondary content to the
   right pane or a collapsible, and keep primary data visible without expansion
   (`ux-standards.md:59`). NN/g #8 says every extra unit competes with relevant
   information; #6 says keep options visible rather than requiring recall.
2. Data tables use the shared `DataTable` or a listed exemption; the census is
   enforced by `scripts/check-grid-standards.py` (see source table). Density
   work must not add an unexempted raw `<table>`.
3. Shortcuts and persistence are already the repo's intent (keybinds in
   `useKeyboard.ts:41-135`, view prefs in `ux-standards.md:147-166`); NN/g #4
   (consistency) and #7 (efficiency for experts) support keeping those stable
   while restyling.

### Truthful labels and error states

1. Headings and labels must describe topic or purpose (WCAG 2.4.6). A badge
    such as "Can make" that appears before requirements are actually satisfied
    mislabels state: pair WCAG 2.4.6 with NN/g #2 (speak the user's language,
    not internal state) and #9 (plain language, precisely state the problem,
    suggest a solution).
2. NN/g #1 (visibility of system status): show derived/computed state as
    derived, and surface when data is stale or unverified instead of presenting
    it as fact. Empty states must say why and what to do
    (`ux-standards.md:199-203`).

### Fresh live verification (the stale-HMR trap)

1. Vite HMR deliberately preserves application state; combined with the repo's
    recorded failure mode (`AGENTS.md:214`) this means an error seen only after
    an HMR pass can be false. Verify UI findings after a full reload / fresh
    launch, and keep `acceptHMRUpdate` on every Pinia store (`AGENTS.md:205`).
    NN/g #1 and #9 support the same rule from the user side: do not report a
    problem the running app cannot reliably show.

## Review checklist — the five reported problems

- [ ] **Text size:** primary values at `text-sm` (14px) or larger; `text-xs`
      only for secondary metadata. Check at 200% zoom with no clipped content
      (WCAG 1.4.4; Tailwind `font-size`).
- [ ] **Contrast/focus:** new muted/dim tokens meet 4.5:1 (3:1 for large text)
      and the focus ring is visible (WCAG 1.4.3, 2.4.7).
- [ ] **Long list / route:** the overflowing pane has its own scroll container
      and a visible scroll affordance; keyboard selection scrolls into view;
      the focused row is never fully hidden by a sticky header
      (`ux-standards.md:88-90`; `useKeyboard.ts:77-82`; WCAG 2.4.11;
      patterns at `TripPlannerWidget.vue:79`, `ConsolidateTab.vue:116`).
- [ ] **Pane ownership:** left/center/right roles match `ux-standards.md:92-100`;
      secondary content from the crowded Active tab moved out of the center
      pane; no new raw `<table>` outside the census (`check-grid-standards.py`).
- [ ] **Truthful labels:** each badge/label states what it actually means
      (WCAG 2.4.6); no "Can make"-style claim that outruns requirement
      evaluation; error and empty states say why and what to do
      (NN/g #2, #9; `ux-standards.md:199-203`).
- [ ] **Fresh verification:** reproduce after a full reload, not HMR alone
      (Vite HMR docs; `AGENTS.md:205,214`); do not file a finding from a
      stale-HMR screen.

## What this file does not duplicate

The repo's desktop/density/pattern contract stays in
`docs/architecture/ux-standards.md`; this file only adds primary-source backing
and the problem-tied checklist above.

## Claims rejected or left unsupported

- **Apple HIG desktop guidance:** the official *Tables* page
  (<https://developer.apple.com/design/human-interface-guidelines/tables>)
  returned HTTP 404 when fetched, so no Apple-specific table/scroll rule is
  asserted here. [Attempted primary source, unavailable — not cited.]
- **A literal "Can make" label in code:** grep for `can\s?make` across `src/`
  found no UI label; the only match is a comment at
  `src/composables/storageConsolidationLogic.ts:315`. It is treated as
  user-reported wording, not a verified code label; the rule is cited to WCAG
  2.4.6 and NN/g #2/#9, not to a file location.
- **Aesthetic-default warnings from the Anthropic frontend-design skill:**
  out of scope for this assignment and not evaluated; no aesthetic default was
  adopted from them.
- **Blog summaries / AI-written design write-ups:** excluded by the source
  rules; every claim above points at a standard, an official doc, or a repo file.

## Change control

Re-read the linked primary sources when WCAG, Vite, or Tailwind versions change,
and cite the version/anchor rather than memory. Local claims point to line
numbers — update them if the referenced files move.
