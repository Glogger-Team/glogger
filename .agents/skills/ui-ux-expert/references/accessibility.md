# Accessibility (WCAG 2.2 AA)

Accessibility is not a phase; it is a property of the design. Target WCAG 2.2 Level AA, which is today's baseline standard.

## POUR

- **Perceivable** - information is available to senses other than one: text alternatives, contrast, captions, adaptable structure.
- **Operable** - everything works by keyboard, touch, and assistive tech; enough time; no seizures; navigable.
- **Understandable** - readable, predictable, and errors are explained.
- **Robust** - valid, semantic markup that works with current and future user agents.

## The AA checklist that matters most

### Color and perception

- [ ] Text contrast >= 4.5:1; large text (>= 24 px, or >= 18.66 px bold) >= 3:1.
- [ ] UI components, focus indicators and meaningful graphics >= 3:1 against adjacent colors.
- [ ] Color is never the only carrier of meaning (pair with text, icon, pattern).
- [ ] Works in grayscale and for the common color-vision deficiencies.
- [ ] Content reflows at 320 CSS px width and 400% zoom without loss (no horizontal scroll except for genuinely 2-D content like tables/plots).
- [ ] Text spacing overrides (line-height 1.5, paragraph 2em, letter 0.12em, word 0.16em) do not clip content.

### Keyboard and focus

- [ ] Every interactive element is reachable and operable by keyboard alone.
- [ ] No keyboard trap; Esc and Tab always get you out.
- [ ] Logical focus order and a visible focus indicator everywhere (never `outline: none` without a replacement).
- [ ] Focus is not obscured by sticky headers, overlays, or the keyboard (2.4.11 / 2.4.12).
- [ ] Focus appearance meets size/contrast expectations (2.4.13 is AAA but aim for it).
- [ ] Skip navigation link when a long nav precedes content.
- [ ] Target size >= 24x24 CSS px, or sufficiently spaced (2.5.8). 44x44 for touch is the comfort target.

### Semantics and structure

- [ ] Native HTML first: `button`, `a href`, `input` + `label`, `nav`, `main`, `h1..h6`, `ul`.
- [ ] Headings nest logically; one main landmark; landmarks labeled when repeated.
- [ ] Forms: every control has a programmatic label; errors are identified in text and described (3.3.1/3.3.3); required state is programmatic.
- [ ] Tables: real `<th>` with `scope` for data grids; captions for complex ones.
- [ ] Images: `alt` for informative, `alt=""` for decorative; charts have a text summary.
- [ ] Links whose text stands alone (no "click here"); link purpose is clear from context (2.4.4).
- [ ] Language of page (`lang`) and of parts where it changes.

### ARIA - the golden rules

1. Use native semantics if it exists.
2. Do not change native semantics unless you really must.
3. Every ARIA widget must be keyboard-operable.
4. Never put `role="button"` on something without button behaviour.
5. `aria-label` only when visible text cannot name it; keep the visible name in the accessible name (`aria-label` must contain the visible label text).
6. `aria-hidden="true"` only on truly decorative content; never on focusable elements.
7. Manage focus for dialogs (move in, trap, restore on close).

### Dynamic content

- [ ] Status messages announced (`role="status"` / `aria-live="polite"`), errors assertive where appropriate.
- [ ] Loading states announced, not just visual.
- [ ] Auto-updating content can be paused or hidden.
- [ ] No content that flashes more than 3 times per second.

### Motion and media

- [ ] `prefers-reduced-motion` respected (parallax, autoplay, large movement).
- [ ] Video captions and audio transcripts.
- [ ] Nothing autoplays with sound.
- [ ] Dragging movements have a single-pointer alternative (2.5.7).

### New in 2.2

- [ ] Consistent help: help mechanisms appear in the same relative place.
- [ ] Redundant entry: don't ask for information the user already provided in the same process (or offer it prefilled).
- [ ] Accessible authentication: no cognitive test (memory, puzzle) without an alternative (paste password, passkeys, email fallback).

## Manual test script

1. Unplug the mouse. Complete the primary task with Tab / Shift+Tab / arrows / Enter / Space / Esc.
2. Watch the focus ring at every stop - visible, not clipped, order sane.
3. Open and close every modal/overlay; focus returns to the trigger.
4. Zoom the app to 200% and 400%; check reflow and that nothing is lost.
5. Run a contrast checker on text, borders, icons, focus rings, disabled states.
6. Read the page with a screen reader (NVDA/Orca/VoiceOver) top to bottom; check names and roles.
7. Turn on reduced motion; confirm no essential meaning is lost.

## Tooling

- Browser/WebView2 devtools accessibility tree and lighthouse-style audits for the web build.
- axe-core or equivalent in dev checks when the project has a harness.
- Contrast calculators; color-blind simulation.
- Never trust automated tools alone - they catch roughly a third of issues. Manual keyboard + screen reader checks are the ground truth.

## In glogger

- WebView2 desktop app: keyboard support is a first-class path (the app targets long desktop sessions), so the focus ring and pane navigation conventions in `docs/architecture/ux-standards.md` are accessibility requirements, not just polish.
- The gold focus ring (`focus-visible:ring-accent-gold/60`) is the house indicator - keep it on new controls.
- Data tables must be keyboard-reachable where rows are actionable (`rowClickable` in `DataTable`); a mouse-only row is an accessibility bug, not an accepted drift.
