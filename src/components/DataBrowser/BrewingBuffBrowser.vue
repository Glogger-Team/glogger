<template>
  <PaneLayout
    screen-key="db-brewing-buffs"
    :left-pane="{
      title: 'Brewing Buffs',
      defaultWidth: 360,
      minWidth: 280,
      maxWidth: 500,
    }"
  >
    <template #left>
      <!-- Status banner if data not ready -->
      <div v-if="store.status !== 'ready'" class="p-4 text-sm">
        <span v-if="store.status === 'loading'" class="text-accent-gold"
          >⟳ Loading game data…</span
        >
        <span v-else-if="store.status === 'error'" class="text-accent-red"
          >✕ {{ store.errorMessage }}</span
        >
      </div>

      <template v-else>
        <div class="flex flex-col gap-2 h-full overflow-hidden">
          <div class="flex items-center gap-2 relative">
            <input
              v-model="query"
              class="input flex-1"
              placeholder="Search brewing buffs…"
              autofocus
            />
            <span v-if="loading" class="text-accent-gold text-sm animate-spin"
              >⟳</span
            >
            <span
              v-else-if="filteredResults.length"
              class="text-text-dim text-xs min-w-6 text-right"
              >{{ filteredResults.length }}</span
            >
          </div>

          <!-- Skill filter -->
          <select v-model="skillFilter" class="input text-xs">
            <option value="">All Skills</option>
            <option
              v-for="skill in availableSkills"
              :key="skill"
              :value="skill"
            >
              {{ skill }}
            </option>
          </select>

          <div
            v-if="loadError"
            class="text-accent-red text-xs py-1"
            role="alert"
          >
            {{ loadError }}
          </div>

          <ul
            ref="listRef"
            class="list-none m-0 p-0 overflow-y-auto flex-1 border border-surface-elevated"
          >
            <li
              v-for="(entry, idx) in filteredResults"
              :key="entry.key"
              class="flex flex-col px-2 py-1 cursor-pointer border-b border-surface-dark text-xs hover:bg-surface-row-hover"
              :class="{
                'bg-surface-card border-l-2 border-l-accent-gold':
                  selected?.key === entry.key,
                'bg-surface-elevated':
                  selectedIndex === idx && selected?.key !== entry.key,
              }"
              @click="selectEntry(entry)"
            >
              <div class="flex items-baseline gap-2">
                <span
                  class="text-text-primary/75 flex-1 overflow-hidden text-ellipsis whitespace-nowrap"
                  >{{ entry.internal_name || entry.key }}</span
                >
                <span
                  v-if="entry.skill"
                  class="text-text-muted text-[0.65rem] shrink-0"
                  >{{ entry.skill }}</span
                >
              </div>
              <div
                v-if="entry.prefix || entry.suffix"
                class="text-text-dim text-[0.65rem]"
              >
                <span v-if="entry.prefix">{{ entry.prefix }}</span>
                <span v-if="entry.prefix && entry.suffix"> · </span>
                <span v-if="entry.suffix">{{ entry.suffix }}</span>
              </div>
            </li>
          </ul>

          <div
            class="shrink-0 text-xs text-text-muted px-1 py-1 border-t border-surface-card"
          >
            {{ filteredResults.length }} of {{ entries.length }} buffs
          </div>
        </div>
      </template>
    </template>

    <!-- Right panel: detail -->
    <div
      class="h-full overflow-y-auto border-l border-surface-elevated p-4 flex flex-col gap-4"
      :class="{ 'items-center justify-center': !selected }"
    >
      <div v-if="!selected" class="text-border-default italic">
        Select a brewing buff to inspect
      </div>

      <template v-else>
        <!-- Header -->
        <div class="flex gap-3 items-start">
          <div class="flex-1 min-w-0">
            <div class="text-accent-gold text-base font-bold mb-1">
              {{ selected.internal_name || selected.key }}
            </div>
            <div class="text-xs text-text-dim mb-1">
              Key:
              <span class="text-text-secondary font-mono">{{
                selected.key
              }}</span>
              <template v-if="selected.skill">
                · Skill: <SkillInline :reference="selected.skill" />
              </template>
              <template v-if="selected.tier_count">
                · Tiers:
                <span class="text-text-secondary">{{
                  selected.tier_count
                }}</span>
              </template>
            </div>
          </div>

          <div class="flex gap-1 shrink-0">
            <button
              class="bg-transparent border-none cursor-pointer px-1 py-0 text-sm transition-colors"
              :class="
                isFav
                  ? 'text-accent-gold'
                  : 'text-text-dim hover:text-accent-gold'
              "
              :title="isFav ? 'Remove from favorites' : 'Add to favorites'"
              @click="
                dataBrowserStore.toggleFavorite({
                  type: 'brewing-buff',
                  reference: selected.key,
                  label: selected.internal_name || selected.key,
                })
              "
            >
              &#x2605;
            </button>
            <button
              class="bg-transparent border-none text-text-dim cursor-pointer px-1 py-0 text-sm hover:text-accent-red"
              @click="clearSelection"
            >
              ✕
            </button>
          </div>
        </div>

        <!-- Prefix / Suffix -->
        <div
          v-if="selected.prefix || selected.suffix"
          class="flex flex-col gap-1.5"
        >
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Naming
          </div>
          <div
            class="grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-1.5"
          >
            <div v-if="selected.prefix" class="text-xs flex gap-2">
              <span class="text-text-muted min-w-16">Prefix:</span>
              <span class="text-text-secondary">{{ selected.prefix }}</span>
            </div>
            <div v-if="selected.suffix" class="text-xs flex gap-2">
              <span class="text-text-muted min-w-16">Suffix:</span>
              <span class="text-text-secondary">{{ selected.suffix }}</span>
            </div>
          </div>
        </div>

        <!-- Tiers -->
        <div v-if="tierRows.length" class="flex flex-col gap-1.5">
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Tiers ({{ tierRows.length }})
            <span v-if="resolutionLoading" class="text-accent-gold">⟳</span>
          </div>
          <div
            v-if="resolutionError"
            class="text-accent-red text-xs"
            role="alert"
          >
            {{ resolutionError }}
          </div>
          <div class="flex flex-col gap-2">
            <div
              v-for="row in tierRows"
              :key="row.tierKey"
              class="bg-surface-dark border border-surface-card p-2 text-xs"
            >
              <div class="flex items-baseline gap-3 mb-1">
                <span class="text-text-dim font-mono text-[0.65rem]">{{
                  row.tierKey
                }}</span>
                <span v-if="row.tier.min_level != null" class="text-text-muted">
                  Lv {{ row.tier.min_level }}–{{ row.tier.max_level }}
                </span>
                <span
                  v-if="row.tier.min_rarity"
                  class="text-entity-item text-[0.65rem]"
                  >{{ row.tier.min_rarity }}</span
                >
                <span
                  v-if="row.tier.skill_level_prereq"
                  class="text-text-muted text-[0.65rem]"
                >
                  Prereq: {{ row.tier.skill_level_prereq }}
                </span>
              </div>
              <div v-if="row.effects.length" class="flex flex-col gap-0.5 pl-2">
                <span
                  v-for="(effect, i) in row.effects"
                  :key="i"
                  class="text-text-secondary font-mono text-[0.72rem]"
                >
                  {{ effect }}
                </span>
              </div>
            </div>
          </div>
        </div>

        <!-- Raw JSON -->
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
            >{{ JSON.stringify(selected.raw_json, null, 2) }}</pre>
        </div>
      </template>
    </div>
  </PaneLayout>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import PaneLayout from "../Shared/PaneLayout.vue";
