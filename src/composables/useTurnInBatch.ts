import { invoke } from "@tauri-apps/api/core";
import type {
  CraftableStatus,
  OwnedItemStock,
  PlannedRoute,
  QuestTurnInStatus,
  TravelConfig,
} from "../types/tripRouter.specta";

export interface TurnInWorkOrder {
  questKey: string;
  quantity: number;
}

export interface TurnInCandidate {
  key: string;
  name: string;
  ready: boolean;
  canMake: boolean;
  /** Why the one-recipe hint passed or failed (null when the hint lookup failed). */
  craftReason: CraftableStatus | null;
  routable: boolean;
  missing: string[];
  note: string;
  isWorkOrder: boolean;
}

export type TurnInMode = "ready" | "recipe" | "anything";

interface LoadCandidatesParams {
  questKeys: string[];
  workOrders: TurnInWorkOrder[];
  ownedStock: OwnedItemStock[];
  skills: Record<string, number>;
  displayName?: (key: string) => string;
}

interface LoadCandidatesResult {
  statuses: QuestTurnInStatus[];
  craftableByKey: Record<string, CraftableStatus>;
  craftableError?: string;
  candidates: TurnInCandidate[];
}

interface PlanBatchParams {
  wantedKeys: string[];
  workOrders: TurnInWorkOrder[];
  ownedStock: OwnedItemStock[];
  startZone: string;
  travelConfig: TravelConfig;
  includeProduction: boolean;
  includeGather: boolean;
}

/** Build the same candidate classification for the widget and the Quests tab. */
export async function loadTurnInCandidates({
  questKeys,
  workOrders,
  ownedStock,
  skills,
  displayName,
}: LoadCandidatesParams): Promise<LoadCandidatesResult> {
  const allKeys = [
    ...new Set([...questKeys, ...workOrders.map((o) => o.questKey)]),
  ];
  const quantityOverrides = Object.fromEntries(
    workOrders.map((o) => [o.questKey, o.quantity]),
  );
  const statuses = await invoke<QuestTurnInStatus[]>(
    "get_quest_turn_in_statuses",
    {
      questKeys: allKeys,
      ownedStock,
      quantityOverrides,
    },
  );
  let craftableByKey: Record<string, CraftableStatus> = {};
  let craftableError = "";
  try {
    craftableByKey = await invoke<Record<string, CraftableStatus>>(
      "get_quest_craftable_statuses",
      {
        questKeys: allKeys,
        ownedStock,
        skills,
        quantityOverrides,
      },
    );
  } catch (e) {
    craftableByKey = {};
    craftableError = `Craftability lookup failed: ${String(e)}`;
  }
  const statusByKey = new Map(statuses.map((s) => [s.questKey, s]));
  const orderKeys = new Set(workOrders.map((o) => o.questKey));
  const candidates = allKeys.map((key) => {
    const status = statusByKey.get(key);
    const hasItems = !!status?.objectives.length;
    const hasZone = !!status?.turnInZone;
    const routable = hasItems && hasZone;
    const ready = !!status?.ready && routable;
    const unverified = (status?.unverified ?? []).filter(
      (u) => u !== status?.turnInObjective,
    );
    const craftReason = craftableByKey[key] ?? null;
    return {
      key,
      name: displayName?.(key) ?? key.replace(/_/g, " "),
      ready,
      canMake: ready || craftReason === "craftable",
      craftReason,
      routable,
      missing:
        status?.objectives
          .filter((o) => o.missing > 0)
          .map((o) => `${o.itemName} (${o.owned}/${o.required})`) ?? [],
      note: [
        !hasItems ? "no item objective" : !hasZone ? "no turn-in zone" : "",
        unverified.length ? `Not checked: ${unverified.join("; ")}` : "",
      ]
        .filter(Boolean)
        .join("; "),
      isWorkOrder: orderKeys.has(key),
    };
  });
  return { statuses, craftableByKey, candidates, craftableError };
}

/** Ready selects material-ready+routable candidates; recipe adds one-recipe hints; anything selects every routable candidate (the backend adds Craft/Gather stops for missing objectives). */
export function keysForMode(
  candidates: TurnInCandidate[],
  mode: TurnInMode,
): string[] {
  return candidates
    .filter((c) => {
      if (!c.routable) return false;
      if (mode === "ready") return c.ready;
      if (mode === "recipe") return c.ready || c.canMake;
      return true;
    })
    .map((c) => c.key);
}

/** Split selected keys into quest keys and quantity-bearing work orders. */
export async function planTurnInBatch({
  wantedKeys,
  workOrders,
  ownedStock,
  startZone,
  travelConfig,
  includeProduction,
  includeGather,
}: PlanBatchParams): Promise<PlannedRoute> {
  const wanted = new Set(wantedKeys);
  const orderKeys = new Set(workOrders.map((o) => o.questKey));
  return invoke<PlannedRoute>("plan_turn_in_batch", {
    questKeys: wantedKeys.filter((k) => !orderKeys.has(k)),
    workOrders: workOrders.filter((o) => wanted.has(o.questKey)),
    ownedStock,
    startZone,
    travelConfig,
    includeProduction,
    includeGather,
  });
}
