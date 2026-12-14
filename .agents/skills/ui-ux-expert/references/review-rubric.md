# UI Review Rubric

Use for reviewing a UI diff or critiquing your own design before shipping.

## Severity

| Severity | Definition | Examples |
|---|---|---|
| **Blocker** | The UI cannot be used or the build fails | Crashes on open, unreachable primary action, no keyboard path to a core task |
| **Critical** | A core task is broken or data is shown wrongly | Wrong counts, actions that silently do nothing, destructive action without confirmation/undo |
| **High** | Serious usability or accessibility failure with a workaround | Missing error state, focus lost after an action, contrast below AA on body text |
| **Medium** | Friction or inconsistency that a regular user will hit | Inconsistent labels, cramped layout, unclear empty state, missing loading indicator |
| **Low** | Polish, edge-case, or maintainability | Misaligned rows, inconsistent padding, minor copy awkwardness |
| **Nit** | Subjective preference | "I'd prefer the other icon" |

Fix-now bar: blocker, critical, high, and medium when cheap and in-scope. Everything below is backlog with a reason.

## Dimensions

### 1. Visual hierarchy and layout

- Is the most important thing obviously the most important?
- Does the layout use the available desktop space, or is it a centered mobile column?
- Alignment, spacing scale, grouping - anything arbitrary?
- Does it work at 1920x1080 and at the smallest supported size?

### 2. Interaction and states

- Every control: default/hover/focus/active/disabled/loading designed?
- Every async surface: loading, empty, error, partial?
- Does the UI respond immediately, and does long work show progress?
- Can the user recover from mistakes (undo/cancel/back)?

### 3. Accessibility

- Keyboard path complete, focus visible and unobscured, targets big enough?
- Contrast measured, not assumed?
- Labels programmatic, errors explained, roles/semantics correct?
- Motion respects reduced-motion?

### 4. Content and copy

- Terminology consistent with the rest of the app?
- Empty/error/success copy specific and actionable?
- Numbers, units and counts truthful?
- No developer jargon leaking to the user?

### 5. Data honesty

- Are missing/unknown values shown as missing, not as zero?
- Partial data labelled as partial?
- Ready/complete claims only when the data supports them?

### 6. Consistency

- Reuses the shared component and the established pattern where one exists?
- Same word, same place, same look as sibling screens?
- No new one-off style where a token exists?

### 7. Performance and robustness

- Huge lists virtualized or paginated where needed?
- No layout shift from late data; skeletons match the final shape?
- Long strings, empty strings, and absurd numbers handled?

### 8. Architecture fit

- Follows the repo's conventions for where logic and state live?
- Any duplicated backend logic in the frontend (or vice versa)?
- New state persisted/cleared in the right place?

## Finding format

```text
[severity] file:line - one-sentence claim
Evidence: the exact code/text and why it fails the claim.
Fix: the smallest correct change.
Sweep: the same-class pattern searched elsewhere + hit count.
```

Rules:

- Verify the quoted lines before filing; re-read them in the frozen revision.
- Never file the same issue twice; check the existing decision ledger (accepted drift) first.
- Do not file a finding a gate row already covers - gates are facts, not per-file findings.
- Label inference as inference. A claim about library behaviour needs a source.
- One finding, one class: if the same defect shape appears in several places, file the class once with the locations.

## Self-review before presenting

- Squint test: hierarchy survives?
- Grayscale test: still readable?
- Keyboard-only test: everything reachable and visible?
- Zoom test: 200% and 400%?
- State walk: empty -> loading -> partial -> error -> success -> disabled?
- Copy read: every string aloud?
- Consistency diff: compare with the nearest sibling screen.
- Honesty diff: does any label overclaim what the data proves?

## Sign-off

UI work is done when: no blocker/critical/high findings remain, the AA checklist was run, all states were exercised, and the build + repo gates pass. A design you have not rendered is not done.
