<template>
  <div class="flex flex-col gap-3 h-full min-h-0">
    <!-- Stats header -->
    <div class="grid grid-cols-4 gap-3 flex-shrink-0">
      <StatCard label="ITEMS IN STOCK" :value="formatNumber(inStockCount)" />
      <StatCard
        label="EST. SHOP VALUE"
        :value="`${formatNumber(result?.estimated_value ?? 0)}g`"
      />
      <StatCard label="SOLD" :value="formatNumber(result?.total_sold ?? 0)" />
      <StatCard
        label="AVG DAILY REVENUE"
        :value="`${formatNumber(Math.round(result?.avg_daily_revenue ?? 0))}g`"
      />
    </div>

    <!-- Sales period dropdown + estimation note -->
    <div
      class="flex items-center justify-between flex-wrap gap-2 flex-shrink-0"
    >
      <p class="text-xs text-text-secondary italic">
        <template v-if="truncatedCount > 0">
          <button
            type="button"
            class="bg-transparent border-none p-0 cursor-pointer text-inherit italic underline decoration-dotted underline-offset-2"
            :title="truncatedItems.map((i) => i.item).join(', ')"
            @click="showTruncatedList = !showTruncatedList"
          >
            ⚠ History is incomplete for {{ truncatedCount }} item{{
              truncatedCount === 1 ? "" : "s"
            }}
            (oldest saved event {{ oldestFirstEvent }}).
          </button>
          To fix this, save older shop logs from the game Books folder, import
          them, or count your stock in Manual stock entry below.
          <span v-if="showTruncatedList" class="block not-italic mt-1">
            {{ truncatedItems.map((i) => i.item).join(", ") }}
          </span>
        </template>
        <template v-else>
          Inventory is estimated from shop log events. It may be incomplete if
          older log data is missing.
        </template>
        <template v-if="fallbackCount > 0">
          {{ fallbackCount }} item{{ fallbackCount === 1 ? "" : "s" }}
          {{ fallbackCount === 1 ? "shows" : "show" }} the last sale price (no
          listing price found).
        </template>
      </p>
      <div class="flex items-center gap-2">
        <label class="flex items-center gap-2 text-xs text-text-secondary">
          History
          <select
            v-model.number="windowDays"
            title="How far back the stock replay looks. Older listings age out — the game logs no takedown line, so ancient adds replay as phantom stock."
            class="bg-surface-elevated border border-border-default rounded px-2 py-1 text-xs text-text-primary focus:outline-none focus:border-accent-gold/50"
          >
            <option :value="30">Last 30 days</option>
            <option :value="60">Last 60 days</option>
            <option :value="100">Last 100 days</option>
            <option :value="365">Last year</option>
            <option :value="0">All history</option>
          </select>
        </label>
        <label class="flex items-center gap-2 text-xs text-text-secondary">
          Sales period
          <select
            v-model.number="periodDays"
            class="bg-surface-elevated border border-border-default rounded px-2 py-1 text-xs text-text-primary focus:outline-none focus:border-accent-gold/50"
          >
            <option v-for="p in periodOptions" :key="p.value" :value="p.value">
              {{ p.label }}
            </option>
          </select>
        </label>
      </div>
    </div>
    <div
      class="flex-1 min-h-0 overflow-auto border border-border-default rounded"
    >
      <DataTable
        :columns="inStockColumns"
        :rows="sortedInStockItems as unknown as Record<string, unknown>[]"
        :row-key="(row) => String(row.item)"
        :sort-key="sortBy"
        :sort-dir="sortDir"
        :loading="loading"
        :hoverable="true"
        :sticky-header="true"
        compact
        empty-text="No items currently in stock."
        @sort="handleInStockSort"
      >
        <template #cell-item="{ value, row }">
          <span class="inline-flex items-center gap-1">
            <ItemInline :reference="value as string" />
            <span
              v-if="(row as unknown as InventoryItem).history_truncated"
              class="text-amber-400 text-[11px]"
              :title="`History starts mid-stream (oldest event ${formatShortDate((row as unknown as InventoryItem).first_event_at)}). Count stock below to save a manual count.`"
            >
              ⚠
            </span>
            <button
              type="button"
              class="text-[11px] text-text-secondary hover:text-accent-gold bg-transparent border border-border-default hover:border-accent-gold/50 rounded px-1.5 py-0.5 cursor-pointer flex-shrink-0"
              :title="`Edit count for ${(row as unknown as InventoryItem).item} — fill in Manual stock entry below`"
              @click="startRecount(row as unknown as InventoryItem)"
            >
              Edit count
            </button>
            <span
              v-if="(row as unknown as InventoryItem).baseline_at != null"
              class="text-[10px] text-text-secondary"
              :title="`Manually counted ${(row as unknown as InventoryItem).baseline_at}; ${(row as unknown as InventoryItem).events_since_baseline} logged event(s) replayed on top. Unlogged take-downs stay invisible — recount after restocking/delisting.`"
            >
              counted
              {{ formatShortDate((row as unknown as InventoryItem).baseline_at)
              }}<template
                v-if="
                  (row as unknown as InventoryItem).events_since_baseline > 0
                "
              >
                ·
                {{
                  (row as unknown as InventoryItem).events_since_baseline
                }}
                since</template
              >
            </span>
          </span>
        </template>
        <template #cell-price="{ row }">
          <span
            v-if="(row as unknown as InventoryItem).price_tiers.length === 1"
          >
            {{
              formatPriceTier((row as unknown as InventoryItem).price_tiers[0])
            }}<span
              v-if="(row as unknown as InventoryItem).fallback_priced_qty > 0"
              class="text-text-secondary"
              title="Priced at last sale — never listed at a visible price"
              >~</span
            >
          </span>
          <span
            v-else-if="(row as unknown as InventoryItem).price_tiers.length > 1"
            class="flex flex-col items-end gap-0.5"
          >
            <span
              v-for="(tier, idx) in (row as unknown as InventoryItem)
                .price_tiers"
              :key="idx"
              class="text-[11px]"
            >
              {{ tier.qty }}&times;{{ formatPriceTier(tier) }}
            </span>
          </span>
          <span v-else class="text-text-secondary">—</span>
        </template>
        <template #cell-estimated_value="{ value }">
          <span class="text-accent-gold">{{
            formatGold(value as number)
          }}</span>
        </template>
        <template #cell-avg_per_day="{ value }">
          {{ (value as number).toFixed(1) }}
        </template>
        <template #cell-last_activity_at="{ value }">
          <span class="text-text-secondary whitespace-nowrap">{{
            formatShortDate(value as string | null)
          }}</span>
        </template>
        <template #cell-action="{ row }">
          <button
            type="button"
            class="text-text-secondary hover:text-red-400 bg-transparent border-none cursor-pointer text-xs disabled:opacity-50"
            :disabled="stockBusy || loading"
            :title="`Clear stock for ${(row as unknown as InventoryItem).item} (set to zero)`"
            @click="clearOneItem(row as unknown as InventoryItem)"
          >
            {{
              zeroingItem === (row as unknown as InventoryItem).item ? "…" : "✕"
            }}
          </button>
        </template>
      </DataTable>
    </div>
    <!-- Stock reset — one obvious action. Recount from a fresh book is the
         default: counts come from its lines, ghosts get zero cutoffs, sales
         history is untouched. Preview shows the set/zero split in the
         confirm dialog before anything writes. The old hand paths live under
         Advanced below (single-item fix, full hand recount, undo). -->
    <div
      class="flex items-center justify-between gap-2 flex-shrink-0 border border-accent-gold/40 bg-accent-gold/5 rounded px-3 py-2"
    >
      <p class="text-xs text-text-secondary italic m-0">
        Counts don't match your stall? Empty your stall in-game, add everything
        back, save the book — then fix it in one click. Sales history stays.
      </p>
      <button
        type="button"
        class="px-2 py-1 text-xs bg-surface-elevated border border-border-default rounded hover:border-accent-gold/50 text-text-primary disabled:opacity-50 flex-shrink-0"
        :disabled="stockBusy || loading || !store.currentOwner"
        @click="recountFromBook"
      >
        {{ recounting ? "Recounting…" : "Fix stock from fresh log…" }}
      </button>
    </div>
    <!-- Advanced — collapsed by default. Undo (rebuild from log: removes
         every manual count, events untouched) plus the single-item and
         full-hand paths Recount replaces. Nothing here is needed for the
         normal drifted-counts flow above. -->
    <div class="flex-shrink-0 border border-border-default rounded">
      <button
        type="button"
        class="flex items-center gap-2 bg-transparent border-none cursor-pointer text-left w-full px-3 py-2 hover:bg-surface-elevated/50 transition-colors"
        @click="advancedOpen = !advancedOpen"
      >
        <span
          class="text-text-secondary text-xs transition-transform"
          :class="{ 'rotate-90': advancedOpen }"
        >
          ▶
        </span>
        <h4 class="panel-label m-0">Advanced</h4>
        <span
          class="text-xs text-text-secondary italic hidden sm:inline ml-auto"
        >
          Undo a recount, fix one item, or count by hand.
        </span>
      </button>
      <div v-show="advancedOpen" class="px-3 pb-3 flex flex-col gap-2">
        <div
          v-if="baselines.length > 0"
          class="flex items-center justify-between gap-2 flex-shrink-0 border border-border-default rounded px-3 py-2"
        >
          <p class="text-xs text-text-secondary italic m-0">
            Undo the recount? Removes every manual count, including hidden
            zeroed ones — shop-log events and sales history stay.
          </p>
          <button
            type="button"
            class="px-2 py-1 text-xs bg-surface-elevated border border-border-default rounded hover:border-accent-gold/50 text-text-primary disabled:opacity-50 flex-shrink-0"
            :disabled="stockBusy || loading"
            @click="removeAllBaselines"
          >
            {{
              baselineSaving
                ? "Removing…"
                : `Undo recount (${baselines.length})`
            }}
          </button>
        </div>
        <!-- Manual stock entry — hand counts for one-off corrections. One row per
             item. Re-counting replaces the row; qty 0 marks the item cleared. -->
        <div class="border border-border-default rounded">
          <div
            class="flex items-center justify-between px-3 py-2 hover:bg-surface-elevated/50 transition-colors"
          >
            <button
              type="button"
              class="flex items-center gap-2 bg-transparent border-none cursor-pointer text-left flex-1"
              @click="baselineOpen = !baselineOpen"
            >
              <span
                class="text-text-secondary text-xs transition-transform"
                :class="{ 'rotate-90': baselineOpen }"
              >
                ▶
              </span>
              <h4 class="panel-label m-0">
                Manual stock entry ({{ visibleBaselines.length }})
              </h4>
            </button>
            <span class="text-xs text-text-secondary italic hidden sm:inline">
              Count what is in your stall in-game and enter it here. If one item
              is listed at more than one price, enter the combined total. Enter
              a new count each time you add or remove items in-game.
            </span>
          </div>
          <div v-show="baselineOpen" class="px-3 pb-3 flex flex-col gap-2">
            <div class="flex items-end gap-2 flex-wrap">
              <label
                class="flex flex-col gap-1 text-[11px] text-text-secondary flex-1 min-w-32"
              >
                Item
                <input
                  v-model="baselineItem"
                  type="text"
                  placeholder="e.g. Quality Reins"
                  class="bg-surface-elevated border border-border-default rounded px-2 py-1 text-xs text-text-primary focus:outline-none focus:border-accent-gold/50"
                  @keyup.enter="saveBaseline"
                />
              </label>
              <label
                class="flex flex-col gap-1 text-[11px] text-text-secondary w-20"
              >
                Qty
                <input
                  id="baseline-qty-input"
                  v-model.number="baselineQty"
                  type="number"
                  min="0"
                  max="1000000"
                  placeholder="5"
                  class="bg-surface-elevated border border-border-default rounded px-2 py-1 text-xs text-text-primary focus:outline-none focus:border-accent-gold/50"
                  @keyup.enter="saveBaseline"
                />
              </label>
              <label
                class="flex flex-col gap-1 text-[11px] text-text-secondary w-28"
              >
                Price each (g)
                <input
                  v-model.number="baselinePrice"
                  type="number"
                  min="0"
                  placeholder="4500"
                  class="bg-surface-elevated border border-border-default rounded px-2 py-1 text-xs text-text-primary focus:outline-none focus:border-accent-gold/50"
                  @keyup.enter="saveBaseline"
                />
              </label>
              <button
                type="button"
                class="px-3 py-1 text-xs bg-surface-elevated border border-border-default rounded hover:border-accent-gold/50 text-text-primary disabled:opacity-50"
                :disabled="stockBusy || !baselineItem.trim()"
                @click="saveBaseline"
              >
                {{ baselineSaving ? "Saving…" : "Save count" }}
              </button>
            </div>
            <p v-if="baselineError" class="text-xs text-red-400">
              {{ baselineError }}
            </p>
            <ul
              v-if="visibleBaselines.length > 0"
              class="flex flex-col gap-1 max-h-32 overflow-auto m-0 p-0 list-none"
            >
              <li
                v-for="b in visibleBaselines"
                :key="b.id"
                class="flex items-center justify-between gap-2 text-xs text-text-primary bg-surface-elevated/50 rounded px-2 py-1"
              >
                <span class="truncate">
                  {{ b.item }} — {{ b.quantity.toLocaleString() }}×{{
                    b.priceUnit == null
                      ? "—"
                      : `${Math.round(b.priceUnit).toLocaleString()}g`
                  }}
                  <span class="text-text-secondary"
                    >({{ formatShortDate(b.recordedAt) }})</span
                  >
                </span>
                <button
                  type="button"
                  class="text-text-secondary hover:text-red-400 bg-transparent border-none cursor-pointer text-xs flex-shrink-0 disabled:opacity-50"
                  :disabled="stockBusy"
                  :title="`Remove manual count for ${b.item}`"
                  @click="removeBaseline(b)"
                >
                  ✕
                </button>
              </li>
            </ul>
            <p v-else class="text-[11px] text-text-secondary italic m-0">
              No manual counts yet. Count an item in your stall and enter it
              above — sales after that moment replay on top. Silent take-downs
              without a log line stay invisible until the next count or a logged
              removal.
            </p>
          </div>
        </div>
      </div>
    </div>

    <p v-if="error" class="text-xs text-red-400 flex-shrink-0">
      {{ error }}
    </p>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, nextTick } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { confirm } from "@tauri-apps/plugin-dialog";
