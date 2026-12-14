<template>
  <div class="flex flex-col gap-2">
    <div v-if="snapshotIdentityMismatch" class="text-accent-red text-xs">
      Snapshot {{ characterStore.selectedSnapshot?.character_name }} on
      {{ characterStore.selectedSnapshot?.server_name }} differs from active
      {{
        settingsStore.settings.activeCharacterName ?? "no active character"
      }}
      on {{ settingsStore.settings.activeServerName ?? "no server" }}. Select
      the matching snapshot in Character, or switch the active character in
      Settings.
    </div>
    <div class="flex items-center gap-1">
      <span class="text-xs text-text-secondary shrink-0">From</span>
      <select
        v-model="startZone"
        aria-label="Turn-in start zone"
        class="flex-1 min-w-0 px-2 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
      >
        <option v-for="z in ZONES" :key="z.key" :value="z.key">
          {{ z.name }}
        </option>
        <option
          v-if="startZone && !ZONES.some((z) => z.key === startZone)"
          :value="startZone"
        >
          {{ zoneName(startZone) || startZone }}
        </option>
      </select>
      <button
        class="px-2 py-1 rounded text-xs bg-surface-elevated border border-border-light text-text-secondary hover:text-text-primary cursor-pointer shrink-0 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
        title="Use current zone"
        @click="useCurrentZone"
      >
        Current
      </button>
    </div>

    <div class="flex items-center gap-1">
      <span class="text-xs text-text-secondary shrink-0">Turn in</span>
      <select
        v-model="includeProduction"
        aria-label="Turn-in mode"
        class="px-1 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
      >
        <option :value="false">Ready</option>
        <option :value="true">May craft</option>
      </select>
      <button
        v-for="s in scopes"
        :key="s.key"
        class="px-1.5 py-1 rounded text-xs border cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
        :class="
          turnInScope === s.key
            ? 'bg-accent-gold/20 border-accent-gold/50 text-accent-gold'
            : 'bg-surface-elevated border-border-light text-text-secondary hover:text-text-primary'
        "
        :aria-pressed="turnInScope === s.key"
        :title="s.title"
        @click="turnInScope = s.key"
      >
        {{ s.label }}
      </button>
    </div>
    <div v-if="includeProduction" class="text-[0.6rem] text-text-dim">
      May craft plans any routable item; craft/gather stops are added at plan
      time. The recipe/skill/ingredient check is display-only and does not prove
      multi-step production.
    </div>

    <button
      class="w-full px-2 py-1.5 rounded text-xs font-medium bg-surface-elevated border border-border-light text-text-secondary hover:text-text-primary cursor-pointer transition-colors disabled:opacity-40 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
      :disabled="!startZone || planning || snapshotIdentityMismatch"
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
import {
  ZONES,
  zoneName,
  resolveZoneKey,
} from "../../../composables/useZoneKeys";
import { loadTravelConfig } from "../../../composables/useTravelConfig";
import {
  loadTurnInCandidates,
  keysForMode,
  planTurnInBatch,
} from "../../../composables/useTurnInBatch";
import { useSettingsStore } from "../../../stores/settingsStore";
import RouteStepsPanel from "../../Shared/RouteStepsPanel.vue";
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

type TurnInScope = "quests" | "orders" | "both";

const scopes: { key: TurnInScope; label: string; title: string }[] = [
  {
    key: "quests",
    label: "Quests",
    title: "Plan ordinary quest turn-ins only",
  },
  { key: "orders", label: "Orders", title: "Plan work-order turn-ins only" },
  {
    key: "both",
    label: "Both",
    title: "Plan ordinary quests and work orders together",
  },
];

const startZone = ref(ZONES[1].key);
const includeProduction = ref(false);
const turnInScope = ref<TurnInScope>("both");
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
    startZone,
    includeProduction,
    turnInScope,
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
  () => scopes.find((s) => s.key === turnInScope.value)?.label ?? "Both",
);

function useCurrentZone() {
  const areaName = gameState.world.area?.area_name;
  if (!areaName) return;
  const key = resolveZoneKey(areaName);
  if (key) startZone.value = key;
}

onMounted(useCurrentZone);

async function planTurnIns() {
  if (!startZone.value || snapshotIdentityMismatch.value) return;
  const seq = ++planSeq;
  const mode = includeProduction.value;
  const zone = startZone.value;
  planning.value = true;
  error.value = "";
  craftableError.value = "";
  route.value = null;
  try {
    const scope = turnInScope.value;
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
    const wanted = keysForMode(
      selection.candidates,
      mode ? "craftable" : "ready",
    );
    if (wanted.length === 0) {
      if (seq === planSeq) {
        error.value = mode
          ? `No routable ${scopeName} to plan.`
          : `No ${scopeName} are turn-in-ready.`;
      }
      return;
    }
    const planned = await planTurnInBatch({
      wantedKeys: wanted,
      workOrders: orders,
      ownedStock: gameState.ownedItemStock,
      startZone: zone,
      travelConfig: await loadTravelConfig(),
      includeProduction: mode,
    });
    if (seq === planSeq) route.value = planned;
  } catch (e) {
    if (seq === planSeq) error.value = String(e);
  } finally {
    if (seq === planSeq) planning.value = false;
  }
}
</script>
