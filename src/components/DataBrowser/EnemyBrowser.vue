<template>
  <PaneLayout
    screen-key="db-enemies"
    :left-pane="{
      title: 'Enemies',
      defaultWidth: 360,
      minWidth: 280,
      maxWidth: 500,
    }"
  >
    <template #left>
      <!-- Status banner if data not ready -->
      <div v-if="store.status !== 'ready'" class="p-4 text-sm">
        <span v-if="store.status === 'loading'" class="text-accent-gold"
          >&#x27F3; Loading game data…</span
        >
        <span v-else-if="store.status === 'error'" class="text-accent-red"
          >&#x2715; {{ store.errorMessage }}</span
        >
      </div>

      <template v-else>
        <div class="flex flex-col gap-2 h-full overflow-hidden">
          <!-- Area filter -->
          <div class="flex gap-2">
            <select v-model="selectedArea" class="input flex-1 cursor-pointer">
              <option value="All">All Areas</option>
              <option v-for="area in availableAreas" :key="area" :value="area">
                {{ area }}
              </option>
            </select>
          </div>

          <!-- Search bar -->
          <div class="flex items-center gap-2 relative">
            <input
              v-model="query"
              class="input flex-1"
              placeholder="Search enemies…"
              autofocus
            />
            <span v-if="loading" class="text-accent-gold text-sm animate-spin"
              >&#x27F3;</span
            >
            <span
              v-else-if="filteredEnemies.length"
              class="text-text-dim text-xs min-w-6 text-right"
              >{{ filteredEnemies.length }}</span
            >
          </div>

          <div
            v-if="enemiesError"
            class="text-accent-red text-xs py-1"
            role="alert"
          >
            {{ enemiesError }}
          </div>

          <div
            v-else-if="!allEnemies.length && !loading"
            class="text-text-dim text-xs italic py-1"
          >
            No enemies loaded
          </div>

          <div
            v-else-if="filteredEnemies.length === 0"
            class="text-text-dim text-xs italic py-1"
          >
            No enemies found
          </div>

          <ul
            v-else
            ref="listRef"
            class="list-none m-0 p-0 overflow-y-auto flex-1 border border-surface-elevated"
          >
            <li
              v-for="(enemy, idx) in filteredEnemies"
              :key="enemy.key"
              class="flex flex-col gap-0.5 px-2 py-1.5 cursor-pointer border-b border-surface-dark text-xs hover:bg-surface-row-hover"
              :class="{
                'bg-surface-card border-l-2 border-l-accent-gold':
                  selected?.key === enemy.key,
                'bg-surface-elevated':
                  selectedIndex === idx && selected?.key !== enemy.key,
              }"
              @click="selectEnemy(enemy)"
            >
              <span class="text-entity-enemy flex-1">{{ enemy.name }}</span>
              <div class="flex gap-2 text-text-dim text-[0.65rem]">
                <span v-if="enemy.area_name">{{ enemy.area_name }}</span>
                <span v-if="enemy.strategy" class="text-text-muted">{{
                  enemy.strategy
                }}</span>
              </div>
            </li>
          </ul>
        </div>
      </template>
    </template>

    <!-- Right panel: enemy detail -->
    <div
      class="h-full overflow-y-auto border-l border-surface-elevated p-4 flex flex-col gap-4"
      :class="{ 'items-center justify-center': !selected }"
    >
      <div v-if="!selected" class="text-border-default italic">
        Select an enemy to inspect
      </div>

      <template v-else>
        <!-- Header -->
        <div class="flex gap-3 items-start">
          <div class="flex-1 min-w-0">
            <div class="text-entity-enemy text-base font-bold mb-1">
              {{ selected.name }}
            </div>
            <div class="text-xs text-text-dim mb-1">
              Key:
              <span class="text-text-secondary font-mono">{{
                selected.key
              }}</span>
            </div>
            <div v-if="selected.area_name" class="text-xs text-text-muted mb-1">
              <AreaInline :reference="selected.area_key!" />
            </div>
            <div
              v-if="selected.comment"
              class="text-xs text-text-secondary italic"
            >
              {{ selected.comment }}
            </div>
          </div>

          <button
            class="bg-transparent border-none cursor-pointer px-1 py-0 text-sm shrink-0 transition-colors"
            :class="
              isFav
                ? 'text-accent-gold'
                : 'text-text-dim hover:text-accent-gold'
            "
            :title="isFav ? 'Remove from favorites' : 'Add to favorites'"
            @click="
              dataBrowserStore.toggleFavorite({
                type: 'enemy',
                reference: selected.key,
                label: selected.name,
              })
            "
          >
            &#x2605;
          </button>
          <button
            class="bg-transparent border-none text-text-dim cursor-pointer px-1 py-0 text-sm shrink-0 hover:text-accent-red"
            @click="clearSelection"
          >
            &#x2715;
          </button>
        </div>

        <!-- Properties (only shown when AI data is available) -->
        <div
          v-if="
            selected.strategy ||
            selected.mobility_type ||
            selected.swimming != null
          "
          class="flex flex-col gap-1.5"
        >
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Properties
          </div>
          <div
            class="grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-1.5"
          >
            <div v-if="selected.strategy" class="text-xs flex gap-2">
              <span class="text-text-muted min-w-24">Strategy:</span>
              <span class="text-text-secondary">{{ selected.strategy }}</span>
            </div>
            <div v-if="selected.mobility_type" class="text-xs flex gap-2">
              <span class="text-text-muted min-w-24">Mobility:</span>
              <span class="text-text-secondary">{{
                selected.mobility_type
              }}</span>
            </div>
            <div v-if="selected.swimming != null" class="text-xs flex gap-2">
              <span class="text-text-muted min-w-24">Swimming:</span>
              <span class="text-text-secondary">{{
                selected.swimming ? "Yes" : "No"
              }}</span>
            </div>
            <div v-if="selected.uncontrolled_pet" class="text-xs flex gap-2">
              <span class="text-text-muted min-w-24">Uncontrolled Pet:</span>
              <span class="text-text-secondary">Yes</span>
            </div>
          </div>
        </div>

        <!-- Abilities -->
        <div
          v-if="selected.ability_names?.length"
          class="flex flex-col gap-1.5"
        >
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Abilities ({{ selected.ability_count }})
          </div>
          <div class="flex flex-wrap gap-1">
            <span
              v-for="ability in selected.ability_names"
              :key="ability"
              class="text-[0.72rem] px-1.5 py-0.5 bg-surface-card border border-surface-elevated text-entity-ability"
            >
              {{ ability }}
            </span>
          </div>
        </div>

        <!-- Kill Stats -->
        <div class="flex flex-col gap-1.5">
          <div
            class="text-[0.65rem] uppercase tracking-widest text-[#e87e7e] border-b border-surface-card pb-0.5"
          >
            Kill Stats
            <span
              v-if="killStats && killStats.total_kills > 0"
              class="text-text-dim font-normal ml-1"
            >
              ({{ killStats.total_kills }} kill{{
                killStats.total_kills !== 1 ? "s" : ""
              }}
              recorded)
            </span>
          </div>
          <div v-if="killStatsLoading" class="text-text-dim text-xs italic">
            Loading kill data...
          </div>
          <div
            v-else-if="killStatsError"
            class="text-accent-red text-xs"
            role="alert"
          >
            {{ killStatsError }}
          </div>
          <div
            v-else-if="!killStats || killStats.total_kills === 0"
            class="text-text-dim text-xs italic"
          >
            No kills recorded yet
          </div>
          <template v-else>
            <!-- Loot table -->
            <div v-if="killStats.loot.length > 0" class="flex flex-col gap-0.5">
              <div
                class="grid grid-cols-[1fr_60px_60px_70px] gap-1 text-[0.6rem] uppercase tracking-wider text-text-muted pb-0.5 px-1"
              >
                <span>Item</span>
                <span class="text-right">Qty</span>
                <span class="text-right">Drops</span>
                <span class="text-right">Rate</span>
              </div>
              <div
                v-for="drop in killStats.loot"
                :key="drop.item_name"
                class="grid grid-cols-[1fr_60px_60px_70px] gap-1 items-center px-1 py-1 text-xs bg-black/20 border border-border-default rounded"
              >
                <ItemInline :reference="drop.item_name" />
                <span class="text-right text-text-secondary font-mono">{{
                  drop.total_quantity
                }}</span>
                <span class="text-right text-text-dim font-mono">{{
                  drop.times_dropped
                }}</span>
                <span
                  class="text-right font-mono font-bold"
                  :class="dropRateColor(drop.drop_rate)"
                >
                  {{ (drop.drop_rate * 100).toFixed(0) }}%
                </span>
              </div>
            </div>
            <div v-else class="text-text-dim text-xs italic">
              No loot recorded (corpses not searched)
            </div>
          </template>
        </div>

        <!-- Harvest Stats (skinning / butchering) -->
        <div class="flex flex-col gap-1.5">
          <div
            class="text-[0.65rem] uppercase tracking-widest text-[#c8a47e] border-b border-surface-card pb-0.5"
          >
            Harvest Stats
            <span
              v-if="harvestStats && harvestStats.total_extracts > 0"
              class="text-text-dim font-normal ml-1"
            >
              ({{ harvestStats.total_extracts }} pull{{
                harvestStats.total_extracts !== 1 ? "s" : ""
              }}
              recorded)
            </span>
          </div>
          <div v-if="harvestStatsLoading" class="text-text-dim text-xs italic">
            Loading harvest data...
          </div>
          <div
            v-else-if="harvestStatsError"
            class="text-accent-red text-xs"
            role="alert"
          >
            {{ harvestStatsError }}
          </div>
          <div
            v-else-if="!harvestStats || harvestStats.harvests.length === 0"
            class="text-text-dim text-xs italic"
          >
            No harvest data yet (corpse not skinned or butchered)
          </div>
          <div v-else class="flex flex-col gap-0.5">
            <div
              class="grid grid-cols-[1fr_80px_45px_45px_55px] gap-1 text-[0.6rem] uppercase tracking-wider text-text-muted pb-0.5 px-1"
            >
              <span>Item</span>
              <span class="text-right">Skill</span>
              <span class="text-right">Qty</span>
              <span class="text-right">Pulls</span>
              <span class="text-right">Rate</span>
            </div>
            <div
              v-for="row in harvestStats.harvests"
              :key="`${row.item_name}-${row.skill}`"
              class="grid grid-cols-[1fr_80px_45px_45px_55px] gap-1 items-center px-1 py-1 text-xs bg-black/20 border border-border-default rounded"
            >
              <ItemInline :reference="row.item_name" />
              <span class="text-right text-[#c8a47e] text-[0.7rem]">{{
                row.skill
              }}</span>
              <span class="text-right text-text-secondary font-mono">{{
                row.total_quantity
              }}</span>
              <span class="text-right text-text-dim font-mono">{{
                row.times
              }}</span>
              <span
                class="text-right font-mono font-bold"
                :class="dropRateColor(row.times / harvestStats.total_extracts)"
                :title="`${row.times} of ${harvestStats.total_extracts} harvest pulls`"
              >
                {{
                  ((row.times / harvestStats.total_extracts) * 100).toFixed(0)
                }}%
              </span>
            </div>
          </div>
        </div>

        <!-- Raw JSON (via settings toggle) -->
        <div
          v-if="settingsStore.settings.showRawJsonInDataBrowser"
          class="flex flex-col gap-1.5"
        >
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Raw JSON
          </div>
          <pre
            class="bg-surface-dark border border-surface-card p-3 text-[0.72rem] text-text-muted overflow-x-auto whitespace-pre m-0 leading-relaxed"
            >{{ JSON.stringify(selected, null, 2) }}</pre>
        </div>
      </template>
    </div>
  </PaneLayout>
