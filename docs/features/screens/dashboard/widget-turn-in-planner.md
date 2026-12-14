# Widget: Turn-in Planner

**ID:** `turn-in-planner` | **Default size:** Medium | **Config:** No | **Component:** `widgets/TurnInPlannerWidget.vue`

Plans a single trip that picks up owned items, adds Craft/Gather stops for missing objectives, and turns in ordinary quests and work orders. It uses the same shared selection and routing code as the Turn-in planner tab on the Character → Quests screen.

## Features

- **Start zone** — defaults to the current zone on first use; the choice persists afterwards, and `Current` re-reads live game state.
- **Turn in now / Include production** — Turn in now selects material-ready routable items. Include production widens selection: Known recipes adds quests whose item has a producing recipe, Anything routable selects every routable item; the backend emits Craft/Gather stops for missing objectives. The producing-recipe check decides which quests the Known recipes scope offers; it checks one recipe's skill requirement and ingredient quantities, but that is a single recipe and does not prove multi-step production.
- **Quests / Orders / Both** — scope selectors. The selected scope is highlighted and the plan button names it.
- **Plan action** — calls `plan_turn_in_batch`; route steps render in the shared `RouteStepsPanel`.

Start zone, mode and scope persist through `useTurnInPlannerPrefs` and are shared with the Turn-in planner tab.

`useTurnInBatch.ts` owns candidate classification, mode filtering and the batch invoke. The widget does not keep a separate copy of those rules. See [trip-routing.md](../../trip-routing.md) for the backend command and route phases.

The Trip Planner widget handles point-to-point travel only; see [widget-trip-planner.md](widget-trip-planner.md).