import { useStallTrackerStore } from "../../stores/stallTrackerStore";
import StatCard from "./StatCard.vue";
import DataTable from "../Shared/DataTable.vue";
import ItemInline from "../Shared/Item/ItemInline.vue";
import type {
  InventoryItem,
  InventoryResult,
  PriceTier,
  RecountPreview,
  StallBaseline,
  StallBaselineInput,
  StallInventoryParams,
} from "../../types/stallTracker";
import { useSettingsStore } from "../../stores/settingsStore";

const store = useStallTrackerStore();
const settingsStore = useSettingsStore();

/** All-time sentinel: any value >= 99999 collapses to "all time" in the
 * Rust aggregator. 100000 is the canonical UI value. */
const ALL_TIME = 100000;

const periodOptions: { value: number; label: string }[] = [
  { value: 1, label: "Last day" },
  { value: 2, label: "Last 2 days" },
  { value: 7, label: "Last 7 days" },
  { value: 14, label: "Last 14 days" },
  { value: 30, label: "Last 30 days" },
  { value: ALL_TIME, label: "All time" },
];

const inStockColumns = [
  { key: "item", label: "ITEM", sortable: true },
  { key: "quantity", label: "QTY", sortable: true, numeric: true },
  { key: "price", label: "PRICE", sortable: false, align: "right" as const },
  {
    key: "estimated_value",
    label: "EST. VALUE",
    sortable: true,
    numeric: true,
  },
  { key: "period_sold", label: "SOLD", sortable: true, numeric: true },
  { key: "avg_per_day", label: "AVG/DAY", sortable: true, numeric: true },
  {
    key: "last_activity_at",
    label: "LAST",
    sortable: true,
    align: "right" as const,
  },
  {
    key: "action",
    label: "",
    sortable: false,
    align: "right" as const,
    width: "36px",
  },
];

