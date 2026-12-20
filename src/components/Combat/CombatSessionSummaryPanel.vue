<template>
  <section v-if="combat.startedAt" class="card p-3 flex flex-col gap-3 min-w-0">
    <div class="flex flex-col gap-1">
      <h3 class="section-heading">Loot this session</h3>
      <p class="text-xs text-text-secondary">
        Items you picked up this session, grouped by whether they match one of
        your kills.
      </p>
    </div>

    <div class="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-5 gap-2">
      <div class="flex flex-col gap-0.5 min-w-0">
        <div class="text-[11px] uppercase tracking-wide text-text-secondary">
          Kills
        </div>
        <div class="text-lg font-bold tabular-nums text-text-primary">
          {{ totalKills }}
        </div>
      </div>
      <div class="flex flex-col gap-0.5 min-w-0">
        <div class="text-[11px] uppercase tracking-wide text-text-secondary">
          With matched loot
        </div>
        <div class="text-lg font-bold tabular-nums text-value-positive">
          {{ killsWithLoot }}
        </div>
      </div>
      <div class="flex flex-col gap-0.5 min-w-0">
        <div class="text-[11px] uppercase tracking-wide text-text-secondary">
          No matched loot
        </div>
        <div class="text-lg font-bold tabular-nums text-text-primary">
          {{ killsWithoutLoot }}
        </div>
      </div>
      <div class="flex flex-col gap-0.5 min-w-0">
        <div class="text-[11px] uppercase tracking-wide text-text-secondary">
          Died soon after
        </div>
        <div class="text-lg font-bold tabular-nums text-text-secondary">
          {{ diedSoonAfterKills }}
        </div>
      </div>
      <div class="flex flex-col gap-0.5 min-w-0">
        <div class="text-[11px] uppercase tracking-wide text-text-secondary">
          Unmatched drops
        </div>
        <div class="text-lg font-bold tabular-nums text-accent-gold">
          {{ unmatchedDropCount }}
        </div>
      </div>
    </div>

    <div v-if="error" role="alert" class="text-value-negative text-sm">
      {{ error }}. Try resetting the session or switching characters.
    </div>
    <div
      v-if="loading && !summary"
      role="status"
      class="text-xs text-text-secondary"
    >
      Loading session loot…
    </div>
    <template v-else-if="summary">
      <div class="grid grid-cols-1 lg:grid-cols-3 gap-3">
        <div
          class="bg-surface-elevated rounded border border-border-default p-3 flex flex-col gap-1.5 min-w-0"
        >
          <h4 class="text-sm font-semibold text-value-positive">
            Loot from your kills
          </h4>
          <p class="text-[11px] text-text-secondary">
            Items picked up from enemies you killed this session.
          </p>
          <EmptyState
            v-if="killLootRows.length === 0"
            variant="compact"
            primary="No loot from your kills yet."
          />
          <div v-else class="flex flex-col gap-1.5 max-h-48 overflow-y-auto">
            <div
              v-for="row in killLootRows"
              :key="row.itemName"
              class="flex flex-col gap-0.5"
            >
              <div class="flex items-baseline justify-between gap-2">
                <ItemInline :reference="row.itemName" :show-icon="false" />
                <span
                  class="text-value-positive tabular-nums text-sm whitespace-nowrap"
                  >×{{ row.quantity }}</span
                >
              </div>
              <span class="text-[11px] text-text-secondary">{{
                row.detail
              }}</span>
            </div>
          </div>
        </div>

        <div
          class="bg-surface-elevated rounded border border-border-default p-3 flex flex-col gap-1.5 min-w-0"
        >
          <h4 class="text-sm font-semibold text-accent-gold">
            Loot not tied to a session kill
          </h4>
          <p class="text-[11px] text-text-secondary">
            Loot picked up this session that couldn't be matched to one of your
            session kills — for example group kills, kills the game didn't
            record, or kills from before the session started.
          </p>
          <EmptyState
            v-if="unmatchedLootRows.length === 0"
            variant="compact"
            primary="No unmatched loot this session."
          />
          <div v-else class="flex flex-col gap-1.5 max-h-48 overflow-y-auto">
            <div
              v-for="row in unmatchedLootRows"
              :key="row.itemName"
              class="flex flex-col gap-0.5"
            >
              <div class="flex items-baseline justify-between gap-2">
                <ItemInline :reference="row.itemName" :show-icon="false" />
                <span
                  class="text-accent-gold tabular-nums text-sm whitespace-nowrap"
                  >×{{ row.quantity }}</span
                >
              </div>
              <span class="text-[11px] text-text-secondary">{{
                row.detail
              }}</span>
            </div>
          </div>
        </div>

        <div
          class="bg-surface-elevated rounded border border-border-default p-3 flex flex-col gap-1.5 min-w-0"
        >
          <h4 class="text-sm font-semibold text-text-secondary">
            Kills with no matched loot
          </h4>
          <p class="text-[11px] text-text-secondary">
            Kills this session with no loot matched to them.
            <template v-if="diedSoonAfterKills > 0">
              {{ diedSoonAfterKills }} kill{{
                diedSoonAfterKills === 1 ? "" : "s"
              }}
              excluded because you died within 5 minutes.
            </template>
          </p>
          <EmptyState
            v-if="noMatchedLootRows.length === 0"
            variant="compact"
            primary="No kills without matched loot to show."
          />
          <div v-else class="flex flex-col gap-1.5 max-h-48 overflow-y-auto">
            <div
              v-for="row in noMatchedLootRows"
              :key="row.key"
              class="flex flex-col gap-0.5"
            >
              <div class="flex items-baseline justify-between gap-2">
                <EnemyInline :reference="row.enemyName" />
                <span
                  class="text-text-secondary text-[11px] whitespace-nowrap"
                  >{{ row.killedAt }}</span
                >
              </div>
              <span class="text-[11px] text-text-secondary"
                >No matched loot</span
              >
            </div>
          </div>
        </div>
      </div>
    </template>
    <div v-else-if="!error" class="text-xs text-text-secondary">
      Waiting for an active character and server…
    </div>
  </section>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useCombatStore } from "../../stores/combatStore";
