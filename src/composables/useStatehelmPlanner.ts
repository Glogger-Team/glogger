import { computed, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useGameStateStore } from "../stores/gameStateStore";
import { useSettingsStore } from "../stores/settingsStore";
import { useStatehelmTracker, MAX_GIFTS_PER_WEEK } from "./useStatehelmTracker";
import { resolveZoneKey } from "./useZoneKeys";
import { loadTravelConfig } from "./useTravelConfig";
import {
  assignGifts,
  buildPickupStops,
  buildTurnInStop,
  claimedNpcKeys,
  giftRecipientNames,
  groupAssignmentsByVault,
  remainingGiftsByNpc,
  selectNeedingGiftStatuses,
  type PlannerRouteStop,
} from "./statehelmPlannerLogic";

/** One vault→NPC gift candidate from the backend matcher. */
export interface StatehelmGiftMatch {
  item_name: string;
  item_type_id: number | null;
  vault_key: string;
  stack_size: number;
  npc_key: string;
  npc_name: string;
  desire: string;
  pref: number;
  match_type: string;
  rarity: string | null;
}

/** A match claimed by the greedy assignment for one NPC. */
export interface GiftAssignment {
  match: StatehelmGiftMatch;
  /** CDN area key of the vault (for routing); null when unknown. */
  vaultArea: string | null;
  /** Human-readable vault label. */
  vaultLabel: string;
}

/** Assignments grouped under one vault for the match table. */
export interface VaultGiftGroup {
  vaultKey: string;
  vaultLabel: string;
  vaultArea: string | null;
  assignments: GiftAssignment[];
}

export interface PlannedRouteStep {
  zone: string;
  action: string;
  details: string;
}

export interface PlannedRoute {
  steps: PlannedRouteStep[];
  total_hops: number;
}

export function useStatehelmPlanner() {
  const gameState = useGameStateStore();
  const settingsStore = useSettingsStore();
  const tracker = useStatehelmTracker();

  const excludedNpcKeys = ref<Set<string>>(new Set());
  /** NPC keys hidden by view-side planner filters (e.g. the planner tab's
   *  favor-tier cutoff). View-managed; behaves like manual exclusions for
   *  the search keys but never renders as an unchecked box. */
  const planningHiddenNpcKeys = ref<Set<string>>(new Set());
  const matches = ref<StatehelmGiftMatch[]>([]);
  /** Minimum item rarity for vault matches; the backend applies a true floor. */
  const rarityFloor = ref("Epic");
  const loading = ref(false);
  const error = ref("");
  const route = ref<PlannedRoute | null>(null);
  const planning = ref(false);
  const routeError = ref("");

  function toggleExcluded(npcKey: string) {
    const next = new Set(excludedNpcKeys.value);
    if (next.has(npcKey)) next.delete(npcKey);
    else next.add(npcKey);
    excludedNpcKeys.value = next;
    // Matches were fetched for a different NPC set — drop the stale plan.
    matches.value = [];
    route.value = null;
  }

  /** NPCs that still want gifts this week and aren't excluded. */
  const needingGifts = computed(() =>
    selectNeedingGiftStatuses(
      tracker.npcStatuses.value,
      excludedNpcKeys.value,
      planningHiddenNpcKeys.value,
    ),
  );

  const remainingByNpc = computed(() =>
    remainingGiftsByNpc(tracker.npcStatuses.value),
  );

  function vaultMeta(vaultKey: string): { area: string | null; label: string } {
    const detail = gameState.storageVaultsByKey[vaultKey];
    if (!detail) return { area: null, label: vaultKey };
    return {
      area: detail.area ?? null,
      label: detail.npc_friendly_name ?? detail.area_name ?? vaultKey,
    };
  }

  /**
   * Greedy assignment over the backend-ordered matches (Love first, higher
   * pref first): each (vault, item) stack goes to the highest-benefit NPC
   * that still has weekly gifts remaining. Never exceeds the remaining
   * weekly counts from the tracker (snapshot baseline + live gift rows).
   */
  const assignments = computed<GiftAssignment[]>(() => {
    const claimed = assignGifts(
      matches.value,
      remainingByNpc.value,
      excludedNpcKeys.value,
    );
    return claimed.map((m) => {
      const meta = vaultMeta(m.vault_key);
      return { match: m, vaultArea: meta.area, vaultLabel: meta.label };
    });
  });

  // P2-1: assignments recompute live from the tracker (weekly gift counts),
  // but the rendered route is a point-in-time plan — drop it the moment the
  // tables change, mirroring TripPlannerWidget's input watchers.
  watch(assignments, () => {
    route.value = null;
  });

  /** Assignments grouped by vault for the match table. */
  const vaultGroups = computed<VaultGiftGroup[]>(() =>
    groupAssignmentsByVault(assignments.value),
  );

  const assignedNpcKeys = computed(() => claimedNpcKeys(assignments.value));

  // Generation guard (shape from useChatRequestGuard): a rapid floor change can
  // start a second load before the first IPC resolves. Only the newest call
  // may write matches, error, or the loading flag.
  let loadGeneration = 0;
  async function loadMatches(): Promise<boolean> {
    const generation = ++loadGeneration;
    const character = settingsStore.settings.activeCharacterName;
    const server = settingsStore.settings.activeServerName;
    const keys = needingGifts.value.map((s) => s.npc.key);
    matches.value = [];
    route.value = null;
    routeError.value = "";
    if (!character || !server || keys.length === 0) {
      if (generation === loadGeneration) loading.value = false;
      return false;
    }
    loading.value = true;
    error.value = "";
    try {
      const rows = await invoke<StatehelmGiftMatch[]>("plan_statehelm_gifts", {
        characterName: character,
        serverName: server,
        npcKeys: keys,
        rarityFloor: rarityFloor.value,
      });
      if (generation !== loadGeneration) return false;
      matches.value = rows;
      return true;
    } catch (e) {
      if (generation !== loadGeneration) return false;
      error.value = String(e);
      return false;
    } finally {
      if (generation === loadGeneration) loading.value = false;
    }
  }

  async function planRoute() {
    route.value = null;
    routeError.value = "";
    if (assignments.value.length === 0) return;
    planning.value = true;
    try {
      const stops: PlannerRouteStop[] = buildPickupStops(
        vaultGroups.value.map((g) => ({
          vaultArea: g.vaultArea,
          vaultLabel: g.vaultLabel,
          items: g.assignments.map((a) => a.match.item_name),
        })),
      );
      const recipients = giftRecipientNames(
        assignedNpcKeys.value,
        tracker.npcStatuses.value,
      );
      stops.push(buildTurnInStop(recipients));

      const areaName = gameState.world.area?.area_name;
      const startZone = resolveZoneKey(areaName) ?? "AreaSerbule";
      const travelConfig = await loadTravelConfig();
      route.value = await invoke<PlannedRoute>("plan_trip", {
        startZone,
        stops,
        travelConfig,
      });
    } catch (e) {
      routeError.value = String(e);
    } finally {
      planning.value = false;
    }
  }

  return {
    excludedNpcKeys,
    planningHiddenNpcKeys,
    toggleExcluded,
    needingGifts,
    remainingByNpc,
    maxGifts: MAX_GIFTS_PER_WEEK,
    matches,
    assignments,
    vaultGroups,
    assignedNpcKeys,
    loading,
    error,
    loadMatches,
    rarityFloor,
    route,
    planning,
    routeError,
    planRoute,
  };
}