const periodDays = ref<number>(7);

/** History window in days: replay only events newer than this. 100 is the
 * default — measured on live 2026-11 data at 47 rows for a 41-slot stall
 * (full history: 110 phantom rows, 62 of them stale delists). 0 = full
 * history (reversible one click). Not yet persisted: reset per mount. */
const windowDays = ref<number>(100);

// Frontend-only sorting for the In Stock table. Inventory is computed in
// Rust by `aggregate_inventory` and returned all-at-once (item count is
// bounded — usually well under 100 per character — so backend pagination
// isn't needed). The default 'item asc' matches the BTreeMap order from the
// aggregator.
type InventorySortKey =
  | "item"
  | "quantity"
  | "estimated_value"
  | "period_sold"
  | "avg_per_day"
  | "last_activity_at";
const sortBy = ref<InventorySortKey>("item");
const sortDir = ref<"asc" | "desc">("asc");

const result = ref<InventoryResult | null>(null);
const loading = ref(false);
const error = ref<string | null>(null);

let reloadToken = 0;

const inStockItems = computed<InventoryItem[]>(() =>
  result.value ? result.value.items.filter((i) => i.quantity > 0) : [],
);

const inStockCount = computed(() => inStockItems.value.length);

const sortedInStockItems = computed<InventoryItem[]>(() => {
  const items = [...inStockItems.value];
  const dir = sortDir.value === "asc" ? 1 : -1;
  items.sort((a, b) => {
    const va = a[sortBy.value];
    const vb = b[sortBy.value];
    // String compare for item / last_activity_at, numeric otherwise.
    if (typeof va === "string" && typeof vb === "string") {
      return va.localeCompare(vb) * dir;
    }
    if (va === null && vb === null) return 0;
    if (va === null) return 1;
    if (vb === null) return -1;
    return ((va as number) - (vb as number)) * dir;
  });
  return items;
});

