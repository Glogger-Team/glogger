<template>
  <div class="flex flex-col gap-4 h-full min-h-0 overflow-y-auto">
    <header class="flex flex-col gap-1">
      <h2 class="screen-title">Combat</h2>
      <p class="text-xs text-text-secondary">
        Live session combat stats. Historic drop rates live under Economics →
        Farming → Database.
      </p>
    </header>

    <div v-if="!hasCombat && combat.baselineLoaded" class="flex-1 min-h-0">
      <EmptyState
        variant="panel"
        primary="No combat recorded yet."
        secondary="Turn on chat log watching and start fighting — kills, deaths, damage taken, and XP will show up here automatically."
      />
    </div>

    <template v-else>
      <!-- Header: live-since, elapsed, rates, reset -->
      <section class="card p-3 flex flex-col gap-2 min-w-0">
        <div class="flex items-center justify-between gap-3 flex-wrap">
          <div class="flex items-baseline gap-2 flex-wrap">
            <h3 class="section-heading">Live session</h3>
            <span
              v-if="combat.startedAt"
              class="text-[11px] text-text-secondary tabular-nums"
              >Started {{ formatTs(combat.startedAt) }} ·
              {{ elapsed }} elapsed</span
            >
            <span v-else class="text-[11px] text-text-secondary"
              >Waiting for first combat event…</span
            >
          </div>
          <div class="flex items-center gap-3 flex-wrap">
            <span class="text-[11px] text-text-secondary tabular-nums">
              {{ combat.killsPerHour }} kills/hr · {{ combat.xpPerHour }} XP/hr
            </span>
            <button
              type="button"
              @click="resetSession"
              title="Clears this session's kills, XP, damage taken, Combat Wisdom, and event log; lifetime history is kept."
              class="btn btn-secondary text-xs focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
            >
              Reset session
            </button>
          </div>
        </div>

        <div class="grid grid-cols-2 lg:grid-cols-4 gap-3">
          <div class="flex flex-col gap-0.5 min-w-0">
            <span
              class="text-[11px] uppercase tracking-wide text-text-secondary"
              >Kills</span
            >
            <span
              class="text-lg font-bold tabular-nums leading-tight text-text-primary"
              >{{ combat.liveKills }}</span
            >
            <span class="text-[11px] text-text-secondary"
              >{{ combat.lifetimeKills }} lifetime</span
            >
          </div>
          <div class="flex flex-col gap-0.5 min-w-0">
            <span
              class="text-[11px] uppercase tracking-wide text-text-secondary"
              >Deaths</span
            >
            <span
              class="text-lg font-bold tabular-nums leading-tight text-text-primary"
              >{{ deathStore.totalDeaths }}</span
            >
            <span class="text-[11px] text-text-secondary">all time</span>
          </div>
          <div class="flex flex-col gap-0.5 min-w-0">
            <span
              class="text-[11px] uppercase tracking-wide text-text-secondary"
              >XP gained</span
            >
            <span
              class="text-lg font-bold tabular-nums leading-tight text-value-positive"
              >{{ combat.liveXp.toLocaleString() }}</span
            >
            <span class="text-[11px] text-text-secondary">this session</span>
          </div>
          <div class="flex flex-col gap-0.5 min-w-0">
            <span
              class="text-[11px] uppercase tracking-wide text-text-secondary"
              >Combat Wisdom</span
            >
            <span
              class="text-lg font-bold tabular-nums leading-tight text-accent-gold"
              >{{ gameState.combatWisdomSession.total.toLocaleString() }}</span
            >
            <span class="text-[11px] text-text-secondary">this session</span>
          </div>
        </div>
      </section>

      <!-- Live non-fatal incoming damage (live chat-combat stream only; no history) -->
      <section class="card p-3 flex flex-col gap-2 min-w-0">
        <h3 class="section-heading">Damage taken</h3>
        <p class="text-xs text-text-secondary">
          {{ LIVE_DAMAGE_SCOPE_NOTE }}
        </p>
        <div class="grid grid-cols-2 lg:grid-cols-4 gap-3">
          <div class="flex flex-col gap-0.5 min-w-0">
            <span
              class="text-[11px] uppercase tracking-wide text-text-secondary"
              >Hits</span
            >
            <span
              class="text-lg font-bold tabular-nums leading-tight text-text-primary"
              >{{ combat.damageTotals.hits }}</span
            >
          </div>
          <div class="flex flex-col gap-0.5 min-w-0">
            <span
              class="text-[11px] uppercase tracking-wide text-text-secondary"
              >Health damage</span
            >
            <span
              class="text-lg font-bold tabular-nums leading-tight text-value-negative"
              >{{ combat.damageTotals.health.toLocaleString() }}</span
            >
          </div>
          <div class="flex flex-col gap-0.5 min-w-0">
            <span
              class="text-[11px] uppercase tracking-wide text-text-secondary"
              >Armor damage</span
            >
            <span
              class="text-lg font-bold tabular-nums leading-tight text-text-secondary"
              >{{ combat.damageTotals.armor.toLocaleString() }}</span
            >
          </div>
          <div class="flex flex-col gap-0.5 min-w-0">
            <span
              class="text-[11px] uppercase tracking-wide text-text-secondary"
              >Crit hits</span
            >
            <span
              class="text-lg font-bold tabular-nums leading-tight text-accent-gold"
              >{{ combat.damageTotals.crits }}</span
            >
          </div>
        </div>
        <div v-if="damageRows.length === 0" class="text-xs text-text-secondary">
          {{ damageEmptyMessage }}
        </div>
        <div v-else class="flex flex-col gap-0.5 max-h-64 overflow-y-auto">
          <div
            v-for="row in damageRows"
            :key="row.key"
            class="flex items-baseline gap-2 text-xs"
          >
            <span class="text-text-secondary tabular-nums whitespace-nowrap">{{
              row.timestamp
            }}</span>
            <EnemyInline :reference="row.attacker" />
            <AbilityInline :reference="row.ability" :show-icon="false" />
            <span class="text-value-negative tabular-nums">{{
              row.amount
            }}</span>
            <span v-if="row.isCrit" class="text-accent-gold font-semibold"
              >CRIT</span
            >
          </div>
        </div>
      </section>

      <!-- Live session loot summary (hidden until startedAt exists) -->
      <CombatSessionSummaryPanel :active="active" />

      <!-- Kills by enemy + XP by skill -->
      <div
        v-if="combat.killRows.length > 0 || combat.xpRows.length > 0"
        :class="[
          'items-start',
          combat.killRows.length > 0 && combat.xpRows.length > 0
            ? 'grid grid-cols-1 lg:grid-cols-2 gap-4'
            : 'flex flex-col gap-4',
        ]"
      >
        <section
          v-if="combat.killRows.length > 0"
          class="card p-3 flex flex-col gap-2 min-w-0"
        >
          <div class="flex items-baseline justify-between gap-2">
            <h3 class="section-heading">Kills by enemy</h3>
            <span class="text-[11px] text-text-secondary">This session</span>
          </div>
          <div class="overflow-auto max-h-64">
            <DataTable
              :columns="killColumns"
              :rows="combat.killRows as unknown as Record<string, unknown>[]"
              :row-key="(row) => String(row.name)"
              compact
              size="sm"
            >
              <template #cell-name="{ row }">
                <EnemyInline :reference="String(row.name)" />
              </template>
              <template #cell-topAbility="{ row }">
                <AbilityInline
                  v-if="row.topAbility"
                  :reference="String(row.topAbility)"
                  :show-icon="false"
                /><span v-else class="text-text-secondary">--</span>
              </template>
              <template #cell-lastSeen="{ row }">
                <span class="text-text-secondary text-xs whitespace-nowrap">{{
                  formatTs(String(row.lastSeen))
                }}</span>
              </template>
            </DataTable>
          </div>
        </section>

        <section
          v-if="combat.xpRows.length > 0"
          class="card p-3 flex flex-col gap-2 min-w-0"
        >
          <div class="flex items-baseline justify-between gap-2">
            <h3 class="section-heading">XP by skill</h3>
            <span class="text-[11px] text-text-secondary">This session</span>
          </div>
          <div class="overflow-auto max-h-64">
            <DataTable
              :columns="xpColumns"
              :rows="combat.xpRows as unknown as Record<string, unknown>[]"
              :row-key="(row) => String(row.skill)"
              compact
              size="sm"
            >
              <template #cell-skill="{ row }">
                <SkillInline :reference="String(row.skill)" />
              </template>
              <template #cell-gained="{ row }">
                <span class="text-value-positive tabular-nums">{{
                  (row.gained as number).toLocaleString()
                }}</span>
              </template>
              <template #cell-prodigy="{ row }">
                <span class="text-text-secondary tabular-nums">{{
                  (row.prodigy as number).toLocaleString()
                }}</span>
              </template>
              <template #cell-levels="{ row }">
                <span class="text-text-secondary tabular-nums">{{
                  formatLevelUps(
                    row.levels as number,
                    row.lastLevel as number | null,
                  )
                }}</span>
              </template>
            </DataTable>
          </div>
        </section>
      </div>

      <!-- Recent deaths + Combat Wisdom -->
      <div
        v-if="
          deathStore.deaths.length > 0 ||
          combat.startedAt ||
          gameState.combatWisdomSession.earns.length > 0
        "
        :class="[
          'items-start',
          deathStore.deaths.length > 0 &&
          (combat.startedAt || gameState.combatWisdomSession.earns.length > 0)
            ? 'grid grid-cols-1 lg:grid-cols-2 gap-4'
            : 'flex flex-col gap-4',
        ]"
      >
        <section
          v-if="deathStore.deaths.length > 0"
          class="card p-3 flex flex-col gap-2 min-w-0"
        >
          <div class="flex items-baseline justify-between gap-2">
            <h3 class="section-heading">Recent deaths</h3>
            <span class="text-[11px] text-text-secondary tabular-nums"
              >{{ deathStore.totalDeaths }} total</span
            >
          </div>
          <div class="overflow-auto max-h-64">
            <DataTable
              :columns="deathColumns"
              :rows="deathRows as unknown as Record<string, unknown>[]"
              :row-key="(row) => String(row.id)"
              compact
              size="sm"
            >
              <template #cell-died_at="{ row }">
                <span class="text-text-secondary text-xs whitespace-nowrap">{{
                  formatTs(String(row.died_at))
                }}</span>
              </template>
              <template #cell-killer_name="{ row }">
                <EnemyInline :reference="String(row.killer_name)" />
              </template>
              <template #cell-killing_ability="{ row }">
                <AbilityInline
                  :reference="String(row.killing_ability)"
                  :show-icon="false"
                />
              </template>
            </DataTable>
          </div>
        </section>

        <section
          v-if="
            combat.startedAt || gameState.combatWisdomSession.earns.length > 0
          "
          class="card p-3 flex flex-col gap-2 min-w-0"
        >
          <div class="flex items-baseline justify-between gap-2">
            <h3 class="section-heading">Combat Wisdom earned</h3>
            <span class="text-[11px] text-text-secondary">This session</span>
          </div>
          <div
            v-if="gameState.combatWisdomSession.earns.length === 0"
            class="text-xs text-text-secondary"
          >
            No Combat Wisdom earned this session.
          </div>
          <div v-else class="flex flex-col gap-1">
            <div
              v-for="(e, i) in gameState.combatWisdomSession.earns"
              :key="i"
              class="flex items-baseline justify-between gap-2 text-sm"
            >
              <span class="text-text-primary truncate"
                >{{ e.name ?? "Prodigy Level"
                }}<span v-if="e.zone" class="text-text-secondary text-[11px]">
                  ({{ e.zone }})</span
                ></span
              >
              <span class="text-accent-gold tabular-nums whitespace-nowrap"
                >+{{ e.amount }}</span
              >
            </div>
          </div>
        </section>
      </div>

      <!-- Event log -->
      <section class="card p-3 flex flex-col gap-2 min-w-0">
        <div class="flex items-center justify-between gap-2 flex-wrap">
          <h3 class="section-heading">Event log</h3>
          <div class="flex items-center gap-1 flex-wrap">
            <button
              v-for="opt in filterOptions"
              :key="opt.value"
              type="button"
              :aria-pressed="logFilter === opt.value"
              @click="logFilter = opt.value"
              :class="[
                'px-2 py-1 text-xs rounded font-medium cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60',
                logFilter === opt.value
                  ? 'bg-surface-elevated text-accent-gold'
                  : 'text-text-secondary hover:text-text-primary',
              ]"
            >
              {{ opt.label }}
            </button>
          </div>
        </div>
        <div
          v-if="filteredLog.length === 0"
          class="text-xs text-text-secondary"
        >
          {{ filteredLogEmptyMessage }}
        </div>
        <div v-else class="flex flex-col gap-0.5 max-h-64 overflow-y-auto">
          <div
            v-for="(entry, i) in filteredLog"
            :key="i"
            class="flex items-baseline gap-2 text-xs"
          >
            <span class="text-text-secondary tabular-nums whitespace-nowrap">{{
              formatTs(entry.timestamp)
            }}</span>
            <span :class="kindClass(entry.kind)">{{ entry.label }}</span>
            <span v-if="entry.detail" class="text-text-secondary">{{
              entry.detail
            }}</span>
          </div>
        </div>
      </section>
    </template>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted } from "vue";