</template>

<script setup lang="ts">
import PaneLayout from "../Shared/PaneLayout.vue";
import ItemInline from "../Shared/Item/ItemInline.vue";
import AreaInline from "../Shared/Area/AreaInline.vue";
import { ref, watch, computed } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useGameDataStore } from "../../stores/gameDataStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { useDataBrowserStore } from "../../stores/dataBrowserStore";
import { useKeyboard } from "../../composables/useKeyboard";
import { useLatestRequest } from "../../composables/useLatestRequest";
import { useDataBrowserSearch } from "../../composables/useDataBrowserSearch";
import { combineFields } from "../../utils/SearchParser";
import type { EntityNavigationTarget } from "../../composables/useEntityNavigation";
import type { MonsterEntry } from "../../types/gameData";

const props = defineProps<{
  navTarget?: EntityNavigationTarget | null;
}>();

const store = useGameDataStore();
const settingsStore = useSettingsStore();
const dataBrowserStore = useDataBrowserStore();

const selectedArea = ref<string>("All");
const allEnemies = ref<MonsterEntry[]>([]);
const selected = ref<MonsterEntry | null>(null);
const selectedIndex = ref(0);
const listRef = ref<HTMLElement | null>(null);
const enemiesRequest = useLatestRequest();
const loading = enemiesRequest.loading;
const enemiesError = enemiesRequest.error;