function handleInStockSort(payload: { key: string; dir: "asc" | "desc" }) {
  sortBy.value = payload.key as InventorySortKey;
  sortDir.value = payload.dir;
}

function buildParams(): StallInventoryParams {
  return {
    owner: store.currentOwner,
    periodDays: periodDays.value,
    windowDays: windowDays.value > 0 ? windowDays.value : null,
  };
}

// ── Inventory health signals ────────────────────────────────────────────
/** In-stock rows whose log history starts mid-stream (no baseline `added`).
 * Sold-out rows (qty 0) are excluded: the table only shows in-stock items,
 * so the warning count always matches a visible ⚠ flag. */
const truncatedItems = computed<InventoryItem[]>(() =>
  result.value
    ? result.value.items.filter((i) => i.quantity > 0 && i.history_truncated)
    : [],
);
const truncatedCount = computed(() => truncatedItems.value.length);
/** Items priced at `last_known_price` because no priced tier survived. */
const fallbackCount = computed(() =>
  result.value
    ? result.value.items.filter(
        (i) => i.quantity > 0 && i.fallback_priced_qty > 0,
      ).length
    : 0,
);
const oldestFirstEvent = computed(() => {
  const dates = truncatedItems.value
    .map((i) => i.first_event_at)
    .filter((d): d is string => d != null)
    .sort();
  return dates.length > 0 ? formatShortDate(dates[0]) : "—";
});