import { useSettingsStore } from "../../stores/settingsStore";
import {
  isReplayChatStatusEvent,
  type ChatStatusEvent,
  type ReplayChatStatusEnvelope,
} from "../../stores/gameStateStore";
import { buildCombatSessionWindow } from "../../composables/combatSessionWindow";
import { useLatestRequest } from "../../composables/useLatestRequest";
import { formatAnyTimestamp } from "../../composables/useTimestamp";
import type { CombatSessionSummary } from "../../types/combat";
import ItemInline from "../Shared/Item/ItemInline.vue";
import EnemyInline from "../Shared/Enemy/EnemyInline.vue";
import EmptyState from "../Shared/EmptyState.vue";

const props = withDefaults(defineProps<{ active?: boolean }>(), {
  active: true,
});
const isActive = computed(() => props.active !== false);

const combat = useCombatStore();
const settings = useSettingsStore();
const summary = ref<CombatSessionSummary | null>(null);
const { loading, error, run, invalidate } = useLatestRequest();

let inactiveDirty = false;
let disposed = false;
let unlisteners: UnlistenFn[] = [];

function identity() {
  const character = settings.settings.activeCharacterName;
  const server = settings.settings.activeServerName;
  if (!character || !server) return null;
  return { character, server };
}

function identityKey(): string {
  const id = identity();
  return id ? `${id.character}@${id.server}` : "";
}

async function reload() {
  const startedAt = combat.startedAt;
  const id = identity();
  const window = buildCombatSessionWindow(startedAt, new Date());
  if (!startedAt || !id || !window) {
    invalidate();
    summary.value = null;
    return;
  }
  const queryKey = `${id.character}@${id.server}`;
  await run(
    async (request) => {
      const result = await invoke<CombatSessionSummary>(
        "get_combat_session_summary",
        {
          characterName: id.character,
          serverName: id.server,
          startTs: window.startTs,
          endTs: window.endTs,
        },
      );
      if (!request.isCurrent()) return;
      if (combat.startedAt !== startedAt || identityKey() !== queryKey) return;
      request.install(summary, result);
    },
    { errorPrefix: "Couldn't load session loot" },
  );
}

function requestReload() {
  if (!isActive.value) {
    inactiveDirty = true;
    return;
  }
  void reload();
}

const totalKills = computed(() => summary.value?.total_kills ?? 0);
const killsWithLoot = computed(() => summary.value?.kills_with_loot ?? 0);
const killsWithoutLoot = computed(() => summary.value?.kills_without_loot ?? 0);
const diedSoonAfterKills = computed(() => summary.value?.vetoed_kills ?? 0);
const unmatchedDropCount = computed(() =>
  (summary.value?.unattributed_receipts ?? []).reduce(
    (sum, row) => sum + row.receipts,
    0,
  ),
);

function dropLabel(count: number): string {
  return `${count} drop${count === 1 ? "" : "s"}`;
}

function killLabel(count: number): string {
  return `${count} kill${count === 1 ? "" : "s"}`;
}

const killLootRows = computed(() =>
  (summary.value?.attributed_loot ?? []).map((row) => ({
    itemName: row.item_name,
    quantity: row.quantity.toLocaleString(),
    detail: `${dropLabel(row.receipts)} · ${killLabel(row.kills)}`,
  })),
);

const unmatchedLootRows = computed(() =>
  (summary.value?.unattributed_receipts ?? []).map((row) => ({
    itemName: row.item_name,
    quantity: row.quantity.toLocaleString(),
    detail: dropLabel(row.receipts),
  })),
);

const noMatchedLootRows = computed(() =>
  (summary.value?.lootless_kills ?? []).map((kill, index) => ({
    key: `${kill.killed_at}-${kill.enemy_name}-${index}`,
    enemyName: kill.enemy_name,
    killedAt: formatAnyTimestamp(kill.killed_at),
  })),
);

watch(
  [() => combat.startedAt, () => identityKey()],
  () => {
    summary.value = null;
    invalidate();
    requestReload();
  },
  { immediate: true },
);

watch(isActive, (active) => {
  if (active && inactiveDirty) {
    inactiveDirty = false;
    void reload();
  }
});

onMounted(async () => {
  const offs = await Promise.all([
    listen("enemy-killed", () => requestReload()),
    listen("character-death", () => requestReload()),
    // Producer contract: emitted only when a JSON AddItem receipt actually
    // inserted a ledger row or stamped an existing English twin (no replay or
    // no-op emits), so no replay-envelope filtering is needed here.
    listen("loot-receipt-updated", () => requestReload()),
    listen<ChatStatusEvent | ReplayChatStatusEnvelope>(
      "chat-status-event",
      (event) => {
        if (isReplayChatStatusEvent(event.payload)) return;
        const kind = (event.payload as { kind: string }).kind;
        if (kind === "ItemGained") requestReload();
      },
    ),
  ]);
  if (disposed) {
    offs.forEach((off) => off());
    return;
  }
  unlisteners = offs;
});

onBeforeUnmount(() => {
  disposed = true;
  unlisteners.forEach((off) => off());
  invalidate();
});
</script>