interface EnemyLootDrop {
  item_name: string;
  total_quantity: number;
  times_dropped: number;
  drop_rate: number;
}

interface EnemyKillStats {
  enemy_name: string;
  total_kills: number;
  loot: EnemyLootDrop[];
}

interface EnemyHarvestStat {
  item_name: string;
  skill: string;
  total_quantity: number;
  times: number;
}

interface EnemyHarvestStats {
  corpse_name: string;
  total_extracts: number;
  harvests: EnemyHarvestStat[];
}

const killStats = ref<EnemyKillStats | null>(null);
const killStatsRequest = useLatestRequest();
const killStatsLoading = killStatsRequest.loading;
const killStatsError = killStatsRequest.error;

const harvestStats = ref<EnemyHarvestStats | null>(null);
const harvestStatsRequest = useLatestRequest();
const harvestStatsLoading = harvestStatsRequest.loading;
const harvestStatsError = harvestStatsRequest.error;

const isFav = computed(() =>
  selected.value
    ? dataBrowserStore.isFavorite("enemy", selected.value.key)
    : false,
);

// Load all monsters once
async function loadEnemies() {
  if (allEnemies.value.length > 0) return;
  await enemiesRequest.run(
    async (request) => {
      const entries = await invoke<MonsterEntry[]>("get_all_monsters");
      request.install(allEnemies, entries);
    },
    {
      logLabel: "[enemy-browser] Failed to load enemies:",
      errorPrefix: "Failed to load enemies",
    },
  );
}

