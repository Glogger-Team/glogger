<template>
  <div
    role="group"
    aria-label="Item Trends"
    class="flex flex-col gap-2 text-sm"
  >
    <EmptyState
      v-if="!pinnedItem"
      variant="compact"
      primary="No item pinned"
      secondary="Choose an item in this widget's settings to track its quantity over the last 30 days."
    />
    <div
      v-else-if="error"
      class="text-[11px] text-[#c87e7e] flex items-center gap-2"
      role="alert"
    >
      <span>{{ error }}</span>
      <button type="button" class="underline cursor-pointer" @click="reload">
        Retry
      </button>
    </div>
    <div
      v-else-if="loading && !history"
      class="text-[11px] text-text-dim italic"
    >
      Reading item history…
    </div>
    <template v-else>
      <div class="flex items-center gap-2 flex-wrap">
        <ItemInline :reference="pinnedItem" :show-icon="true" />
        <span v-if="summary.latest" class="text-xs text-text-secondary">
          {{ summary.latest.total_count.toLocaleString() }} total
        </span>
      </div>
      <div
        v-if="summary.latest"
        class="flex gap-4 flex-wrap text-xs text-text-secondary"
      >
        <span
          >Inventory:
          {{ summary.latest.inventory_count.toLocaleString() }}</span
        >
        <span
          >Storage: {{ summary.latest.storage_count.toLocaleString() }}</span
        >
        <span
          :class="summary.netTotal >= 0 ? 'text-[#7ec87e]' : 'text-[#c87e7e]'"
        >
          Net 30d: {{ signedNet }}
        </span>
      </div>
      <div
        v-if="history && history.length === 0"
        class="text-[11px] text-text-dim italic"
      >
        No quantity points in the last 30 days.
      </div>
      <div v-else-if="points.length > 1" class="h-32">
        <VueUiXy :key="chartKey" :dataset="dataset" :config="config" />
      </div>
      <div
        v-else-if="points.length === 1"
        class="text-[11px] text-text-dim italic"
      >
        Only one point recorded in the last 30 days.
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { VueUiXy } from "vue-data-ui";
import type { VueUiXyConfig, VueUiXyDatasetItem } from "vue-data-ui";
import EmptyState from "../../Shared/EmptyState.vue";
import ItemInline from "../../Shared/Item/ItemInline.vue";
import { useViewPrefs } from "../../../composables/useViewPrefs";
import { useSettingsStore } from "../../../stores/settingsStore";
import {
  chartPalette as PALETTE,
  themeText,
  themeTooltipBg,
  themeTooltipBorder,
} from "../../../composables/useChartTheme";
import {
  downsampleItemPoints,
  itemTrendRangeDays,
  shortItemTimestamp,
  summarizeItemHistory,
} from "../../../composables/itemTrends";
import type { ItemQuantityPoint } from "../../../types/itemQuantity.specta";
import {
  ITEM_TRENDS_PREFS_DEFAULTS,
  ITEM_TRENDS_PREFS_KEY,
  type ItemTrendsPrefs,
} from "./itemTrendsPrefs";

const { prefs } = useViewPrefs<ItemTrendsPrefs>(
  ITEM_TRENDS_PREFS_KEY,
  ITEM_TRENDS_PREFS_DEFAULTS,
);

const pinnedItem = computed(() => prefs.value.itemName.trim());
const history = ref<ItemQuantityPoint[] | null>(null);
const openingPoint = ref<ItemQuantityPoint | null>(null);
const loading = ref(false);
const error = ref<string | null>(null);
const loadedIdentity = ref<{ character: string; server: string } | null>(null);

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

const points = computed(() =>
  history.value ? downsampleItemPoints(history.value, 120) : [],
);
const summary = computed(() =>
  summarizeItemHistory(history.value ?? [], openingPoint.value),
);
const signedNet = computed(() => {
  const net = summary.value.netTotal;
  return `${net >= 0 ? "+" : ""}${net.toLocaleString()}`;
});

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
]);

const chartKey = computed(
  () =>
    `${loadedIdentity.value?.character ?? ""}@${loadedIdentity.value?.server ?? ""}-${pinnedItem.value}-${points.value.length}`,
);

const config = computed<VueUiXyConfig>(() => {
  const labels = points.value.map((p) => shortItemTimestamp(p.timestamp));
  const manyLabels = labels.length > 8;
  const modulo = manyLabels ? Math.ceil(labels.length / 6) : 1;
  return {
    responsive: true,
    useCssAnimation: true,
    chart: {
      fontFamily: "inherit",
      backgroundColor: "transparent",
      color: textSecondary,
      padding: { top: 12, right: 12, bottom: 32, left: 40 },
      grid: {
        stroke: "#3f3f46",
        showHorizontalLines: true,
        showVerticalLines: false,
        labels: {
          color: textSecondary,
          fontSize: 10,
          axis: { yLabel: "", xLabel: "", fontSize: 10 },
          xAxisLabels: {
            color: textSecondary,
            show: true,
            values: labels,
            fontSize: 9,
            showOnlyAtModulo: manyLabels,
            modulo,
            rotation: -35,
          },
        },
      },
      legend: { show: false },
      title: { show: false },
      tooltip: {
        show: true,
        backgroundColor: tooltipBg,
        color: textPrimary,
        borderColor: tooltipBorder,
        borderWidth: 1,
        borderRadius: 4,
        fontSize: 11,
        showValue: true,
        showPercentage: false,
        roundingValue: 0,
      },
      userOptions: { show: false },
    },
    line: {
      strokeWidth: 2,
      radius: 2,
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

async function reload() {
  const id = identityOf();
  const item = pinnedItem.value;
  const seq = ++reloadSeq;
  if (!id || !item) {
    history.value = null;
    openingPoint.value = null;
    loading.value = false;
    error.value = null;
    return;
  }
  loading.value = true;
  error.value = null;
  try {
    const range = itemTrendRangeDays(30);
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
    if (pinnedItem.value !== item) return;
    if (!now || now.character !== id.character || now.server !== id.server)
      return;
    loadedIdentity.value = id;
    history.value = rows;
    openingPoint.value = opening;
  } catch (e: unknown) {
    if (seq !== reloadSeq) return;
    openingPoint.value = null;
    error.value = String(e);
  } finally {
    if (seq === reloadSeq) loading.value = false;
  }
}

watch(
  [pinnedItem, () => identityOf()?.character, () => identityOf()?.server],
  () => {
    history.value = null;
    openingPoint.value = null;
    void reload();
  },
);

let unlisten: UnlistenFn | null = null;

onMounted(async () => {
  unlisten = await listen<string[]>("game-state-updated", (e) => {
    if (
      e.payload.includes("inventory") ||
      e.payload.includes("storage") ||
      e.payload.includes("item_quantity_history")
    ) {
      void reload();
    }
  });
  await reload();
});

onBeforeUnmount(() => {
  unlisten?.();
});
</script>
