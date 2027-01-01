<template>
  <div class="flex flex-col gap-4 h-full min-h-0 overflow-y-auto">
    <div class="text-[11px] text-text-dim italic">
      Item quantities over time — Storage report imports, live periodic
      snapshots, and historical report backfill. Backpack and storage are
      stacked totals by item name.
    </div>

    <div class="flex items-center gap-3 flex-wrap">
      <SearchableSelect
        v-model="selectedItem"
        :options="itemOptions"
        all-label="Choose an item..."
      />
      <button
        type="button"
        class="px-3 py-1.5 text-xs rounded border border-border-default bg-surface-elevated text-text-secondary cursor-pointer hover:text-text-primary disabled:opacity-40"
        :disabled="backfilling || !identity"
        @click="backfillFromReports"
      >
        {{ backfilling ? "Backfilling…" : "Backfill reports" }}
      </button>
      <span v-if="backfillMessage" class="text-xs text-[#7ec87e]">
        {{ backfillMessage }}
      </span>
    </div>

    <div
      v-if="backfillError"
      class="text-xs text-[#c87e7e] flex items-center gap-2"
      role="alert"
    >
      <span>{{ backfillError }}</span>
      <button
        type="button"
        class="underline cursor-pointer"
        @click="backfillFromReports"
      >
        Retry
      </button>
    </div>
    <div v-if="itemsError" class="text-xs text-[#c87e7e]" role="alert">
      {{ itemsError }}
    </div>

    <TimeRangeSelector ref="selectorRef" @change="onRangeChange" />

    <div v-if="loading && !history" class="text-xs text-text-dim italic">
      Reading the window…
    </div>
    <div v-else-if="error" class="text-[#c87e7e] text-sm">{{ error }}</div>
    <EmptyState
      v-else-if="!selectedItem"
      variant="panel"
      primary="Pick an item"
      secondary="Search for an item with recorded quantity history, or backfill historical Storage reports first."
    />
    <template v-else-if="history">
      <EmptyState
        v-if="history.length === 0"
        variant="panel"
        primary="Nothing in this window"
        secondary="No item quantity snapshots were recorded between these timestamps."
      />
      <template v-else>
        <div class="flex gap-6 flex-wrap text-center">
          <div>
            <div class="text-[0.65rem] text-text-muted uppercase tracking-wide">
              Latest total
            </div>
            <div class="text-lg font-bold text-text-primary">
              {{ (summary.latest?.total_count ?? 0).toLocaleString() }}
            </div>
          </div>
          <div>
            <div class="text-[0.65rem] text-text-muted uppercase tracking-wide">
              Inventory
            </div>
            <div class="text-lg font-bold text-text-primary">
              {{ (summary.latest?.inventory_count ?? 0).toLocaleString() }}
            </div>
          </div>
          <div>
            <div class="text-[0.65rem] text-text-muted uppercase tracking-wide">
              Storage
            </div>
            <div class="text-lg font-bold text-text-primary">
              {{ (summary.latest?.storage_count ?? 0).toLocaleString() }}
            </div>
          </div>
          <div>
            <div class="text-[0.65rem] text-text-muted uppercase tracking-wide">
              Net in window
            </div>
            <div
              class="text-lg font-bold"
              :class="
                summary.netTotal >= 0 ? 'text-[#7ec87e]' : 'text-[#c87e7e]'
              "
            >
              {{ signedNet }}
            </div>
          </div>
          <div>
            <div class="text-[0.65rem] text-text-muted uppercase tracking-wide">
              Points
            </div>
            <div class="text-lg font-bold text-text-primary">
              {{ history.length }}
            </div>
          </div>
        </div>

        <div
          v-if="points.length > 1"
          class="flex-1 min-h-0 border border-border-default rounded p-2"
        >
          <div
            class="text-xs text-text-secondary font-medium mb-1 flex items-center gap-2"
          >
            <ItemInline
              :reference="selectedItem"
              :type-id="selectedTypeId"
              :show-icon="false"
            />
            <span v-if="isBucketed" class="text-text-dim italic">
              downsampled for rendering
            </span>
          </div>
          <div class="h-64">
            <VueUiXy :key="chartKey" :dataset="dataset" :config="config" />
          </div>
        </div>
        <div v-else class="text-xs text-text-dim italic">
          Only one point was recorded in this window — the summary above shows
          its counts.
        </div>
      </template>
    </template>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { VueUiXy } from "vue-data-ui";
import type { VueUiXyConfig, VueUiXyDatasetItem } from "vue-data-ui";
import TimeRangeSelector, {
  type TimeRange,
} from "../Shared/TimeRangeSelector.vue";
import SearchableSelect from "../Shared/SearchableSelect.vue";
import EmptyState from "../Shared/EmptyState.vue";
import ItemInline from "../Shared/Item/ItemInline.vue";
import { useSettingsStore } from "../../stores/settingsStore";
import {
  chartPalette as PALETTE,
  themeText,
  themeTooltipBg,
  themeTooltipBorder,
} from "../../composables/useChartTheme";
import {
  downsampleItemPoints,
  shortItemTimestamp,
  summarizeItemHistory,
} from "../../composables/itemTrends";
import type {
  ItemQuantityItemSummary,
  ItemQuantityPoint,
} from "../../types/itemQuantity.specta";

