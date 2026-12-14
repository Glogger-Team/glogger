# UX Heuristics and Interaction Patterns

The behavioural layer: does the interface do what the user needs, and does it explain itself?

## Nielsen's 10, with UI examples

1. **Visibility of system status** - Show what is happening: loading rows, "Saving...", progress for long work, current filters, active tab, selected character. Latency rules: under 100 ms feels instant; up to 1 s keeps flow; beyond that show a busy state; beyond 10 s show progress and allow leaving.
2. **Match between system and the real world** - Use the player's vocabulary (quest, turn-in, vault, work order), not the schema's (`quest_key`, `vault_key`). Follow game conventions where they exist.
3. **User control and freedom** - Undo or cancel where possible; Esc backs out of the current layer only; destructive actions confirm or undo; never trap the user in a modal without an exit.
4. **Consistency and standards** - Same word for the same thing everywhere; same placement for the same control; platform conventions (Enter submits, Esc closes, Tab moves).
5. **Error prevention** - Disable impossible actions, constrain inputs, show consequences before committing, prefer undo over confirmation dialogs.
6. **Recognition over recall** - Show options and recent choices; keep context visible; don't make users remember codes or paths from another screen.
7. **Flexibility and efficiency** - Both a simple path and a power path: defaults for beginners, keyboard shortcuts, filters, presets, bulk actions for regulars.
8. **Aesthetic and minimalist design** - Every element competes for attention; remove what does not support the task. Secondary info goes behind disclosure, not into the main scan path.
9. **Help users recognize, diagnose, recover from errors** - Plain language, exact cause, a fix, preserved input, no error codes alone.
10. **Help and documentation** - Inline hints where the decision happens; documentation for the rare path; searchable when the surface is large.

## Forms

- One column. Labels above fields, visible and associated (`for`/`id`).
- Required vs optional: mark the minority, not the majority.
- Validate on blur or submit, not on every keystroke; re-validate on input after an error is shown.
- Put the error next to the field, explain the fix, keep the entered value, and move focus to the first invalid field on submit.
- Provide an error summary for long forms; link each entry to its field.
- Placeholder text shows an example, never the label.
- Use the right input type and autocomplete hints.
- Don't clear a form on error. Don't disable submit as a validation strategy unless the reason is obvious.
- Against destructive submission: confirm or offer undo; for catastrophic actions require a specific typed confirmation.

## Feedback

- Acknowledge every action within a frame: pressed state, then the result.
- Choose the channel by location: inline for the thing you're looking at, toast for something that happened elsewhere, banner for persistent/dismissible conditions, modal only when it blocks.
- Success messages can be quiet; failures must be loud enough to notice.
- Progress must be honest: determinate when you know the fraction, indeterminate otherwise, never a fake bar.

## Errors

Every error message has three parts: **what happened**, **why**, **what to do now**.

- "Couldn't plan the trip: no turn-in location known for this quest. Pick a quest with a resolved NPC or check the CDN data."
- Place the message at the point of failure, keep context, and offer the recovery action.
- Never blame the user, never apologize vaguely, never say "Something went wrong" as the whole message.
- Different failures stay distinguishable: distinguish "not found" from "lookup failed" and say which.

## Empty, loading, partial and error states

- Empty (first use): say what will appear here and how to start.
- Empty (filtered): say the filter is active and offer clear.
- Loading: skeleton of the real shape when it prevents layout shift; spinner only for short unknown waits.
- Partial: show what you have, label what is missing, never silently pretend complete.
- Error: what failed, what still works, retry.
- Every state uses the same layout shell as the loaded state, so the screen does not jump.

## Navigation and information architecture

- The user's mental model, not the implementation's module tree.
- Predictable back behavior; deep links for anything a user may return to.
- Tabs for parallel peer views; side lists for sequential browsing; breadcrumbs only for true hierarchy.
- Keep the current location visible (active tab, selected row, window title).
- Max ~5-7 top-level destinations; group beyond that.
- Preserve state when navigating away and back (keep-alive, stores, view prefs) - losing a filter or scroll position is a bug.

## Cognitive load and Laws of UX

- Fitts: make frequent targets large and close.
- Hick: fewer choices decide faster; group and default.
- Jakob: users expect other products to work like the ones they know.
- Miller/chunking: group information into 3-5 meaningful chunks, not magic 7 items.
- Tesler: move unavoidable complexity into the system, not the user.
- Peak-End: the last moment (success, error recovery) shapes memory; end flows well.
- Doherty: keep response under ~400 ms for flow.
- Aesthetic-Usability: looks matter, but never let polish hide a broken flow.
- Von Restorff: one distinct element is remembered; use it for the one thing that matters.

## UX writing

- Sentence case, plain verbs, active voice.
- Name things by what the user controls, not how the system is built.
- Keep an action's name through the flow: "Plan turn-ins" -> "Planning turn-ins..." -> "Turn-in route planned".
- Be specific: "No quests are turn-in-ready" beats "Nothing here".
- Numbers and units in copy must match what the data actually says.
- No exclamation, no jokes in error paths, no marketing voice inside the tool.

## Power use and keyboard

- Tab reaches everything; arrow keys move within composite widgets; Enter activates; Space toggles; Esc closes the topmost layer.
- Visible focus follows selection in lists; the selected row scrolls into view.
- Offer shortcuts for high-frequency actions and show them in tooltips.
- Don't steal global keys from inputs.

## Trust and ethics

- No dark patterns: no pre-checked subscriptions, no hidden destructive defaults, no confirmshaming, no fake urgency.
- Show what will happen before it happens, especially for destructive or irreversible actions.
- Respect user settings and never silently override them.
