import { useViewPrefs } from "./useViewPrefs";
import type { TurnInMode } from "./useTurnInBatch";

export interface TurnInPlannerPrefs {
  startZone: string;
  mode: TurnInMode;
  scope: "quests" | "orders" | "both";
  /** Drop no-recipe Gather stops (and their production lines) from batch plans. */
  excludeGather: boolean;
  [key: string]: unknown;
}

/**
 * Shared control state for every turn-in planner surface (Quests tab and
 * dashboard widget). One screenKey means one persisted object and one reactive
 * instance - the two surfaces always show the same From zone and mode.
 */
export function useTurnInPlannerPrefs() {
  return useViewPrefs<TurnInPlannerPrefs>("turn-in-planner", {
    startZone: "",
    mode: "ready",
    scope: "both",
    excludeGather: false,
  });
}