const props = withDefaults(defineProps<{ active?: boolean }>(), {
  active: true,
});
const isActive = computed(() => props.active !== false);
let inactiveDirty = false;

const items = ref<ItemQuantityItemSummary[]>([]);
const itemsError = ref<string | null>(null);
const selectedItem = ref<string | null>(null);
const history = ref<ItemQuantityPoint[] | null>(null);
const openingPoint = ref<ItemQuantityPoint | null>(null);
const loading = ref(false);
const error = ref<string | null>(null);
const loadedRange = ref<TimeRange | null>(null);
const loadedIdentity = ref<{ character: string; server: string } | null>(null);
const backfilling = ref(false);
const backfillMessage = ref("");
const backfillError = ref<string | null>(null);

const textPrimary = themeText("--color-text-primary", "#d4d4d4");
const textSecondary = themeText("--color-text-secondary", "#a0a0a0");
const tooltipBg = themeTooltipBg();
const tooltipBorder = themeTooltipBorder();

function identityOf() {
  const settings = useSettingsStore();
  const character = settings.settings.activeCharacterName;
  const server = settings.settings.activeServerName;
  if (!character || !server) return null;
  return { character, server };
}

const identity = computed(() => identityOf());
const itemOptions = computed(() => items.value.map((i) => i.item_name));
const selectedTypeId = computed(
  () =>
    items.value.find((i) => i.item_name === selectedItem.value)?.item_type_id ??
    null,
);

const MAX_CHART_POINTS = 400;
const points = computed(() =>
  history.value ? downsampleItemPoints(history.value, MAX_CHART_POINTS) : [],
);
const isBucketed = computed(
  () => !!history.value && history.value.length > points.value.length,
);
const summary = computed(() =>
  summarizeItemHistory(history.value ?? [], openingPoint.value),
);
const signedNet = computed(() => {
  const net = summary.value.netTotal;
  return `${net >= 0 ? "+" : ""}${net.toLocaleString()}`;
});

const chartLabels = computed(() =>
  points.value.map((p) => shortItemTimestamp(p.timestamp)),
);
const dataset = computed<VueUiXyDatasetItem[]>(() => [
  {
    name: "Total",
    series: points.value.map((p) => p.total_count),
    type: "line",
    color: PALETTE[4 % PALETTE.length],
    smooth: false,
    useArea: false,
    dataLabels: false,
  },
  {
    name: "Inventory",
    series: points.value.map((p) => p.inventory_count),
    type: "line",
    color: PALETTE[1 % PALETTE.length],
    smooth: false,
    useArea: false,
    dataLabels: false,
  },
  {
    name: "Storage",
    series: points.value.map((p) => p.storage_count),
    type: "line",
    color: PALETTE[2 % PALETTE.length],
    smooth: false,
    useArea: false,
    dataLabels: false,
  },
]);

const chartKey = computed(
  () =>
    `${loadedIdentity.value?.character ?? ""}@${loadedIdentity.value?.server ?? ""}-${selectedItem.value ?? ""}-${loadedRange.value?.start ?? ""}-${loadedRange.value?.end ?? ""}-${points.value.length}`,
);

function formatCompact(n: number): string {
  const abs = Math.abs(n);
  if (abs >= 1_000_000)
    return `${(n / 1_000_000).toFixed(1).replace(/\.0$/, "")}M`;
  if (abs >= 1_000) return `${(n / 1_000).toFixed(1).replace(/\.0$/, "")}k`;
  return `${Math.round(n)}`;
}

const config = computed<VueUiXyConfig>(() => {
  const labels = chartLabels.value;
  const manyLabels = labels.length > 14;
  const modulo = manyLabels ? Math.ceil(labels.length / 12) : 1;
  return {
    responsive: true,
    useCssAnimation: true,
    chart: {
      fontFamily: "inherit",
      backgroundColor: "transparent",
      color: textSecondary,
      padding: { top: 24, right: 24, bottom: 56, left: 64 },
      grid: {
        stroke: "#3f3f46",
        showHorizontalLines: true,
        showVerticalLines: false,
        labels: {
          color: textSecondary,
          fontSize: 11,
          axis: {
            yLabel: "Quantity",
            xLabel: "",
            fontSize: 11,
          },
          yAxis: {
            formatter: ({ value }) => formatCompact(value),
          },
          xAxisLabels: {
            color: textSecondary,
            show: true,
            values: labels,
            fontSize: 10,
            showOnlyAtModulo: manyLabels,
            modulo,
            rotation: -35,
          },
        },
      },
      legend: {
        show: true,
        color: textPrimary,
        fontSize: 12,
        position: "top",
      },
      title: { show: false },
      tooltip: {
        show: true,
        backgroundColor: tooltipBg,
        color: textPrimary,
        borderColor: tooltipBorder,
        borderWidth: 1,
        borderRadius: 4,
        fontSize: 12,
        showValue: true,
        showPercentage: false,
        roundingValue: 0,
      },
      userOptions: { show: false },
    },
    line: {
      strokeWidth: 2,
      radius: 3,
      useArea: false,
      useGradient: false,
      area: { useGradient: false },
      dot: { useSerieColor: true, strokeWidth: 0 },
      labels: { show: false },
    },
    showTable: false,
  };
});

