<template>
  <div class="flex flex-col gap-3 p-1 min-w-56">
    <div class="text-xs text-text-primary font-medium">Travel Binds</div>

    <div class="text-[0.6rem] text-text-dim">
      Bind pad locations are auto-detected when you open your Teleportation
      skill info in-game. You can also set them manually here.
    </div>

    <label class="flex items-center gap-2 text-xs text-text-primary">
      <input
        v-model="config.useTpMachine"
        type="checkbox"
        class="accent-accent-gold focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
        @change="save"
      />
      Use TP Machine when routing (shared by all planners)
    </label>
    <!-- Primary Bind -->
    <div>
      <label class="text-[0.6rem] text-text-dim uppercase tracking-wide"
        >Primary Bind</label
      >
      <select
        v-model="config.primaryBind"
        class="w-full px-2 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary"
        @change="save"
      >
        <option :value="null">None</option>
        <option v-for="z in ALL_LOCATIONS" :key="z.name" :value="z.name">
          {{ z.name }}
        </option>
      </select>
    </div>

    <!-- Secondary Bind -->
    <div>
      <label class="text-[0.6rem] text-text-dim uppercase tracking-wide"
        >Secondary Bind</label
      >
      <select
        v-model="config.secondaryBind"
        class="w-full px-2 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary"
        @change="save"
      >
        <option :value="null">None</option>
        <option v-for="z in ALL_LOCATIONS" :key="z.name" :value="z.name">
          {{ z.name }}
        </option>
      </select>
    </div>

    <!-- Home Zone -->
    <div class="border-t border-border-light pt-2">
      <div class="text-xs text-text-primary font-medium mb-1">Home Zone</div>
      <div class="text-[0.6rem] text-text-dim mb-2">
        Set a home zone for this character to use as a default starting point in
        route planning.
      </div>

      <div>
        <label class="text-[0.6rem] text-text-dim uppercase tracking-wide"
          >Home Zone</label
        >
        <select
          v-model="homeZone"
          class="w-full px-2 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary"
          @change="saveHomeZone"
        >
          <option :value="null">None</option>
          <option v-for="z in ZONES" :key="z.key" :value="z.key">
            {{ z.name }}
          </option>
        </select>
      </div>
    </div>

    <div class="border-t border-border-light pt-2">
      <div class="text-xs text-text-primary font-medium mb-1">
        Mushroom Circles
      </div>
      <div class="text-[0.6rem] text-text-dim mb-2">
        Circle attunements can't be auto-detected. Set them manually.
      </div>

      <div>
        <label class="text-[0.6rem] text-text-dim uppercase tracking-wide"
          >Mushroom Circle</label
        >
        <select
          v-model="config.mushroomCircle"
          class="w-full px-2 py-1 rounded bg-surface-elevated border border-border-light text-xs text-text-primary"
          @change="save"
        >
          <option :value="null">None</option>
          <option v-for="z in CIRCLE_LOCATIONS" :key="z.name" :value="z.name">
            {{ z.name }}
          </option>
        </select>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, reactive, computed, onMounted } from "vue";
import { useSettingsStore } from "../../../stores/settingsStore";
import { ZONES } from "../../../composables/useZoneKeys";

const settingsStore = useSettingsStore();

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

// Bind pads can be overworld zones or sub-zones that have no CDN zone key.
const SUB_ZONE_LOCATIONS = [
  "Caves Beneath Gazluk",
  "Caves Under Serbule",
  "Rahu Sewers",
  "Statehelm Undercity",
];
const ALL_LOCATIONS = [
  ...ZONES.map((zone) => ({ name: zone.name })),
  ...SUB_ZONE_LOCATIONS.map((name) => ({ name })),
];

// Mushroom circles exist in every overworld zone except these; Phantom Ilmari
// stays excluded until a circle there is confirmed.
const NO_CIRCLE_ZONE_KEYS = new Set([
  "AreaNewbieIsland",
  "AreaCasino",
  "AreaCave2",
  "AreaPlanes",
  "AreaDesert2",
]);
const CIRCLE_LOCATIONS = ZONES.filter(
  (zone) => !NO_CIRCLE_ZONE_KEYS.has(zone.key),
).map((zone) => ({ name: zone.name }));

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

function save() {
  localStorage.setItem(CONFIG_KEY, JSON.stringify(config));
  window.dispatchEvent(new Event("tripPlannerConfigChanged"));
}

// ── Home Zone (per-character) ───────────────────────────────────────────────

const homeZoneKey = computed(() => {
  const char = settingsStore.settings.activeCharacterName;
  const server = settingsStore.settings.activeServerName;
  if (!char || !server) return null;
  return `tripPlanner.homeZone.${char}.${server}`;
});

const homeZone = ref<string | null>(null);

onMounted(() => {
  if (homeZoneKey.value) {
    homeZone.value = localStorage.getItem(homeZoneKey.value) || null;
  }
});

function saveHomeZone() {
  if (!homeZoneKey.value) return;
  if (homeZone.value) {
    localStorage.setItem(homeZoneKey.value, homeZone.value);
  } else {
    localStorage.removeItem(homeZoneKey.value);
  }
  window.dispatchEvent(new Event("tripPlannerConfigChanged"));
}
</script>