import SkillInline from "../Shared/Skill/SkillInline.vue";
import { useGameDataStore } from "../../stores/gameDataStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { useDataBrowserStore } from "../../stores/dataBrowserStore";
import { useKeyboard } from "../../composables/useKeyboard";
import { useLatestRequest } from "../../composables/useLatestRequest";
import type { TsysBrowserEntry } from "../../types/gameData";
import type { TsysPowerInfo } from "../../types/gameData/brewing";

const store = useGameDataStore();
const settingsStore = useSettingsStore();
const dataBrowserStore = useDataBrowserStore();

const entries = ref<TsysBrowserEntry[]>([]);
const query = ref("");
const skillFilter = ref("");
const selected = ref<TsysBrowserEntry | null>(null);
const selectedIndex = ref(0);
const listRef = ref<HTMLElement | null>(null);
const loading = ref(false);
const loadError = ref<string | null>(null);
const resolvedTiers = ref<Record<string, TsysPowerInfo>>({});
const resolution = useLatestRequest();
// Template only unwraps top-level refs; alias so v-if sees the value, not the ref.
const resolutionLoading = resolution.loading;
const resolutionError = resolution.error;

const availableSkills = computed(() => {
  const skills = new Set<string>();
  for (const entry of entries.value) {
    if (entry.skill) skills.add(entry.skill);
  }
  return [...skills].sort();
});

