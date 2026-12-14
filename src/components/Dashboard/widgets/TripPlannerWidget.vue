<template>
  <div class="flex flex-col gap-2">
    <!-- Zone selection row -->
    <div class="flex items-center gap-2">
      <div class="flex-1">
        <label class="text-[0.6rem] text-text-dim uppercase tracking-wide"
          >From</label
        >
        <div class="flex items-center gap-1">
          <select
            v-model="startZone"
            class="flex-1 px-2 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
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
            class="px-1.5 py-1 rounded text-[0.6rem] bg-surface-elevated border border-border-light text-text-muted hover:text-text-primary shrink-0 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
            title="Use current zone"
            @click="useCurrentZone"
          >
            Current
          </button>
          <button
            v-if="homeZone"
            class="px-1.5 py-1 rounded text-[0.6rem] bg-surface-elevated border border-border-light text-text-muted hover:text-text-primary shrink-0 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
            title="Use home zone"
            @click="useHomeZone"
          >
            Home
          </button>
        </div>
      </div>

      <span class="text-text-muted text-xs mt-3.5">&rarr;</span>

      <div class="flex-1 min-w-0">
        <label class="text-[0.6rem] text-text-dim uppercase tracking-wide"
          >To</label
        >
        <div class="flex items-center gap-1">
          <select
            v-model="endZone"
            class="flex-1 min-w-0 px-2 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          >
            <option v-for="z in ZONES" :key="z.key" :value="z.key">
              {{ z.name }}
            </option>
          </select>
          <button
            class="px-2 py-1 rounded text-xs bg-accent-gold/15 border border-accent-gold/30 text-accent-gold hover:bg-accent-gold/25 cursor-pointer transition-colors disabled:opacity-40 shrink-0 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
            title="Plan a point-to-point travel route to this zone"
            :disabled="
              !startZone || !endZone || startZone === endZone || planning
            "
            @click="planRoute"
          >
            Route
          </button>
        </div>
      </div>
    </div>

    <!-- Travel options -->
    <div class="flex items-center gap-3 text-[0.6rem] text-text-dim">
      <label class="flex items-center gap-1 cursor-pointer">
        <input
          v-model="useTeleports"
          type="checkbox"
          class="accent-accent-gold"
        />
        Use teleports
      </label>
      <label v-if="useTeleports" class="flex items-center gap-1 cursor-pointer">
        <input
          v-model="useTpMachine"
          type="checkbox"
          class="accent-accent-gold"
        />
        TP Machine
      </label>
    </div>

    <details v-if="useTeleports" class="text-[0.6rem] text-text-dim">
      <summary class="cursor-pointer">Travel binds</summary>
      <div class="flex flex-wrap gap-x-3 gap-y-0.5 mt-0.5">
        <span v-if="config.primaryBind"
          >Bind 1:
          <span class="text-text-secondary">{{
            config.primaryBind
          }}</span></span
        >
        <span v-if="config.secondaryBind"
          >Bind 2:
          <span class="text-text-secondary">{{
            config.secondaryBind
          }}</span></span
        >
        <span v-if="config.mushroomCircle"
          >Circle:
          <span class="text-text-secondary">{{
            config.mushroomCircle
          }}</span></span
        >
        <span
          v-if="
            !config.primaryBind &&
            !config.secondaryBind &&
            !config.mushroomCircle
          "
          class="italic"
        >
          No binds configured — use settings gear
        </span>
      </div>
    </details>

    <!-- Route display -->
    <RouteStepsPanel
      v-if="route"
      :route="route"
      class="flex flex-col gap-0.5 overflow-y-auto max-h-64 pr-1"
    />

    <div v-if="error" class="text-accent-red text-xs">{{ error }}</div>
  </div>
</template>

<script setup lang="ts">
import { ref, reactive, computed, watch, onMounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useGameStateStore } from "../../../stores/gameStateStore";
import { useSettingsStore } from "../../../stores/settingsStore";
import {
  ZONES,
  zoneName,
  resolveZoneKey,
} from "../../../composables/useZoneKeys";
import { loadTravelConfig } from "../../../composables/useTravelConfig";
import RouteStepsPanel from "../../Shared/RouteStepsPanel.vue";

const gameState = useGameStateStore();
const settingsStore = useSettingsStore();
// ── State ───────────────────────────────────────────────────────────────────

const startZone = ref(ZONES[1].key); // default: Serbule
const endZone = ref(ZONES[8].key); // default: Rahu
const useTeleports = ref(false);
const planning = ref(false);
const error = ref("");

interface PlannedRoute {
  steps: { zone: string; action: string; details: string }[];
  total_hops: number;
}
const route = ref<PlannedRoute | null>(null);
let routeSeq = 0;
function clearRoute() {
  routeSeq++;
  route.value = null;
  error.value = "";
  planning.value = false;
}

