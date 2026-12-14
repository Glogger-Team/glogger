<template>
  <div class="flex flex-col gap-2">
    <div v-if="snapshotIdentityMismatch" class="text-accent-red text-xs">
      Snapshot {{ characterStore.selectedSnapshot?.character_name }} on
      {{ characterStore.selectedSnapshot?.server_name }} differs from active
      {{ settingsStore.settings.activeCharacterName ?? "no active character" }}
      on {{ settingsStore.settings.activeServerName ?? "no server" }}. Select
      the matching snapshot in Character, or switch the active character in
      Settings.
    </div>
    <TurnInPlannerControls
      :start-zone="plannerPrefs.startZone"
      :mode="turnInMode"
      :exclude-gather="plannerPrefs.excludeGather"
      :scope="plannerPrefs.scope"
      @update:start-zone="updatePlannerPrefs({ startZone: $event })"
      @update:mode="updatePlannerPrefs({ mode: $event })"
      @update:exclude-gather="updatePlannerPrefs({ excludeGather: $event })"
      @update:scope="updatePlannerPrefs({ scope: $event })"
    />

    <button
      class="w-full px-2 py-1.5 rounded text-xs font-medium bg-surface-elevated border border-border-light text-text-secondary hover:text-text-primary cursor-pointer transition-colors disabled:opacity-40 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
      :disabled="planning || snapshotIdentityMismatch"
      @click="planTurnIns"
    >
      {{ planning ? "Planning..." : `Plan ${scopeLabel} turn-ins` }}
    </button>
    <div v-if="error" class="text-accent-red text-xs">{{ error }}</div>
    <div v-if="craftableError" class="text-accent-red text-xs">
      Craftability hint unavailable: {{ craftableError }}
    </div>

    <RouteStepsPanel
      v-if="route"
      :route="route"
      class="flex flex-col gap-0.5 overflow-y-auto max-h-64 pr-1"
    />
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onUnmounted } from "vue";
import { useGameStateStore } from "../../../stores/gameStateStore";
import { useGameDataStore } from "../../../stores/gameDataStore";
import { useCharacterStore } from "../../../stores/characterStore";
import { useCraftingStore } from "../../../stores/craftingStore";
import { resolveZoneKey } from "../../../composables/useZoneKeys";
import { loadTravelConfig } from "../../../composables/useTravelConfig";
import {
  loadTurnInCandidates,
  keysForMode,
  planTurnInBatch,
} from "../../../composables/useTurnInBatch";
import type { TurnInMode } from "../../../composables/useTurnInBatch";
import { useTurnInPlannerPrefs } from "../../../composables/useTurnInPlannerPrefs";
import { useSettingsStore } from "../../../stores/settingsStore";
import RouteStepsPanel from "../../Shared/RouteStepsPanel.vue";
import TurnInPlannerControls from "../../Shared/TurnInPlannerControls.vue";
import type { PlannedRoute } from "../../../types/tripRouter.specta";

const gameState = useGameStateStore();
const gameData = useGameDataStore();
const characterStore = useCharacterStore();
const craftingStore = useCraftingStore();
const settingsStore = useSettingsStore();
const snapshotIdentityMismatch = computed(() => {
  const snapshot = characterStore.selectedSnapshot;
  if (!snapshot) return false;
  return (
    snapshot.character_name !== settingsStore.settings.activeCharacterName ||
    snapshot.server_name !== settingsStore.settings.activeServerName
  );
});

const { prefs: plannerPrefs, update: updatePlannerPrefs } =
  useTurnInPlannerPrefs();
const turnInMode = computed<TurnInMode>(() => plannerPrefs.value.mode);
const planning = ref(false);
const error = ref("");
const craftableError = ref("");
const route = ref<PlannedRoute | null>(null);
let planSeq = 0;
const skillLevelsForRouter = computed(() => {
  const levels: Record<string, number> = {};
  for (const [name, skill] of Object.entries(gameState.skillsByName))
    levels[name] = skill.level;
  return levels;
});
watch(
  [
    () => plannerPrefs.value.startZone,
    () => plannerPrefs.value.mode,
    () => plannerPrefs.value.scope,
    () => plannerPrefs.value.excludeGather,
    snapshotIdentityMismatch,
    () => characterStore.selectedSnapshot?.id,
    () => skillLevelsForRouter.value,
    () => gameState.ownedItemStock,
    () => gameData.allQuestsCache.length,
  ],
  () => {
    planSeq++;
    route.value = null;
    error.value = "";
    craftableError.value = "";
    planning.value = false;
  },
);
function onTravelConfigChanged() {
  planSeq++;
  route.value = null;
  error.value = "";
  craftableError.value = "";
  planning.value = false;
}
onMounted(() =>
  window.addEventListener("tripPlannerConfigChanged", onTravelConfigChanged),
);
onUnmounted(() =>
  window.removeEventListener("tripPlannerConfigChanged", onTravelConfigChanged),
);

const scopeLabel = computed(
  () =>
    ({ quests: "Quests", orders: "Work orders", both: "Both" })[
      plannerPrefs.value.scope
    ],
);

function currentStartZone(): string {
  const areaName = gameState.world.area?.area_name;
  return (
    plannerPrefs.value.startZone ||
    (areaName && resolveZoneKey(areaName)) ||
    "AreaSerbule"
  );
}

async function planTurnIns() {
  if (snapshotIdentityMismatch.value) return;
  const seq = ++planSeq;
  const mode = turnInMode.value;
  const zone = currentStartZone();
  planning.value = true;
  error.value = "";
  craftableError.value = "";
  route.value = null;
  try {
    const scope = plannerPrefs.value.scope;
    const allQuests = characterStore.activeQuests
      .filter((q) => q.category === "active")
      .map((q) => q.quest_key);
    const allOrders = (await craftingStore.getWorkOrders())
      .filter((o) => o.is_active)
      .map((o) => ({ questKey: o.quest_key, quantity: o.quantity }));
    const quests = scope === "orders" ? [] : allQuests;
    const orders = scope === "quests" ? [] : allOrders;
    const scopeName =
      scope === "quests"
        ? "quests"
        : scope === "orders"
          ? "work orders"
          : "quests or work orders";
    const selection = await loadTurnInCandidates({
      questKeys: quests,
      workOrders: orders,
      ownedStock: gameState.ownedItemStock,
      skills: skillLevelsForRouter.value,
      displayName: (key) =>
        gameData.allQuestsCache.find((q) => q.internal_name === key)?.raw
          ?.Name ?? key,
    });
    if (seq === planSeq) craftableError.value = selection.craftableError ?? "";
    const wanted = keysForMode(selection.candidates, mode);
    if (wanted.length === 0) {
      if (seq === planSeq) {
        error.value =
          mode === "ready"
            ? `No ${scopeName} are turn-in-ready.`
            : `No routable ${scopeName} to plan.`;
      }
      return;
    }
    const planned = await planTurnInBatch({
      wantedKeys: wanted,
      workOrders: orders,
      ownedStock: gameState.ownedItemStock,
      startZone: zone,
      travelConfig: await loadTravelConfig(),
      includeProduction: mode !== "ready",
      includeGather: !plannerPrefs.value.excludeGather,
    });
    if (seq === planSeq) route.value = planned;
  } catch (e) {
    if (seq === planSeq) error.value = String(e);
  } finally {
    if (seq === planSeq) planning.value = false;
  }
}
</script>