const zeroingItem = ref<string | null>(null);

/** Shared zero-out loop behind per-row Clear: one qty-0 baseline, one
 * write-pool checkout at a time. A mid-loop failure still repaints so the
 * written zero shows even when a later save throws. */
async function zeroItems(targets: InventoryItem[]): Promise<number> {
  const owner = store.currentOwner;
  if (!owner || targets.length === 0) return 0;
  let zeroed = 0;
  try {
    for (const item of targets) {
      if (store.currentOwner !== owner) break;
      await invoke("save_stall_baseline", {
        input: {
          owner,
          item: item.item,
          quantity: 0,
          priceUnit: null,
          note: null,
        } satisfies StallBaselineInput,
      });
      zeroed += 1;
    }
  } finally {
    await Promise.all([reload(), loadBaselines()]);
    await store.refresh();
  }
  return zeroed;
}

/** Per-row Clear: confirm-guarded so a stray click can't wipe a count. */
async function clearOneItem(item: InventoryItem) {
  const owner = store.currentOwner;
  if (!owner || loading.value || stockBusy.value) return;
  const ok = await confirm(
    `Set the stock of ${item.item} to zero for ${owner}? Enter a new count in Manual stock entry below if you still sell this item.`,
    { title: "Clear stock", kind: "warning" },
  );
  if (!ok || stockBusy.value || store.currentOwner !== owner) return;
  zeroingItem.value = item.item;
  try {
    await zeroItems([item]);
  } catch (e) {
    error.value = String(e);
    console.error("[StallInventoryTab] clearOneItem failed:", e);
  } finally {
    zeroingItem.value = null;
  }
}