import { useCombatStore } from "../../stores/combatStore";
import { useDeathStore } from "../../stores/deathStore";
import { useGameStateStore } from "../../stores/gameStateStore";
import { formatAnyTimestamp as formatTs } from "../../composables/useTimestamp";
import type { CombatLogKind } from "../../types/combat";
import {
  formatDamageAmount,
  liveDamageEmptyMessage,
  LIVE_DAMAGE_SCOPE_NOTE,
} from "../../composables/combatLiveDamage";
import DataTable, { type ColumnDef } from "../Shared/DataTable.vue";
import EmptyState from "../Shared/EmptyState.vue";
import EnemyInline from "../Shared/Enemy/EnemyInline.vue";
import AbilityInline from "../Shared/Ability/AbilityInline.vue";
import SkillInline from "../Shared/Skill/SkillInline.vue";
import CombatSessionSummaryPanel from "./CombatSessionSummaryPanel.vue";

withDefaults(defineProps<{ active?: boolean }>(), { active: true });

const killColumns: ColumnDef[] = [
  { key: "name", label: "Enemy" },
  { key: "live", label: "Session", numeric: true },
  { key: "lifetime", label: "Lifetime", numeric: true },
  { key: "topAbility", label: "Top killing ability" },
  { key: "lastSeen", label: "Last seen" },
];