// ── Home Zone (per-character) ──────────────────────────────────────────────

const homeZoneKey = computed(() => {
  const char = settingsStore.settings.activeCharacterName;
  const server = settingsStore.settings.activeServerName;
  if (!char || !server) return null;
  return `tripPlanner.homeZone.${char}.${server}`;
});

const homeZone = ref<string | null>(null);

function loadHomeZone() {
  if (homeZoneKey.value) {
    homeZone.value = localStorage.getItem(homeZoneKey.value) || null;
  } else {
    homeZone.value = null;
  }
}

function useHomeZone() {
  if (homeZone.value) {
    startZone.value = homeZone.value;
  }
}

// ── Config (persisted to localStorage, editable via config panel) ───────────

const CONFIG_KEY = "tripPlannerWidget.config";

interface TripPlannerConfig {
  primaryBind: string | null;
  secondaryBind: string | null;
  mushroomCircle: string | null;
  useTpMachine: boolean;
}

const defaultConfig: TripPlannerConfig = {
  primaryBind: null,
  secondaryBind: null,
  mushroomCircle: null,
  useTpMachine: false,
};

function loadConfig(): TripPlannerConfig {
  try {
    const raw = localStorage.getItem(CONFIG_KEY);
    if (raw) return { ...defaultConfig, ...JSON.parse(raw) };
  } catch {
    /* ignore */
  }
  return { ...defaultConfig };
}

const config = reactive<TripPlannerConfig>(loadConfig());
const useTpMachine = computed({
  get: () => config.useTpMachine,
  set: (value: boolean) => {
    config.useTpMachine = value;
    localStorage.setItem(CONFIG_KEY, JSON.stringify(config));
    window.dispatchEvent(new Event("tripPlannerConfigChanged"));
  },
});

// Listen for config changes from config panel
function onConfigChanged() {
  Object.assign(config, loadConfig());
  loadHomeZone();
  clearRoute();
}
onMounted(() => {
  window.addEventListener("tripPlannerConfigChanged", onConfigChanged);
  loadBindsFromDb();
  loadHomeZone();
});

// ── Load binds from database (auto-parsed from game) ────────────────────────

async function loadBindsFromDb() {
  const character = settingsStore.settings.activeCharacterName;
  const server = settingsStore.settings.activeServerName;
  if (!character || !server) return;

  try {
    interface TeleportBindsResponse {
      primary_bind: string | null;
      secondary_bind: string | null;
      mushroom_circle_1: string | null;
      mushroom_circle_2: string | null;
      last_updated: string | null;
    }
    const binds = await invoke<TeleportBindsResponse>(
      "get_teleportation_binds",
      { character, server },
    );
    // Only overwrite if we got data from the DB and local config is empty
    let changed = false;
    if (binds.primary_bind && !config.primaryBind) {
      config.primaryBind = binds.primary_bind;
      changed = true;
    }
    if (binds.secondary_bind && !config.secondaryBind) {
      config.secondaryBind = binds.secondary_bind;
      changed = true;
    }
    if (binds.mushroom_circle_1 && !config.mushroomCircle) {
      config.mushroomCircle = binds.mushroom_circle_1;
      changed = true;
    }
    if (changed) {
      localStorage.setItem(CONFIG_KEY, JSON.stringify(config));
    }
  } catch {
    // DB not ready yet, that's fine
  }
}

// ── Actions ─────────────────────────────────────────────────────────────────

function useCurrentZone() {
  const areaName = gameState.world.area?.area_name;
  if (!areaName) return;
  const key = resolveZoneKey(areaName);
  if (key) {
    startZone.value = key;
  }
}

async function buildTravelConfig() {
  const base = await loadTravelConfig();
  return {
    ...base,
    primaryBind: useTeleports.value ? base.primaryBind : null,
    secondaryBind: useTeleports.value ? base.secondaryBind : null,
    mushroomCircle1: useTeleports.value ? base.mushroomCircle1 : null,
    mushroomCircle2: null,
    useTpMachine: useTpMachine.value,
  };
}

async function planRoute() {
  if (!startZone.value || !endZone.value) return;
  const seq = ++routeSeq;
  planning.value = true;
  error.value = "";
  route.value = null;

  try {
    const planned = await invoke<PlannedRoute>("plan_trip", {
      startZone: startZone.value,
      stops: [
        {
          zone: endZone.value,
          purpose: "pickup",
          details: `Arrive at ${zoneName(endZone.value)}`,
        },
      ],
      travelConfig: await buildTravelConfig(),
    });
    if (seq === routeSeq) route.value = planned;
  } catch (e) {
    if (seq === routeSeq) error.value = String(e);
  } finally {
    if (seq === routeSeq) planning.value = false;
  }
}

// Clear route when zones change
watch([startZone, endZone, useTeleports, useTpMachine], clearRoute);
</script>