let reloadSeq = 0;
let itemsSeq = 0;

async function loadItems() {
  const id = identityOf();
  const seq = ++itemsSeq;
  if (!id) {
    items.value = [];
    return;
  }
  try {
    const rows = await invoke<ItemQuantityItemSummary[]>(
      "get_item_quantity_items",
      { characterName: id.character, serverName: id.server },
    );
    if (seq !== itemsSeq) return;
    const now = identityOf();
    if (!now || now.character !== id.character || now.server !== id.server)
      return;
    items.value = rows;
    itemsError.value = null;
  } catch (e: unknown) {
    if (seq !== itemsSeq) return;
    itemsError.value = String(e);
  }
}

async function reload() {
  const id = identityOf();
  const range = loadedRange.value;
  const item = selectedItem.value;
  const seq = ++reloadSeq;
  if (!id || !range || !range.start || !range.end || !item) {
    history.value = null;
    openingPoint.value = null;
    loading.value = false;
    error.value = null;
    return;
  }
  loading.value = true;
  error.value = null;
  try {
    const [rows, opening] = await Promise.all([
      invoke<ItemQuantityPoint[]>("get_item_quantity_history", {
        characterName: id.character,
        serverName: id.server,
        itemName: item,
        startTs: range.start,
        endTs: range.end,
      }),
      invoke<ItemQuantityPoint | null>("get_item_quantity_at", {
        characterName: id.character,
        serverName: id.server,
        itemName: item,
        timestamp: range.start,
      }),
    ]);
    if (seq !== reloadSeq) return;
    const now = identityOf();
    if (loadedRange.value !== range) return;
    if (selectedItem.value !== item) return;
    if (!now || now.character !== id.character || now.server !== id.server)
      return;
    loadedIdentity.value = id;
    history.value = rows;
    openingPoint.value = opening;
  } catch (e: unknown) {
    if (seq !== reloadSeq) return;
    const now = identityOf();
    if (loadedRange.value !== range) return;
    if (selectedItem.value !== item) return;
    if (!now || now.character !== id.character || now.server !== id.server)
      return;
    openingPoint.value = null;
    error.value = String(e);
  } finally {
    if (seq === reloadSeq) loading.value = false;
  }
}

function onRangeChange(range: TimeRange) {
  loadedRange.value = range;
  if (!range.start || !range.end) return;
  void reload();
}

const selectorRef = ref<InstanceType<typeof TimeRangeSelector> | null>(null);

function requestReload() {
  if (!isActive.value) {
    inactiveDirty = true;
    return;
  }
  selectorRef.value?.refresh();
}

async function backfillFromReports() {
  const id = identityOf();
  if (!id || backfilling.value) return;
  backfilling.value = true;
  backfillError.value = null;
  backfillMessage.value = "";
  try {
    const inserted = await invoke<number>("backfill_item_quantity_history", {
      characterName: id.character,
      serverName: id.server,
    });
    const now = identityOf();
    if (!now || now.character !== id.character || now.server !== id.server)
      return;
    backfillMessage.value = `Backfilled ${inserted.toLocaleString()} item history row(s) from reports.`;
    await loadItems();
    requestReload();
  } catch (e: unknown) {
    const now = identityOf();
    if (!now || now.character !== id.character || now.server !== id.server)
      return;
    backfillError.value = String(e);
  } finally {
    backfilling.value = false;
  }
}

watch(selectedItem, () => {
  history.value = null;
  openingPoint.value = null;
  error.value = null;
  reloadSeq++;
  loading.value = false;
  if (!selectedItem.value) return;
  requestReload();
});

watch(
  () => {
    const id = identityOf();
    return id ? `${id.character}@${id.server}` : "";
  },
  () => {
    items.value = [];
    selectedItem.value = null;
    history.value = null;
    openingPoint.value = null;
    itemsError.value = null;
    error.value = null;
    backfillMessage.value = "";
    backfillError.value = null;
    reloadSeq++;
    loading.value = false;
    void loadItems();
    requestReload();
  },
);

watch(isActive, (active) => {
  if (active && inactiveDirty) {
    inactiveDirty = false;
    selectorRef.value?.refresh();
  }
});

let unlisten: UnlistenFn | null = null;

onMounted(async () => {
  unlisten = await listen<string[]>("game-state-updated", (e) => {
    if (
      e.payload.includes("inventory") ||
      e.payload.includes("storage") ||
      e.payload.includes("item_quantity_history")
    ) {
      void loadItems();
      requestReload();
    }
  });
  await loadItems();
});

onBeforeUnmount(() => {
  unlisten?.();
});
</script>
