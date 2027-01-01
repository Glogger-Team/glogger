/**
 * Pure, dependency-free core of the Statehelm gift planner.
 *
 * No Vue, Pinia, or Tauri imports — runnable under plain `node --test`
 * (see `statehelmPlannerLogic.test.ts`). The composable
 * (`useStatehelmPlanner.ts`) wires these to stores and IPC.
 */

/** Minimal shape of a backend gift match needed for assignment. */
export interface MatchInput {
  vault_key: string;
  item_name: string;
  npc_key: string;
  desire: string;
  pref: number;
  rarity: string | null;
}

/** Love (1) outranks Like (0); anything else is unassignable (-1). */
export function desireRank(desire: string): number {
  if (desire === "Love") return 1;
  if (desire === "Like") return 0;
  return -1;
}

/**
 * Greedy assignment over backend-ordered matches (Love first, higher pref
 * first): each (vault, item, rarity) stack goes to the highest-benefit NPC
 * that still has weekly gifts remaining and is not excluded. Never exceeds the
 * given remaining counts. Pure: never mutates its inputs.
 */
export function assignGifts<M extends MatchInput>(
  matches: readonly M[],
  remaining: Readonly<Record<string, number>>,
  excluded: ReadonlySet<string>,
): M[] {
  const left = { ...remaining };
  const claimedItems = new Set<string>();
  const out: M[] = [];
  for (const m of matches) {
    if (excluded.has(m.npc_key)) continue;
    if (desireRank(m.desire) < 0) continue;
    if ((left[m.npc_key] ?? 0) <= 0) continue;
    const itemKey = JSON.stringify([
      m.vault_key,
      m.item_name,
      m.rarity ?? "Common",
    ]);
    if (claimedItems.has(itemKey)) continue;
    claimedItems.add(itemKey);
    left[m.npc_key] = (left[m.npc_key] ?? 0) - 1;
    out.push(m);
  }
  return out;
}

/** One vault group's contribution to route planning. */
export interface PickupGroupInput {
  vaultArea: string | null;
  vaultLabel: string;
  items: string[];
}

/** A pickup stop for `plan_trip`. */
export interface PickupStop {
  zone: string;
  purpose: "pickup";
  details: string;
}

/**
 * One pickup stop per vault group with a routable area. Same-area vaults
 * each get their own stop — `trip_router` groups same-zone stops itself, so
 * merging here would drop vaults from the route details.
 */
export function buildPickupStops(
  groups: readonly PickupGroupInput[],
): PickupStop[] {
  const stops: PickupStop[] = [];
  for (const g of groups) {
    if (!g.vaultArea) continue;
    stops.push({
      zone: g.vaultArea,
      purpose: "pickup",
      details: `Pick up ${g.items.join(", ")} from ${g.vaultLabel}`,
    });
  }
  return stops;
}

/** Minimal tracker status shape needed to filter weekly gift targets. */
export interface GiftStatusInput {
  npc: { key: string; name: string };
  giftTracking: boolean;
  giftsThisWeek: number;
  maxGifts: number;
}

/** NPCs that still want gifts this week and aren't manually or view excluded. */
export function selectNeedingGiftStatuses<T extends GiftStatusInput>(
  statuses: readonly T[],
  excluded: ReadonlySet<string>,
  hidden: ReadonlySet<string>,
): T[] {
  return statuses.filter(
    (s) =>
      s.giftTracking &&
      s.giftsThisWeek < s.maxGifts &&
      !excluded.has(s.npc.key) &&
      !hidden.has(s.npc.key),
  );
}

/** Remaining weekly gift slots per NPC key (never negative). */
export function remainingGiftsByNpc(
  statuses: readonly Pick<
    GiftStatusInput,
    "npc" | "maxGifts" | "giftsThisWeek"
  >[],
): Record<string, number> {
  const out: Record<string, number> = {};
  for (const s of statuses) {
    out[s.npc.key] = Math.max(0, s.maxGifts - s.giftsThisWeek);
  }
  return out;
}

/** Minimal assignment shape needed to group the match table by vault. */
export interface GiftAssignmentInput {
  match: { vault_key: string };
  vaultArea: string | null;
  vaultLabel: string;
}

export interface VaultGiftGroupResult<A> {
  vaultKey: string;
  vaultLabel: string;
  vaultArea: string | null;
  assignments: A[];
}

/** Assignments grouped by vault for the match table, sorted by vault label. */
export function groupAssignmentsByVault<A extends GiftAssignmentInput>(
  assignments: readonly A[],
): VaultGiftGroupResult<A>[] {
  const groups = new Map<string, A[]>();
  for (const a of assignments) {
    const list = groups.get(a.match.vault_key) ?? [];
    list.push(a);
    groups.set(a.match.vault_key, list);
  }
  return [...groups.entries()]
    .map(([vaultKey, list]) => ({
      vaultKey,
      vaultLabel: list[0].vaultLabel,
      vaultArea: list[0].vaultArea,
      assignments: list,
    }))
    .sort((a, b) => a.vaultLabel.localeCompare(b.vaultLabel));
}

/** Distinct NPC keys claimed by the given assignments, in first-seen order. */
export function claimedNpcKeys<A extends { match: { npc_key: string } }>(
  assignments: readonly A[],
): string[] {
  return [...new Set(assignments.map((a) => a.match.npc_key))];
}

/** Display names for the assigned recipients, falling back to the raw key. */
export function giftRecipientNames(
  keys: readonly string[],
  statuses: readonly Pick<GiftStatusInput, "npc">[],
): string {
  return keys
    .map((key) => statuses.find((s) => s.npc.key === key)?.npc.name ?? key)
    .join(", ");
}

export interface PlannerRouteStop {
  zone: string;
  purpose: string;
  details: string;
}

/** Final Statehelm turn-in stop appended after the vault pickup stops. */
export function buildTurnInStop(recipients: string): PlannerRouteStop {
  return {
    zone: "AreaStatehelm",
    purpose: "turn_in",
    details: `Deliver gifts to ${recipients}`,
  };
}
