# Design Systems

A design system is a product for the people building the product. Treat it with the same care as the UI it serves.

## Layers

1. **Primitive tokens** - raw values: color ramps, spacing scale, type scale, radius, shadow, duration.
2. **Semantic tokens** - intent: `surface-base`, `surface-elevated`, `border-default`, `text-secondary`, `accent-gold`, `state-success`, `state-error`.
3. **Component tokens** - per-component roles: `button-primary-bg`, `table-row-hover`.
4. **Components** - behavior + states + accessibility, not just markup.
5. **Patterns** - composed solutions (search + filter + list + detail).
6. **Documentation** - when to use, when not to, states, content guidance, accessibility notes.
7. **Governance** - contribution, review, versioning, deprecation.

## Tokens

- Name by role, not by value: `text-secondary` beats `gray-400`; `surface-elevated` beats `gray-800`.
- Two tiers minimum: primitives are private to the system; consumers use semantic tokens only.
- Support light/dark by swapping semantic values, never by editing components.
- Every token has a type and a documented purpose.
- Export machine-readable tokens (W3C DTCG format: `$value` / `$type`) when tooling consumes them.
- In Tailwind v4, tokens live in CSS via `@theme` - components consume utilities, not raw hex. No `tailwind.config.js` in CSS-first projects.

## Component API design

- Props describe intent, not implementation: `variant="primary"`, `size="sm"`, not `goldBg` or `paddingSmall`.
- Prefer composition (slots/children) over boolean explosion: `Card > CardHeader + CardBody` beats `cardHeaderShown`, `cardPadded`, `cardBorderless`.
- Controlled vs uncontrolled: the parent owns state when it needs to; the component owns it otherwise. Document which.
- Pass through native attributes (`class`, `aria-*`, `id`) rather than re-inventing them.
- Accessibility props are part of the API: label, describedby, invalid, required.
- Keep the visual contract stable: same component in two screens looks identical unless a documented variant says otherwise.

## State matrix (design every cell)

| State | Questions |
|---|---|
| Default | Is it obviously interactive? |
| Hover | Is there feedback without relying on it? |
| Focus | Visible, high contrast, not clipped? |
| Active/pressed | Immediate response? |
| Selected | Distinct from hover, persistent? |
| Disabled | Is the reason obvious? Is it focusable (usually no)? |
| Loading | Does it block double-submit? Is the label still meaningful? |
| Error | Does it explain and recover? |
| Empty | Does it invite the next action? |
| Read-only | Looks different from disabled? |

## Documentation template

```markdown
# Component name

One-sentence purpose.

## When to use / when not

## Anatomy (diagram or ASCII)

## Variants and sizes

## States

## Content guidelines (labels, errors, empty text)

## Accessibility (roles, keyboard, announcements)

## Related components
```

## Governance

- Every component has an owner and a review path.
- Additive changes are minor; renamed props or removed variants are major with a migration note.
- Deprecate before deleting: mark, document the replacement, give a release of overlap.
- Accepted drift is recorded once with a decision, not re-litigated per review.
- The system's tests are visual states, keyboard paths, and token usage - a component without those is unverified.

## Anti-patterns

- Token soup: hundreds of one-off tokens instead of a small semantic set.
- Components with 30 boolean props.
- A "system" that is only Figma frames with no code parity.
- Documentation that restates the code instead of explaining decisions.
- Drift between marketing/marketing-style components and app components.