// ── Recount from fresh log ──────────────────────────────────────────────
const recounting = ref(false);

/** One-click reset: file picker (Books dir) → preview → confirm shows the
 * set/zero split → apply stamps baselines → repaint. Owner snapshotted
 * before the dialogs: a character switch mid-flow aborts instead of writing
 * the old character's counts under the new one. */
async function recountFromBook() {
  const owner = store.currentOwner;
  if (!owner || loading.value || stockBusy.value) return;
  // The book is a sliding window: a plain "save log" only covers recent
  // lines, so silently-delisted ghosts stay invisible. The remove-all +
  // re-add session forces every live listing (and every takedown) into the
  // fresh book — that is what makes the recount exact. Tell the user BEFORE
  // the file picker, or they will pick a stale book and wonder why ghosts
  // survived.
  const ready = await confirm(
    "For an exact recount, the book must list your whole stall — not just recent changes.\n\n" +
      "In-game, before picking the file:\n" +
      "1. Open your shop log book.\n" +
      "2. Remove everything from your stall.\n" +
      "3. Add back everything you actually sell.\n" +
      "4. Save the book (fresh PlayerShopLog file in Books).\n\n" +
      "Then pick that fresh file next. Skipped the re-add? The recount still runs, but items missing from the book count as gone.",
    { title: "Fix stock from fresh log", kind: "info" },
  );
  if (!ready || stockBusy.value || store.currentOwner !== owner) return;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const { join } = await import("@tauri-apps/api/path");
  const base = settingsStore.settings.gameDataPath;
  const selected = await open({
    multiple: false,
    directory: false,
    defaultPath: base ? await join(base, "Books") : undefined,
    filters: [{ name: "Shop log book", extensions: ["txt"] }],
  });
  if (!selected || Array.isArray(selected)) return;
  // The native picker is modal but the check is cheap: a stock write that
  // started while it sat open (or a character switch) must not interleave
  // with the recount below (stockBusy invariant).
  if (stockBusy.value || store.currentOwner !== owner) return;
  const path = selected as string;
  // Claim the busy flag for the whole preview→confirm→apply flow so a
  // second stock write cannot interleave mid-recount (and the button reads
  // "Recounting…"). The pre-apply check below exempts our own flag: it
  // guards an *external* write that started while the confirms sat open.
  recounting.value = true;
  try {
    const preview = await invoke<RecountPreview>("preview_stall_recount", {
      path,
      currentOwner: owner,
      windowDays: windowDays.value > 0 ? windowDays.value : null,
    });
    if (preview.counted.length === 0 && preview.zeroed.length === 0) {
      error.value =
        "Nothing to recount: the book lists nothing and no in-stock items are missing from it.";
      return;
    }
    const lines = preview.counted
      .map((l) => `  ${l.item} ×${l.quantity}`)
      .join("\n");
    const ok = await confirm(
      `Recount ${owner} from this book (${preview.bookEntries} entries)?\n\n` +
        `Set ${preview.counted.length} item${preview.counted.length === 1 ? "" : "s"}:\n${lines}\n\n` +
        (preview.zeroed.length > 0
          ? `Zero ${preview.zeroed.length} in-stock but not listed (sold/delisted? hand-count any still in your stall after): ${preview.zeroed.join(", ")}\n\n`
          : "Everything in stock is listed — nothing zeroed.\n\n") +
        "Sales history is untouched.",
      { title: "Recount from fresh log", kind: "warning" },
    );
    // `recounting` is ours (set above for the whole flow) — exempt it so the
    // check only blocks an *external* stock write that started mid-flow.
    if (
      !ok ||
      zeroingItem.value != null ||
      baselineSaving.value ||
      store.currentOwner !== owner
    )
      return;
    const written = await invoke<number>("apply_stall_recount", {
      path,
      currentOwner: owner,
      expectedHash: preview.contentHash,
      confirmedCounted: preview.counted,
      confirmedZeroed: preview.zeroed,
      windowDays: windowDays.value > 0 ? windowDays.value : null,
    });
    await Promise.all([reload(), loadBaselines()]);
    await store.refresh();
    error.value = null;
    void written;
  } catch (e) {
    error.value = String(e);
    console.error("[StallInventoryTab] recountFromBook failed:", e);
  } finally {
    recounting.value = false;
  }
}
// ── Manual stock entry ──────────────────────────────────────────────────
const baselines = ref<StallBaseline[]>([]);
/** Manual counts the user entered (qty > 0). Zeroed recount evictions stay
 * in the DB (they supersede pre-recount history) but are hidden here —
 * showing them with an ✕ labeled "remove" made clearing look reversible
 * when deleting the row actually resurrects the guess. */