// Load on mount when data is ready
watch(
  () => store.status,
  (s) => {
    if (s === "ready") loadEnemies();
  },
  { immediate: true },
);

// Get unique area names for the filter dropdown
const availableAreas = computed(() => {
  const areas = new Set<string>();
  allEnemies.value.forEach((e) => {
    if (e.area_name) areas.add(e.area_name);
  });
  return Array.from(areas).sort();
});

// Pre-filter by area dropdown, then use unified search for text
const areaFiltered = computed(() => {
  if (selectedArea.value === "All") return allEnemies.value;
  return allEnemies.value.filter((e) => e.area_name === selectedArea.value);
});

const { query, filtered: filteredEnemies } = useDataBrowserSearch(
  areaFiltered,
  {
    searchText: (e) =>
      combineFields(
        e.name,
        e.key,
        e.comment,
        e.area_name,
        e.ability_names?.join(" "),
      ),
  },
);

watch(filteredEnemies, () => {
  selectedIndex.value = 0;
});

function selectEnemy(enemy: MonsterEntry) {
  selected.value = enemy;
  dataBrowserStore.addToHistory({
    type: "enemy",
    reference: enemy.key,
    label: enemy.name,
  });
  loadKillStats(enemy);
  loadHarvestStats(enemy);
}

async function loadKillStats(enemy: MonsterEntry) {
  killStats.value = null;
  await killStatsRequest.run(
    async (request) => {
      const stats = await invoke<EnemyKillStats>("get_enemy_kill_stats", {
        enemyName: enemy.name,
        scope: "combined",
      });
      request.install(killStats, stats);
    },
    {
      logLabel: "[enemy-browser] Failed to load kill stats:",
      errorPrefix: "Failed to load kill stats",
    },
  );
}

async function loadHarvestStats(enemy: MonsterEntry) {
  harvestStats.value = null;
  await harvestStatsRequest.run(
    async (request) => {
      const stats = await invoke<EnemyHarvestStats>("get_enemy_harvest_stats", {
        corpseName: enemy.name,
      });
      request.install(harvestStats, stats);
    },
    {
      logLabel: "[enemy-browser] Failed to load harvest stats:",
      errorPrefix: "Failed to load harvest stats",
    },
  );
}

function clearSelection() {
  selected.value = null;
  killStats.value = null;
  harvestStats.value = null;
  killStatsRequest.invalidate();
  harvestStatsRequest.invalidate();
}

function dropRateColor(rate: number): string {
  if (rate >= 0.9) return "text-value-positive";
  if (rate >= 0.5) return "text-value-neutral-warm";
  if (rate >= 0.1) return "text-text-secondary";
  return "text-text-dim";
}

useKeyboard({
  listNavigation: {
    items: filteredEnemies,
    selectedIndex,
    onConfirm: (index: number) => selectEnemy(filteredEnemies.value[index]),
    scrollContainerRef: listRef,
  },
});

// Navigate to a specific enemy when navTarget changes
watch(
  () => props.navTarget,
  (target) => {
    if (!target || target.type !== "enemy") return;
    const key = String(target.id);
    if (selected.value?.key === key) return;

    const match = allEnemies.value.find((e) => e.key === key || e.name === key);
    if (match) {
      query.value = match.name;
      selectEnemy(match);
    }
  },
  { immediate: true },
);
</script>
