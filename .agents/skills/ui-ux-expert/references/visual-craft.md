# Visual Craft

How to make an interface look deliberate instead of generated.

## Hierarchy

- Decide the scan order before styling: what must the eye hit first, second, third? Make exactly one thing loudest.
- Cues, strongest first: size, weight, contrast, color, position, whitespace, motion.
- One primary action per view; secondary actions neutral; destructive actions separated and clearly marked.
- Section headers are signposts, not decoration: consistent style, sentence case, no all-caps labels unless the product's voice is genuinely all-caps.
- If everything is emphasized, nothing is. When a screen feels flat, remove emphasis rather than add more.

## Layout

- Use a grid and align to it. Every element should share an edge with something.
- Group by proximity: related things close, unrelated things separated. Whitespace is a grouping tool before it is a spacing tool.
- Prefer horizontal arrangements on desktop when the content fits; stack only when items genuinely need full width.
- Left-align content unless centering serves a real purpose (empty states, dialogs, onboarding moments).
- Keep reading columns under ~80 characters for prose.
- Repeat structure: same header, same toolbar, same pane widths across screens. Consistency reads as quality.
- Design the full window, not a narrow column: glogger targets 1920x1080 and up.

## Spacing

- Use one scale (4 / 8 px steps). Never mix arbitrary values with scale values.
- Prefer `gap` over margins for siblings.
- Spacing encodes relationship: `gap-1` tight, `gap-2` related, `gap-4` sections.
- Padding inside a container should be at least the gap between its children, or the grouping reads wrong.
- Dense data views earn tight spacing; dialogs and reading surfaces earn generous spacing. Same app, different contexts.

## Typography

- Two families at most; often one family with a disciplined scale is better.
- Establish a scale (e.g. 11 / 12 / 13 / 14 / 16 / 20 / 24) and use only those steps.
- Line height: ~1.4-1.6 for body, 1.1-1.25 for headings.
- Use weight and color for hierarchy before adding font sizes.
- Sentence case for labels and buttons ("Save changes", not "Save Changes" or "SAVE CHANGES").
- Tabular numerals (`tabular-nums`) for any column of numbers, counts, prices, or timers.
- Truncate with a title/tooltip or a detail panel; never hide the only copy of important text.
- Monospace is for machine data (keys, IDs, log lines), not for body copy.

## Color

- Define semantic roles, not raw hex in components: background, surface, elevated, border, text primary/secondary/dim, accent, success, warning, error, info.
- One accent for selection and primary action; reserve other hues for meaning.
- Dark UI: avoid pure black and pure white; use layered surfaces for elevation instead of shadows.
- Check every text/background pair against 4.5:1, and every control boundary against 3:1.
- Never encode state with color alone: pair it with text, an icon, or weight.
- Test grayscale: if the design collapses, the hierarchy relied on hue alone.

## Data display

- Tables: text left-aligned, numbers right-aligned, units in the header, consistent decimals.
- Sticky header for scrollable grids; row hover; selected row distinct from hover.
- Every column has a purpose. If nobody would sort or act on it, cut it.
- Give long values room or truncate deliberately; never let a column squeeze the primary identifier.
- Sorting and filtering are visible affordances, not hidden gestures.
- Empty, loading, error and "no matches for filter" are different states with different copy.

## Icons and imagery

- Icons support labels; icon-only buttons need an accessible name and a tooltip.
- Use one icon family and one stroke weight. Never mix emoji with UI icons.
- Decorative images get out of the way; informative images carry meaning that the layout explains.

## Motion

- Motion answers: what changed, where did it come from, where did it go.
- Durations: 100-150 ms for state feedback, 200-300 ms for entrances/transitions, longer only for large spatial moves.
- Ease-out for entering, ease-in for exiting; exit faster than enter.
- Animate opacity and transform; avoid animating layout properties that thrash.
- Always honor `prefers-reduced-motion` and keep the final state intact without animation.

## States and polish

- Design hover, focus, active, selected, disabled, loading, and read-only for every control.
- Focus ring must be visible on every surface and never clipped by `overflow-hidden`.
- Disabled controls explain why (tooltip or helper text) when the reason is not obvious.
- Transitions between states should not jump layout; reserve space.

## Anti-patterns

- The generic card kit: identical rounded cards, same shadow, same radius regardless of hierarchy.
- A tracked-out ALL-CAPS eyebrow above every heading.
- Gradient washes and glows used as decoration rather than meaning.
- Center-aligned dashboards, walls of identical stat cards, and hero sections inside tools.
- Tiny gray text on slightly-less-gray backgrounds for metadata that matters.
- Placeholder-only labels; icon-only actions without names.
- Animation on every hover; staggered entrance animations for static panels.

## Self-check

- Squint: does the intended hierarchy survive?
- Grayscale: does it still work?
- 200% zoom and 320 px width: does it reflow without loss?
- Keyboard only: can you reach and see everything?
- Read every string aloud: does it sound like the product, not the developer?