const filteredResults = computed(() => {
  const q = query.value.trim().toLowerCase();
  return entries.value.filter((entry) => {
    if (skillFilter.value && entry.skill !== skillFilter.value) return false;
    if (!q) return true;
    return [entry.internal_name, entry.prefix, entry.suffix, entry.skill].some(
      (value) => value?.toLowerCase().includes(q),
    );
  });
});

const tierRows = computed(() => {
  const entry = selected.value;
  if (!entry) return [];
  return Object.entries(entry.tiers)
    .map(([tierKey, tier]) => ({
      tierKey,
      tierNum: parseInt(tierKey.replace("id_", "")),
      tier,
    }))
    .sort((a, b) => a.tierNum - b.tierNum)
    .map(({ tierKey, tierNum, tier }) => ({
      tierKey,
      tier,
      effects:
        resolvedTiers.value[`${entry.internal_name}:${tierNum}`]
          ?.tier_effects ?? tier.effect_descs,
    }));
});

const isFav = computed(() =>
  selected.value
    ? dataBrowserStore.isFavorite("brewing-buff", selected.value.key)
    : false,
);

onMounted(async () => {
  if (store.status === "ready") await loadAll();
});

watch(
  () => store.status,
  async (val) => {
    if (val === "ready" && entries.value.length === 0) await loadAll();
  },
);

watch(filteredResults, () => {
  selectedIndex.value = 0;
});

async function loadAll() {
  if (loading.value) return;
  loading.value = true;
  loadError.value = null;
  try {
    entries.value = await store.getBrewingBuffs();
  } catch (e) {
    loadError.value = `Failed to load brewing buffs: ${e}`;
    console.error(loadError.value);
  } finally {
    loading.value = false;
  }
}

function selectEntry(entry: TsysBrowserEntry) {
  selected.value = entry;
  resolvedTiers.value = {};
  dataBrowserStore.addToHistory({
    type: "brewing-buff",
    reference: entry.key,
    label: entry.internal_name || entry.key,
  });

  const name = entry.internal_name;
  if (!name) return;
  const pairs: [string, number][] = Object.keys(entry.tiers).map((tierKey) => [
    name,
    parseInt(tierKey.replace("id_", "")),
  ]);
  void resolution.run(
    async (request) => {
      const info = await invoke<Record<string, TsysPowerInfo>>(
        "get_tsys_power_info_batch",
        { powers: pairs },
      );
      request.install(resolvedTiers, info);
    },
    {
      logLabel: "Brewing buff tier resolve failed:",
      errorPrefix: "Failed to load tier effects",
    },
  );
}

function clearSelection() {
  selected.value = null;
  resolvedTiers.value = {};
  resolution.invalidate();
}

useKeyboard({
  listNavigation: {
    items: filteredResults,
    selectedIndex,
    onConfirm: (index: number) => {
      if (filteredResults.value[index])
        selectEntry(filteredResults.value[index]);
    },
    scrollContainerRef: listRef,
  },
});
</script>
