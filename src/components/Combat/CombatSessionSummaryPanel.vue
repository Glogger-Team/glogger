<template>
  <div
    v-if="combat.startedAt"
    class="flex flex-col gap-2 border-t border-border-default pt-3"
  >
    <div class="flex items-baseline justify-between gap-2 flex-wrap">
      <h3 class="section-heading">Loot attribution (this session)</h3>
      <span class="text-[11px] text-text-dim italic">
        Only receipts matching a session kill are attributed; unmatched receipts
        and lootless kills stay separate.
      </span>
    </div>

    <div class="flex gap-6 flex-wrap text-center">
      <div>
        <div class="text-[0.65rem] text-text-muted uppercase tracking-wide">
          Kills
        </div>
        <div class="text-lg font-bold text-text-primary">
          {{ totalKills }}
        </div>
      </div>
      <div>
        <div class="text-[0.65rem] text-text-muted uppercase tracking-wide">
          With loot
        </div>
        <div class="text-lg font-bold text-[#7ec87e]">
          {{ killsWithLoot }}
        </div>
      </div>
      <div>
        <div class="text-[0.65rem] text-text-muted uppercase tracking-wide">
          Nothing attributed
        </div>
        <div class="text-lg font-bold text-text-primary">
          {{ killsWithoutLoot }}
        </div>
      </div>
      <div>
        <div class="text-[0.65rem] text-text-muted uppercase tracking-wide">
          Death-vetoed
        </div>
        <div class="text-lg font-bold text-text-muted">{{ vetoedKills }}</div>
      </div>
      <div>
        <div class="text-[0.65rem] text-text-muted uppercase tracking-wide">
          Unattributed receipts
        </div>
        <div class="text-lg font-bold text-accent-gold">
          {{ unattributedReceiptCount }}
        </div>
      </div>
    </div>

    <div v-if="error" class="text-[#c87e7e] text-sm">{{ error }}</div>
    <div v-if="loading && !summary" class="text-xs text-text-dim italic">
      Reading this session…
    </div>
    <template v-else-if="summary">
      <div class="grid grid-cols-1 md:grid-cols-3 gap-3">
        <div
          class="bg-surface-elevated rounded border border-border-default p-3 flex flex-col gap-1.5 min-w-0"
        >
          <h4 class="text-xs font-semibold text-[#7ec87e]">Attributed loot</h4>
          <p class="text-[11px] text-text-dim">
            Receipts joined to a session kill on identity, corpse id and the
            30-minute window.
          </p>
          <div
            v-if="attributedRows.length === 0"
            class="text-xs text-text-dim italic"
          >
            No loot matched a session kill.
          </div>
          <div v-else class="flex flex-col gap-1.5 max-h-48 overflow-y-auto">
            <div
              v-for="row in attributedRows"
              :key="row.itemName"
              class="flex flex-col gap-0.5"
            >
              <div class="flex items-baseline justify-between gap-2">
                <ItemInline :reference="row.itemName" :show-icon="false" />
                <span
                  class="text-[#7ec87e] tabular-nums text-sm whitespace-nowrap"
                  >×{{ row.quantity }}</span
                >
              </div>
              <span class="text-[11px] text-text-dim">{{ row.detail }}</span>
            </div>
          </div>
        </div>

        <div
          class="bg-surface-elevated rounded border border-border-default p-3 flex flex-col gap-1.5 min-w-0"
        >
          <h4 class="text-xs font-semibold text-accent-gold">
            Unattributed receipts
          </h4>
          <p class="text-[11px] text-text-dim">
            Loot receipts with no matching session kill (unknown corpse, group
            kill, or older kill) — never folded into a kill.
          </p>
          <div
            v-if="unattributedRows.length === 0"
            class="text-xs text-text-dim italic"
          >
            None.
          </div>
          <div v-else class="flex flex-col gap-1.5 max-h-48 overflow-y-auto">
            <div
              v-for="row in unattributedRows"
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
              <span class="text-[11px] text-text-dim">{{ row.detail }}</span>
            </div>
          </div>
        </div>

        <div
          class="bg-surface-elevated rounded border border-border-default p-3 flex flex-col gap-1.5 min-w-0"
        >
          <h4 class="text-xs font-semibold text-text-secondary">
            Kills with nothing attributed
          </h4>
          <p class="text-[11px] text-text-dim">
            Lootless session kills not excluded by a player-death veto.
            <template v-if="vetoedKills > 0">
              {{ vetoedKills }} lootless kill{{ vetoedKills === 1 ? "" : "s" }}
              excluded after a death within 5 minutes.
            </template>
          </p>
          <div
            v-if="lootlessRows.length === 0"
            class="text-xs text-text-dim italic"
          >
            None.
          </div>
          <div v-else class="flex flex-col gap-1.5 max-h-48 overflow-y-auto">
            <div
              v-for="row in lootlessRows"
              :key="row.key"
              class="flex flex-col gap-0.5"
            >
              <div class="flex items-baseline justify-between gap-2">
                <EnemyInline :reference="row.enemyName" />
                <span class="text-text-muted text-[11px] whitespace-nowrap">{{
                  row.killedAt
                }}</span>
              </div>
              <span class="text-[11px] text-text-dim">No loot recorded</span>
            </div>
          </div>
        </div>
      </div>
    </template>
    <div v-else-if="!error" class="text-xs text-text-dim italic">
      Waiting for an active character and server…
    </div>
  </div>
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
  await run(async (request) => {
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
  });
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
const vetoedKills = computed(() => summary.value?.vetoed_kills ?? 0);
const unattributedReceiptCount = computed(() =>
  (summary.value?.unattributed_receipts ?? []).reduce(
    (sum, receipt) => sum + receipt.receipts,
    0,
  ),
);

function receiptLabel(count: number): string {
  return `${count} receipt${count === 1 ? "" : "s"}`;
}

function killLabel(count: number): string {
  return `${count} kill${count === 1 ? "" : "s"}`;
}

const attributedRows = computed(() =>
  (summary.value?.attributed_loot ?? []).map((item) => ({
    itemName: item.item_name,
    quantity: item.quantity.toLocaleString(),
    detail: `${receiptLabel(item.receipts)} · ${killLabel(item.kills)}`,
  })),
);

const unattributedRows = computed(() =>
  (summary.value?.unattributed_receipts ?? []).map((item) => ({
    itemName: item.item_name,
    quantity: item.quantity.toLocaleString(),
    detail: receiptLabel(item.receipts),
  })),
);

const lootlessRows = computed(() =>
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