const xpColumns: ColumnDef[] = [
  { key: "skill", label: "Skill" },
  { key: "gained", label: "XP gained", numeric: true },
  { key: "prodigy", label: "Prodigy XP", numeric: true },
  { key: "levels", label: "Level ups", numeric: true },
];

const deathColumns: ColumnDef[] = [
  { key: "died_at", label: "Time" },
  { key: "killer_name", label: "Killed by" },
  { key: "killing_ability", label: "Ability" },
];

const combat = useCombatStore();
const deathStore = useDeathStore();
const gameState = useGameStateStore();

type LogFilter = "all" | CombatLogKind;
const logFilter = ref<LogFilter>("all");
const filterOptions: Array<{ value: LogFilter; label: string }> = [
  { value: "all", label: "All" },
  { value: "kill", label: "Kills" },
  { value: "death", label: "Deaths" },
  { value: "level", label: "Levels" },
  { value: "wisdom", label: "Wisdom" },
];

const hasCombat = computed(
  () =>
    combat.lifetimeKills > 0 ||
    combat.liveXp > 0 ||
    combat.log.length > 0 ||
    combat.damageLog.length > 0 ||
    deathStore.totalDeaths > 0 ||
    gameState.combatWisdomSession.total > 0,
);

const damageRows = computed(() =>
  combat.damageLog.map((hit, index) => ({
    key: `${hit.timestamp}-${hit.attacker_entity_id}-${index}`,
    timestamp: formatTs(hit.timestamp),
    attacker: hit.attacker_name,
    ability: hit.ability_name,
    amount: formatDamageAmount(hit.health_damage, hit.armor_damage),
    isCrit: hit.is_crit,
  })),
);

