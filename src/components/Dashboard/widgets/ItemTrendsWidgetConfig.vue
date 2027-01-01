<template>
  <div class="flex flex-col gap-2">
    <div class="section-heading mb-1">Pinned item</div>
    <SearchableSelect
      :options="itemOptions"
      :model-value="selected"
      all-label="None"
      full-width
      @update:model-value="onSelect"
    />
    <span v-if="itemsError" class="text-[10px] text-[#c87e7e]" role="alert">
      {{ itemsError }}
    </span>
    <span
      v-else-if="!loading && itemOptions.length === 0"
      class="text-[10px] text-text-dim"
    >
      No item quantity history yet — import a Storage report or backfill reports
      in Item Trends.
    </span>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import SearchableSelect from "../../Shared/SearchableSelect.vue";
import { useViewPrefs } from "../../../composables/useViewPrefs";
import { useSettingsStore } from "../../../stores/settingsStore";
import type { ItemQuantityItemSummary } from "../../../types/itemQuantity.specta";
import {
  ITEM_TRENDS_PREFS_DEFAULTS,
  ITEM_TRENDS_PREFS_KEY,
  type ItemTrendsPrefs,
} from "./itemTrendsPrefs";

const { prefs, update } = useViewPrefs<ItemTrendsPrefs>(
  ITEM_TRENDS_PREFS_KEY,
  ITEM_TRENDS_PREFS_DEFAULTS,
);

const items = ref<ItemQuantityItemSummary[]>([]);
const loading = ref(false);
const itemsError = ref<string | null>(null);
const itemOptions = computed(() => items.value.map((row) => row.item_name));
const selected = computed(() => prefs.value.itemName || null);

function onSelect(value: string | null) {
  update({ itemName: value ?? "" });
}

function identityOf() {
  const settings = useSettingsStore();
  const character = settings.settings.activeCharacterName;
  const server = settings.settings.activeServerName;
  if (!character || !server) return null;
  return { character, server };
}

let itemsSeq = 0;

async function loadItems() {
  const id = identityOf();
  const seq = ++itemsSeq;
  if (!id) {
    items.value = [];
    itemsError.value = null;
    loading.value = false;
    return;
  }
  loading.value = true;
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
    const now = identityOf();
    if (!now || now.character !== id.character || now.server !== id.server)
      return;
    itemsError.value = String(e);
  } finally {
    if (seq === itemsSeq) loading.value = false;
  }
}

watch(
  () => {
    const id = identityOf();
    return id ? `${id.character}@${id.server}` : "";
  },
  () => {
    items.value = [];
    itemsError.value = null;
    void loadItems();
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
      void loadItems();
    }
  });
  await loadItems();
});

onBeforeUnmount(() => {
  unlisten?.();
});
</script>