const visibleBaselines = computed(() =>
  baselines.value.filter((b) => b.quantity > 0),
);
const showTruncatedList = ref(false);
const baselineOpen = ref(false);
/** Advanced collapsed by default: the one-click fix above is the whole flow
 * for drifted counts. Undo + hand paths live inside, opened on demand. */
const advancedOpen = ref(false);
const baselineItem = ref("");
const baselineQty = ref<number | null>(null);
const baselinePrice = ref<number | "" | null>(null);
const baselineSaving = ref(false);
const baselineError = ref<string | null>(null);

/** Any stock write in flight (zero-loop, recount, save, or delete). Every
 * entry point gates on this so two bulk writes can never interleave — the
 * final set would match neither operation. */
const stockBusy = computed(
  () => recounting.value || zeroingItem.value != null || baselineSaving.value,
);

let baselinesToken = 0;

async function loadBaselines() {
  if (!store.currentOwner) {
    baselines.value = [];
    return;
  }
  const token = ++baselinesToken;
  const ownerAtCall = store.currentOwner;
  try {
    const rows = await invoke<StallBaseline[]>("get_stall_baselines", {
      owner: ownerAtCall,
    });
    // A slow prior-owner response must not overwrite the new owner's list —
    // the Rebuild confirm names baselines.length, which would then lie.
    if (token !== baselinesToken || ownerAtCall !== store.currentOwner) return;
    baselines.value = rows;
  } catch (e) {
    console.error("[StallInventoryTab] loadBaselines failed:", e);
  }
}
async function startRecount(item: InventoryItem) {
  baselineItem.value = item.item;
  baselineQty.value = item.quantity;
  baselinePrice.value =
    item.price_tiers.length === 1 && item.price_tiers[0].price != null
      ? item.price_tiers[0].price
      : "";
  baselineError.value = null;
  // Manual stock entry lives inside the collapsed Advanced panel: open both
  // or the scroll/focus below runs on a `display: none` input and the button
  // appears to do nothing.
  advancedOpen.value = true;
  baselineOpen.value = true;
  await nextTick();
  const qtyInput = document.getElementById(
    "baseline-qty-input",
  ) as HTMLInputElement | null;
  qtyInput?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  qtyInput?.focus();
  qtyInput?.select();
}

async function saveBaseline() {
  const item = baselineItem.value.trim();
  if (!store.currentOwner || !item || stockBusy.value) return;
  // `v-model.number` yields `''` (not null) when the field is cleared —
  // without this, `'' < 0` / `'' > 1000000` are both false and
  // `Math.floor('')` is 0, silently clearing the item.
  if (
    typeof baselineQty.value !== "number" ||
    !Number.isFinite(baselineQty.value)
  ) {
    baselineError.value = "Enter a quantity 0–1000000 (0 clears the item).";
    return;
  }
  if (baselineQty.value < 0 || baselineQty.value > 1000000) {
    baselineError.value = "Quantity must be 0–1000000 (0 clears the item).";
    return;
  }
  // A cleared Price field is unpriced (null), not invalid: `v-model.number`
  // yields `''` on clear, and `''` must map back to "no price" rather than
  // erroring. Qty keeps the strict guard above — `''` there stays invalid.
  const price = baselinePrice.value === "" ? null : baselinePrice.value;
  if (price != null && (typeof price !== "number" || !Number.isFinite(price))) {
    baselineError.value = "Price must be a number (leave empty for unpriced).";
    return;
  }
  if (price != null && price < 0) {
    baselineError.value =
      "Price cannot be negative (leave empty for unpriced).";
    return;
  }
  baselineSaving.value = true;
  baselineError.value = null;
  try {
    await invoke("save_stall_baseline", {
      input: {
        owner: store.currentOwner,
        item,
        quantity: Math.floor(baselineQty.value),
        priceUnit: price,
        note: null,
      } satisfies StallBaselineInput,
    });
    baselineItem.value = "";
    baselineQty.value = null;
    baselinePrice.value = null;
    await Promise.all([reload(), loadBaselines()]);
    await store.refresh();
  } catch (e) {
    baselineError.value = String(e);
    console.error("[StallInventoryTab] saveBaseline failed:", e);
  } finally {
    baselineSaving.value = false;
  }
}

