# Widget: Turn-in Planner

**ID:** `turn-in-planner` | **Default size:** Medium | **Config:** No | **Component:** `widgets/TurnInPlannerWidget.vue`

Plans a single trip that picks up owned items, makes missing ones when possible, and turns in ordinary quests and work orders. It uses the same shared selection and routing code as the Turn-in planner tab on the Character → Quests screen.

## Features

- **Start zone** — defaults to the current zone; `Current` re-reads live game state.
- **Ready / May craft** — Ready includes only turn-in-ready items. May craft includes items whose missing objectives have a producing recipe, sufficient skill level and owned ingredients; it is a best-effort hint, not a proof of multi-step production.
- **Quests / Orders / Both** — scope selectors. The selected scope is highlighted and the plan button names it.
- **Plan action** — calls `plan_turn_in_batch`; route steps render in the shared `RouteStepsPanel`.

`useTurnInBatch.ts` owns candidate classification, mode filtering and the batch invoke. The widget does not keep a separate copy of those rules. See [trip-routing.md](../../trip-routing.md) for the backend command and route phases.

The Trip Planner widget handles point-to-point travel only; see [widget-trip-planner.md](widget-trip-planner.md).