const damageEmptyMessage = computed(() =>
  liveDamageEmptyMessage(Boolean(combat.startedAt)),
);

const filteredLog = computed(() =>
  logFilter.value === "all"
    ? combat.log
    : combat.log.filter((e) => e.kind === logFilter.value),
);

const filteredLogEmptyMessage = computed(() => {
  switch (logFilter.value) {
    case "kill":
      return "No kills logged this session.";
    case "death":
      return "No deaths logged this session.";
    case "level":
      return "No level-ups logged this session.";
    case "wisdom":
      return "No Combat Wisdom earned this session.";
    default:
      return "No events yet — fight something with chat log watching on.";
  }
});

function resetSession() {
  combat.reset();
  gameState.resetCombatWisdomSession();
}

const deathRows = computed(() => deathStore.deaths.slice(0, 20));

function formatLevelUps(levels: number, lastLevel: number | null): string {
  if (levels === 0) return "--";
  return lastLevel != null ? `${levels} → Lv ${lastLevel}` : String(levels);
}

function kindClass(kind: CombatLogKind): string {
  switch (kind) {
    case "kill":
      return "text-text-primary";
    case "death":
      return "text-value-negative";
    case "level":
      return "text-value-positive";
    case "wisdom":
      return "text-accent-gold";
  }
}

// Live elapsed clock (1s tick, same pattern as the frozen farming timer).
const now = ref(Date.now());
let timer: ReturnType<typeof setInterval> | undefined;
const elapsed = computed(() => {
  if (!combat.startedAt) return "—";
  // Backend chat stamps are UTC "YYYY-MM-DD HH:MM:SS" — see combatStore.elapsedHours.
  const secs = Math.max(
    0,
    Math.floor(
      (now.value - Date.parse(combat.startedAt.replace(" ", "T") + "Z")) / 1000,
    ),
  );
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = secs % 60;
  return h > 0 ? `${h}h ${m}m` : m > 0 ? `${m}m ${s}s` : `${s}s`;
});

onMounted(() => {
  void combat.loadHistoricBaseline();
  if (!deathStore.loaded) void deathStore.loadDeaths();
  void gameState.fetchCombatWisdomMonsters();
  timer = setInterval(() => {
    now.value = Date.now();
  }, 1000);
});

onUnmounted(() => {
  if (timer) clearInterval(timer);
});
</script>