async function removeBaseline(b: StallBaseline) {
  const owner = store.currentOwner;
  if (!owner || stockBusy.value) return;
  const confirmed = await confirm(
    `Remove the manual count for ${b.item}? The quantity will go back to the log estimate (which may be a guess again).`,
    { title: "Manual stock entry", kind: "warning" },
  );
  if (!confirmed || stockBusy.value || store.currentOwner !== owner) return;
  baselineSaving.value = true;
  baselineError.value = null;
  try {
    await invoke("delete_stall_baseline", { id: b.id, owner });
    await Promise.all([reload(), loadBaselines()]);
    await store.refresh();
  } catch (e) {
    baselineError.value = String(e);
    console.error("[StallInventoryTab] removeBaseline failed:", e);
  } finally {
    baselineSaving.value = false;
  }
}

async function removeAllBaselines() {
  const owner = store.currentOwner;
  if (!owner || stockBusy.value || baselines.value.length === 0) return;
  const confirmed = await confirm(
    `Remove all ${baselines.value.length} manual count${baselines.value.length === 1 ? "" : "s"} for ${owner}? Counts rebuild from the shop log, including today's added lines.`,
    { title: "Manual stock entry", kind: "warning" },
  );
  if (!confirmed || stockBusy.value || store.currentOwner !== owner) return;
  baselineSaving.value = true;
  baselineError.value = null;
  try {
    await invoke("delete_all_stall_baselines", { owner });
    await Promise.all([reload(), loadBaselines()]);
    await store.refresh();
  } catch (e) {
    baselineError.value = String(e);
    console.error("[StallInventoryTab] removeAllBaselines failed:", e);
  } finally {
    baselineSaving.value = false;
  }
}

async function reload() {
  if (!store.currentOwner) {
    result.value = null;
    error.value = null;
    return;
  }
  const token = ++reloadToken;
  loading.value = true;
  error.value = null;
  try {
    const r = await invoke<InventoryResult>("get_stall_inventory", {
      params: buildParams(),
    });
    if (token !== reloadToken) return;
    result.value = r;
  } catch (e) {
    if (token === reloadToken) error.value = String(e);
    console.error("[StallInventoryTab] reload failed:", e);
  } finally {
    if (token === reloadToken) loading.value = false;
  }
}

function formatNumber(n: number): string {
  return n.toLocaleString();
}

function formatGold(n: number): string {
  return `${n.toLocaleString()}g`;
}

function formatPriceTier(tier: PriceTier): string {
  if (tier.price === null) return "—";
  return formatGold(Math.round(tier.price));
}

function formatShortDate(iso: string | null): string {
  if (!iso) return "—";
  // event_at is "YYYY-MM-DD HH:MM:SS"; render the date part as "Apr 13".
  const datePart = iso.slice(0, 10);
  const d = new Date(`${datePart}T00:00:00`);
  if (Number.isNaN(d.getTime())) return datePart;
  return d.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

watch(periodDays, () => void reload());
watch(windowDays, () => void reload());
watch(
  () => store.dataVersion,
  () => {
    void reload();
    void loadBaselines();
  },
);
watch(
  () => store.currentOwner,
  () => {
    periodDays.value = 7;
    showTruncatedList.value = false;
    baselineOpen.value = false;
    baselineError.value = null;
    void reload();
    void loadBaselines();
  },
);

onMounted(() => {
  void reload();
  void loadBaselines();
});
</script>
