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
  const { prefs, update } = useViewPrefs<TurnInPlannerPrefs>(
    "turn-in-planner",
    {
      startZone: "",
      mode: "ready",
      scope: "both",
      excludeGather: false,
    },
  );
  // useViewPrefs merges stored values without validating them. An unknown mode
  // would fall through keysForMode's default arm ("anything") while no mode
  // button is highlighted, so clamp hand-edited or corrupted settings.
  const modes: TurnInMode[] = ["ready", "recipe", "anything"];
  if (!modes.includes(prefs.value.mode)) update({ mode: "ready" });
  if (!["quests", "orders", "both"].includes(prefs.value.scope)) {
    update({ scope: "both" });
  }
  if (typeof prefs.value.excludeGather !== "boolean") {
    update({ excludeGather: false });
  }
  return { prefs, update };
}
