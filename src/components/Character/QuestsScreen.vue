<template>
  <div class="flex flex-col gap-3 h-full overflow-hidden">
    <!-- Header: character + tab bar -->
    <div v-if="hasSnapshot" class="flex flex-col gap-2 shrink-0">
      <div class="flex items-center gap-3">
        <span class="text-sm text-text-primary font-semibold">
          {{ settingsStore.settings.activeCharacterName ?? "Character" }}
        </span>
        <span
          v-if="settingsStore.settings.activeServerName"
          class="text-xs text-text-muted"
        >
          {{ settingsStore.settings.activeServerName }}
        </span>
      </div>

      <!-- Tabs -->
      <div class="flex items-center gap-2 flex-wrap">
        <button
          v-for="tab in tabs"
          :key="tab.key"
          :title="
            tab.key === 'turn_ins'
              ? 'Count follows the selected mode; the filter affects rows only'
              : undefined
          "
          :class="[
            'text-xs px-3 py-1 rounded border cursor-pointer transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60',
            activeTab === tab.key
              ? 'bg-accent-gold/20 border-accent-gold/40 text-accent-gold'
              : 'bg-transparent border-border-light text-text-muted hover:text-text-primary',
          ]"
          @click="selectTab(tab.key)"
        >
          {{ tab.label }} ({{ tab.count }})
        </button>
      </div>
    </div>

    <!-- Empty / loading states -->
    <EmptyState
      v-if="!hasSnapshot && !characterStore.loading"
      primary="No character data loaded."
      secondary="Import a character report to see your quests."
    />

    <EmptyState
      v-else-if="characterStore.loading || loading"
      primary="Loading quest data..."
      secondary="Resolving quest details from game data."
    />

    <!-- Two-panel layout -->
    <div v-else class="flex flex-col gap-2 flex-1 min-h-0">
      <!-- Hint when completed-quest data is missing (old export) -->
      <div
        v-if="
          (activeTab === 'completed' ||
            activeTab === 'uncompleted' ||
            activeTab === 'repeatables') &&
          completedKeys.length === 0
        "
        class="text-[0.7rem] text-text-secondary italic px-2 py-1 border border-surface-elevated rounded bg-surface-base"
      >
        No completed-quest data in this export. Completed quests are only
        recorded by newer game clients — re-export this character in-game (<span
          class="text-text-secondary"
          >Export Character as JSON in Settings → VIP</span
        >) to populate this.
      </div>
      <div
        v-if="snapshotIdentityMismatch"
        class="text-xs text-text-error px-2 py-1 border border-error/40 rounded bg-surface-base"
      >
        Snapshot {{ characterStore.selectedSnapshot?.character_name }} on
        {{ characterStore.selectedSnapshot?.server_name }} differs from active
        {{
          settingsStore.settings.activeCharacterName ?? "no active character"
        }}
        on {{ settingsStore.settings.activeServerName ?? "no server" }}. Select
        the matching snapshot in Character, or switch the active character in
        Settings.
      </div>
      <!-- Turn-in readiness: material objectives owned (inventory + storage) -->
      <div
        v-if="!snapshotIdentityMismatch && readinessError"
        class="text-xs text-text-error px-2 py-1 border border-error/40 rounded bg-surface-base"
      >
        Turn-in readiness unavailable: {{ readinessError }}
      </div>
      <div
        v-if="!snapshotIdentityMismatch && craftableError"
        class="text-xs text-text-error px-2 py-1 border border-error/40 rounded bg-surface-base"
      >
        Craftability hint unavailable: {{ craftableError }}
      </div>
      <div
        v-if="!snapshotIdentityMismatch && completionsError"
        class="text-xs text-text-error px-2 py-1 border border-error/40 rounded bg-surface-base"
        role="alert"
      >
        Completion history unavailable: {{ completionsError }}
      </div>
      <div
        v-if="
          !snapshotIdentityMismatch &&
          activeTab !== 'turn_ins' &&
          readyQuestNames.length
        "
        class="text-xs text-text-secondary px-2 py-1 border border-surface-elevated rounded bg-surface-base flex flex-wrap items-center gap-x-2 gap-y-1"
      >
        <span>Turn-in-ready:</span>
        <span
          v-for="q in visibleReadyQuestNames"
          :key="q.key"
          class="text-text-secondary"
          >{{ q.name }}</span
        >
        <button
          v-if="readyQuestNames.length > visibleReadyQuestNames.length"
          type="button"
          class="text-accent-gold cursor-pointer rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
          @click="selectTab('turn_ins')"
        >
          +{{ readyQuestNames.length - visibleReadyQuestNames.length }} more
        </button>
      </div>
      <!-- Multi-item turn-in planner -->
      <div
        v-if="!snapshotIdentityMismatch && activeTab === 'turn_ins'"
        class="flex flex-col gap-2 text-sm px-3 py-2 border border-surface-elevated rounded bg-surface-base flex-1 min-h-0"
      >
        <div class="flex flex-col gap-1.5">
          <div class="flex items-center gap-2 flex-wrap">
            <span class="font-medium text-text-primary">Turn-in planner</span>
            <span class="text-xs text-text-secondary">
              {{ planableVisible }} planable ·
              {{ filteredCandidates.length }} shown
            </span>
          </div>
          <TurnInPlannerControls
            :start-zone="plannerPrefs.startZone"
            :mode="turnInMode"
            :mode-counts="modeCounts"
            :exclude-gather="plannerPrefs.excludeGather"
            :scope="plannerPrefs.scope"
            @update:start-zone="updatePlannerPrefs({ startZone: $event })"
            @update:mode="updatePlannerPrefs({ mode: $event })"
            @update:exclude-gather="
              updatePlannerPrefs({ excludeGather: $event })
            "
            @update:scope="updatePlannerPrefs({ scope: $event })"
          />
          <div class="flex items-center gap-1 flex-wrap">
            <input
              v-model="batchFilter"
              aria-label="Filter turn-in candidates by name"
              placeholder="Filter by name"
              class="flex-1 min-w-40 px-2 py-0.5 bg-surface-dark border border-border-light rounded text-text-primary text-xs focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
            />
            <button
              class="px-2 py-0.5 rounded border border-border-light text-text-secondary cursor-pointer disabled:opacity-40 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
              :disabled="planableVisible === 0"
              title="Selects every planable row in the filtered list"
              @click="selectAllShown"
            >
              Select all planable
            </button>
            <button
              class="px-2 py-0.5 rounded border border-border-light text-text-secondary cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
              @click="clearBatchSelection"
            >
              Clear
            </button>
            <button
              class="px-2 py-0.5 rounded border border-accent-gold/40 text-accent-gold cursor-pointer disabled:opacity-40 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
              :disabled="plannedSelection.length === 0 || batchPlanning"
              @click="planBatchTurnIns"
            >
              {{
                batchPlanning
                  ? "Planning..."
                  : `Plan ${plannedSelection.length} turn-ins`
              }}
            </button>
          </div>
        </div>
        <div class="text-xs text-text-secondary">
          {{ plannerCaption }}
        </div>
        <div v-if="selectionNotice" class="text-xs text-accent-warning">
          {{ selectionNotice }}
        </div>
        <div
          class="grid grid-cols-1 grid-rows-2 md:grid-cols-2 md:grid-rows-1 gap-3 flex-1 min-h-0"
        >
          <div class="flex flex-col gap-2 min-h-0 overflow-y-auto pr-1">
            <div
              v-if="filteredCandidates.length === 0"
              class="text-text-secondary text-xs italic px-1 py-2"
            >
              {{
                batchFilter
                  ? `No routable candidates match "${batchFilter}".`
                  : "No routable quests or work orders to plan."
              }}
            </div>
            <div
              v-for="group in batchGroupRows"
              :key="group.title"
              class="flex flex-col gap-0.5"
            >
              <div class="flex items-start gap-2 flex-wrap">
                <div :class="group.tone">
                  {{ group.title }} ({{ group.rows.length }})
                </div>
                <span class="text-[0.65rem] text-text-secondary">{{
                  group.hint
                }}</span>
              </div>
              <div
                v-for="c in group.rows"
                :key="c.key"
                class="flex items-start gap-1 text-text-secondary"
                :class="{ 'opacity-50': !candidateSelectable(c) }"
              >
                <label
                  :for="`turn-in-${c.key}`"
                  class="flex items-center justify-center w-6 h-6 shrink-0 cursor-pointer"
                >
                  <input
                    :id="`turn-in-${c.key}`"
                    v-model="batchSelection"
                    type="checkbox"
                    :aria-label="c.name"
                    :disabled="!candidateSelectable(c)"
                    :value="c.key"
                    class="accent-accent-gold focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
                  />
                </label>
                <button
                  type="button"
                  class="flex flex-col text-left min-w-0 cursor-pointer rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
                  :class="{ 'text-accent-gold': selectedBatchKey === c.key }"
                  @click="
                    selectedBatchKey = c.key;
                    detailOpen = true;
                  "
                >
                  <span class="truncate">{{ c.name }}</span>
                  <span
                    v-if="c.note"
                    class="text-xs text-text-secondary line-clamp-2"
                    :title="c.note"
                    >{{ c.note }}</span
                  >
                  <span
                    v-if="c.missing.length"
                    class="text-xs text-text-secondary"
                  >
                    {{ c.missing.join(", ") }}
                  </span>
                </button>
              </div>
            </div>
            <div
              v-if="notRoutableCount"
              class="text-[0.65rem] text-text-secondary italic px-1"
            >
              {{ notRoutableCount }} not routable (no item objective or turn-in
              zone) hidden
            </div>
          </div>
          <div
            class="flex flex-col gap-1 min-h-0 overflow-y-auto pl-1 border-l border-surface-elevated"
          >
            <div v-if="!batchRoute" class="text-text-secondary text-xs">
              {{
                batchCandidates.length
                  ? "Select quests or work orders and plan a trip to see the route here."
                  : "No routable quests or work orders to plan."
              }}
            </div>
            <RouteStepsPanel
              v-if="batchRoute"
              :route="batchRoute"
              variant="panel"
            />
          </div>
        </div>
        <div v-if="batchError" class="text-text-error">{{ batchError }}</div>
        <div
          v-if="detailOpen && selectedBatchQuest"
          class="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-8"
          @click.self="detailOpen = false"
        >
          <div
            ref="detailDialogRef"
            tabindex="-1"
            class="w-full max-w-3xl max-h-[80vh] flex flex-col gap-2 p-3 rounded border border-border-default bg-surface-base shadow-xl outline-none"
          >
            <div class="flex items-center justify-between">
              <span class="text-sm text-text-primary">Quest detail</span>
              <button
                type="button"
                class="px-2 py-0.5 rounded border border-border-light text-xs text-text-secondary cursor-pointer hover:text-text-primary focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
                @click="detailOpen = false"
              >
                Close
              </button>
            </div>
            <QuestDetailPanel
              :quest="selectedBatchQuest"
              :skills-by-name="gameState.skillsByName"
              :favor-by-npc="gameState.favorByNpc"
              :turn-in-status="selectedBatchStatus"
              :last-completed-at="lastCompletedAtForQuest(selectedBatchQuest)"
              :completions-loading="completionsLoading"
              :completions-error="completionsError"
              :plan-action="false"
            />
          </div>
        </div>
      </div>
      <!-- Uncompleted work orders backlog (its own layout) -->
      <WorkOrdersTodoPanel
        v-if="activeTab === 'work_orders_todo'"
        :orders="workOrderTodos"
      />
      <!-- Work Orders tab: full-width enriched panel with board grouping -->
      <WorkOrdersPanel v-else-if="activeTab === 'work_orders'" />
      <!-- Repeatable quests: static reuse time + last completion / cooldown state -->
      <div
        v-else-if="activeTab === 'repeatables'"
        class="flex gap-3 flex-1 min-h-0"
      >
        <div class="w-80 shrink-0 flex flex-col min-h-0 gap-2">
          <div
            class="text-[0.7rem] text-text-secondary italic px-2 py-1 border border-surface-elevated rounded bg-surface-base"
          >
            Cooldowns use Chat.log completion timestamps. Quests completed
            before glogger recorded them show no completion time.
          </div>
          <div
            class="overflow-y-auto flex-1 border border-surface-elevated"
            ref="repeatablesRef"
            @keydown="onRepeatablesKeydown"
          >
            <button
              v-for="q in repeatableList"
              :key="q.internal_name"
              type="button"
              data-roving-row
              :tabindex="repeatableTabindex(q.internal_name)"
              :aria-current="
                selectedQuestKey === q.internal_name ? 'true' : undefined
              "
              class="w-full flex flex-col gap-0.5 px-2 py-1.5 cursor-pointer border-b border-surface-dark text-xs text-left hover:bg-surface-row-hover focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent-gold/60"
              :class="{
                'bg-surface-card border-l-2 border-l-accent-gold':
                  selectedQuestKey === q.internal_name,
              }"
              @click="selectQuest(q.internal_name)"
            >
              <div class="flex items-center gap-2 min-w-0">
                <span class="flex-1 text-text-primary/75 truncate">{{
                  getQuestDisplayName(q)
                }}</span>
                <span
                  v-if="completedKeySet.has(q.internal_name)"
                  class="text-[0.65rem] px-1.5 py-0.5 rounded border shrink-0 bg-green-400/20 border-green-400/40 text-green-300"
                >
                  Done
                </span>
                <span
                  v-if="formatReuseTime(q)"
                  class="text-[0.65rem] px-1.5 py-0.5 rounded border shrink-0 bg-purple-400/15 border-purple-400/30 text-purple-300"
                >
                  {{ formatReuseTime(q) }}
                </span>
              </div>
              <div class="flex items-center gap-2 text-[0.65rem] min-w-0">
                <template v-if="completionsError">
                  <span class="text-text-dim italic truncate">
                    Completion history unavailable
                  </span>
                </template>
                <template v-else-if="completionsLoading">
                  <span class="text-text-dim italic truncate">
                    Loading completion history...
                  </span>
                </template>
                <template
                  v-else-if="questCooldownView(q).kind === 'unreadable'"
                >
                  <span class="text-text-dim truncate">
                    Last: unreadable timestamp
                  </span>
                  <span class="ml-auto shrink-0 text-text-secondary">
                    Unknown
                  </span>
                </template>
                <template
                  v-else-if="questCooldownView(q).kind === 'on_cooldown'"
                >
                  <span class="text-text-dim truncate">
                    Last:
                    {{
                      formatQuestTimestamp(
                        questCooldownView(q).lastCompletedAt!,
                      )
                    }}
                  </span>
                  <span class="ml-auto shrink-0 text-amber-300">
                    Cooldown
                    {{
                      formatCooldownRemaining(
                        questCooldownView(q).endsAt!,
                        nowMs,
                      )
                    }}
                  </span>
                </template>
                <template v-else-if="questCooldownView(q).kind === 'ready'">
                  <span class="text-text-dim truncate">
                    Last:
                    {{
                      formatQuestTimestamp(
                        questCooldownView(q).lastCompletedAt!,
                      )
                    }}
                  </span>
                  <span class="ml-auto shrink-0 text-green-300">Ready</span>
                </template>
                <span v-else class="text-text-dim italic">
                  No completion recorded
                </span>
              </div>
            </button>
            <div
              v-if="repeatableList.length === 0"
              class="text-text-secondary text-xs italic p-4 text-center"
            >
              No repeatable quests found in game data.
            </div>
          </div>
        </div>

        <QuestDetailPanel
          :quest="selectedQuest"
          :skills-by-name="gameState.skillsByName"
          :favor-by-npc="gameState.favorByNpc"
          :turn-in-status="selectedTurnInStatus"
          :last-completed-at="selectedQuestLastCompletedAt"
          :route="turnInRoute"
          :route-error="routeError"
          :planning="questRoutePlanning"
          :completions-loading="completionsLoading"
          :completions-error="completionsError"
          @plan-turn-in="planTurnInTrip"
        />
      </div>

      <!-- Quest list + detail (all other tabs) -->
      <div
        v-else-if="activeTab !== 'turn_ins'"
        class="flex gap-3 flex-1 min-h-0"
      >
        <div class="w-80 shrink-0 flex flex-col min-h-0">
          <QuestListPanel
            :quests="currentTabQuests"
            :skills-by-name="gameState.skillsByName"
            :favor-by-npc="gameState.favorByNpc"
            :selected-quest-key="selectedQuestKey"
            :quest-categories="currentTabCategories"
            :ready-keys="readyKeys"
            @select="selectQuest"
          />
        </div>

        <QuestDetailPanel
          :quest="selectedQuest"
          :skills-by-name="gameState.skillsByName"
          :favor-by-npc="gameState.favorByNpc"
          :turn-in-status="selectedTurnInStatus"
          :last-completed-at="selectedQuestLastCompletedAt"
          :route="turnInRoute"
          :route-error="routeError"
          :planning="questRoutePlanning"
          :completions-loading="completionsLoading"
          :completions-error="completionsError"
          @plan-turn-in="planTurnInTrip"
        />
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, nextTick, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCharacterStore } from "../../stores/characterStore";
import { useGameDataStore } from "../../stores/gameDataStore";
import { useGameStateStore } from "../../stores/gameStateStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type { QuestInfo } from "../../types/gameData";
import type { WorkOrderTodo } from "../../types/crafting";
import type {
  QuestTurnInStatus,
  PlannedRoute,
} from "../../types/tripRouter.specta";
import type { QuestLastCompletion } from "../../types/database";
import EmptyState from "../Shared/EmptyState.vue";
import QuestListPanel from "./QuestListPanel.vue";
import QuestDetailPanel from "./QuestDetailPanel.vue";
import WorkOrdersTodoPanel from "./WorkOrdersTodoPanel.vue";
import WorkOrdersPanel from "./WorkOrdersPanel.vue";
import { loadTravelConfig } from "../../composables/useTravelConfig";
import {
  loadTurnInCandidates,
  keysForMode,
  planTurnInBatch as invokeTurnInBatch,
} from "../../composables/useTurnInBatch";
import type {
  TurnInCandidate,
  TurnInMode,
} from "../../composables/useTurnInBatch";
import { resolveZoneKey } from "../../composables/useZoneKeys";
import { useRovingList } from "../../composables/useRovingList";
import { useOverlayEscape } from "../../composables/useOverlayEscape";
import { useTurnInPlannerPrefs } from "../../composables/useTurnInPlannerPrefs";
import TurnInPlannerControls from "../Shared/TurnInPlannerControls.vue";
import {
  getQuestDisplayName,
  formatReuseTime,
  formatQuestTimestamp,
  formatCooldownRemaining,
  getQuestCooldownState,
  isRepeatableQuest,
  mapQuestCompletionsByInternalName,
  parseWorkOrderBoard,
} from "../../utils/questDisplay";

import RouteStepsPanel from "../Shared/RouteStepsPanel.vue";
type TabKey =
  | "active"
  | "work_orders"
  | "work_orders_todo"
  | "turn_ins"
  | "uncompleted"
  | "repeatables"
  | "completed";

const characterStore = useCharacterStore();
const gameData = useGameDataStore();
const gameState = useGameStateStore();
const settingsStore = useSettingsStore();

const selectedQuestKey = ref<string | null>(null);
const activeTab = ref<TabKey>("active");

const hasSnapshot = computed(() => !!characterStore.selectedSnapshot);

// Quest details (names, zones, the Uncompleted set) all come from the CDN quest
// list — show a loading state until it's cached rather than flashing raw keys.
const loading = computed(
  () => hasSnapshot.value && gameData.allQuestsCache.length === 0,
);

// ── Master lookup: internal_name → full CDN quest (avoids N per-quest invokes) ──
const questByName = computed(() => {
  const m = new Map<string, QuestInfo>();
  for (const q of gameData.allQuestsCache) m.set(q.internal_name, q);
  return m;
});

function toQuestInfo(key: string): QuestInfo {
  return (
    questByName.value.get(key) ?? {
      internal_name: key,
      raw: { InternalName: key },
    }
  );
}

function isRepeatable(q: QuestInfo): boolean {
  return isRepeatableQuest(q);
}

// ── Repeatable quest completion / cooldown state (Chat JSON quest_completions) ──
const lastCompletionRows = ref<QuestLastCompletion[]>([]);
const completionsLoading = ref(false);
const completionsError = ref("");
let completionsLoadSeq = 0;
const nowMs = ref(Date.now());
let cooldownNowTimer: ReturnType<typeof setInterval> | null = null;
let questsUnmounted = false;

const lastCompletionsByQuest = computed(() =>
  mapQuestCompletionsByInternalName(
    lastCompletionRows.value,
    gameData.allQuestsCache,
  ),
);

async function loadQuestLastCompletions() {
  const name = settingsStore.settings.activeCharacterName;
  const server = settingsStore.settings.activeServerName;
  if (!name || !server) {
    completionsLoadSeq++;
    completionsLoading.value = false;
    lastCompletionRows.value = [];
    completionsError.value = "";
    return;
  }
  const seq = ++completionsLoadSeq;
  completionsLoading.value = true;
  try {
    const rows = await invoke<QuestLastCompletion[]>(
      "get_quest_last_completions",
      {
        characterName: name,
        serverName: server,
      },
    );
    if (seq !== completionsLoadSeq) return;
    // Guard against identity drift during the await.
    if (
      settingsStore.settings.activeCharacterName !== name ||
      settingsStore.settings.activeServerName !== server
    ) {
      return;
    }
    lastCompletionRows.value = rows;
    completionsError.value = "";
  } catch (e) {
    if (
      seq === completionsLoadSeq &&
      settingsStore.settings.activeCharacterName === name &&
      settingsStore.settings.activeServerName === server
    ) {
      console.warn("[QuestsScreen] Failed to load quest completions:", e);
      // Keep previously loaded same-character rows; the error state suppresses
      // cooldown/"no record" claims until a retry succeeds.
      const message = e instanceof Error ? e.message : String(e);
      completionsError.value = message || "Failed to load completion history";
    }
  } finally {
    if (seq === completionsLoadSeq) completionsLoading.value = false;
  }
}

function questCooldownView(q: QuestInfo): {
  kind: "no_record" | "unreadable" | "ready" | "on_cooldown";
  lastCompletedAt: string | null;
  endsAt: Date | null;
} {
  const last =
    lastCompletionsByQuest.value.get(q.internal_name)?.last_completed_at ??
    null;
  const s = getQuestCooldownState(q, last, nowMs.value);
  if (s.kind === "no_record" || s.kind === "unreadable") {
    return { kind: s.kind, lastCompletedAt: null, endsAt: null };
  }
  return { kind: s.kind, lastCompletedAt: s.lastCompletedAt, endsAt: s.endsAt };
}

watch(
  [
    () => settingsStore.settings.activeCharacterName,
    () => settingsStore.settings.activeServerName,
  ],
  () => {
    lastCompletionRows.value = [];
    completionsError.value = "";
    void loadQuestLastCompletions();
  },
  { immediate: true },
);

watch(
  () => gameData.allQuestsCache.length,
  (len, prev) => {
    if (len > 0 && prev === 0) void loadQuestLastCompletions();
  },
);

// ── Quest keys grouped by the category stored in the character snapshot ────────
const activeKeys = computed(() =>
  characterStore.activeQuests
    .filter((q) => q.category === "active")
    .map((q) => q.quest_key),
);
// A repeatable work order can appear in both the active and completed export
// arrays. Dedupe by key, preferring the active ('work_order') state so it shows
// as available rather than done.
const workOrderRows = computed(() => {
  const byKey = new Map<string, { quest_key: string; category: string }>();
  for (const q of characterStore.activeQuests) {
    if (q.category !== "work_order" && q.category !== "completed_work_order")
      continue;
    const existing = byKey.get(q.quest_key);
    if (!existing || q.category === "work_order") {
      byKey.set(q.quest_key, { quest_key: q.quest_key, category: q.category });
    }
  }
  return Array.from(byKey.values());
});
const completedKeys = computed(() =>
  characterStore.activeQuests
    .filter((q) => q.category === "completed")
    .map((q) => q.quest_key),
);

const activeKeySet = computed(() => new Set(activeKeys.value));
const completedKeySet = computed(() => new Set(completedKeys.value));

// Work-order completion/acceptance sets (separate export arrays from quests).
const completedWorkOrderSet = computed(
  () =>
    new Set(
      workOrderRows.value
        .filter((r) => r.category === "completed_work_order")
        .map((r) => r.quest_key),
    ),
);
const activeWorkOrderSet = computed(
  () =>
    new Set(
      workOrderRows.value
        .filter((r) => r.category === "work_order")
        .map((r) => r.quest_key),
    ),
);

// Uncompleted work-order backlog: every CDN work order for a crafting skill the
// player actually has, minus the ones already completed. "Unknown"-skill orders
// (Fitz-the-Boatman gathering turn-ins) are excluded — they aren't craftable.
// Recipes are resolved later (at project-creation), so this stays cheap.
const workOrderTodos = computed<WorkOrderTodo[]>(() => {
  const completed = completedWorkOrderSet.value;
  const active = activeWorkOrderSet.value;
  const skills = gameState.skillsByName;
  const out: WorkOrderTodo[] = [];
  for (const q of gameData.allQuestsCache) {
    const raw = q.raw;
    const skill = raw?.WorkOrderSkill;
    if (!skill || skill === "Unknown") continue;
    const playerSkill = skills[skill];
    if (!playerSkill || (playerSkill.level ?? 0) < 1) continue; // skill-scoped
    if (completed.has(q.internal_name)) continue; // uncompleted only
    const collect = raw?.Objectives?.find((o) => o.Type === "Collect");
    let industryXp = 0;
    let goldReward = 0;
    for (const rw of raw?.Rewards ?? []) {
      if (rw.T === "SkillXp" && rw.Skill === "Industry")
        industryXp = rw.Xp ?? 0;
      if (rw.T === "WorkOrderCurrency" && rw.Currency === "Gold")
        goldReward = rw.Amount ?? 0;
    }
    const board = parseWorkOrderBoard(raw);
    out.push({
      quest_key: q.internal_name,
      name: raw?.Name ?? q.internal_name,
      craft_skill: skill,
      item_internal_name: collect?.ItemName ?? null,
      quantity: collect?.Number ?? 0,
      industry_xp: industryXp,
      gold_reward: goldReward,
      is_active: active.has(q.internal_name),
      board_npc: board.npc,
      board_location: board.location,
    });
  }
  return out;
});

// Readiness is material-only. Ordinary active quests and accepted work orders
// share the status command and batch planner; work orders route through the
// same Turn-in planner surfaces.
const turnInStatuses = ref<QuestTurnInStatus[]>([]);
const { prefs: plannerPrefs, update: updatePlannerPrefs } =
  useTurnInPlannerPrefs();
const turnInMode = computed<TurnInMode>(() => plannerPrefs.value.mode);
const batchSelection = ref<string[]>([]);
const selectionNotice = ref("");
const batchPlanning = ref(false);
const batchError = ref("");
const batchRoute = ref<PlannedRoute | null>(null);
const batchFilter = ref("");
const batchCandidates = ref<TurnInCandidate[]>([]);
const selectedBatchKey = ref<string | null>(null);
const detailOpen = ref(false);
const detailDialogRef = ref<HTMLElement | null>(null);
// Window-level Esc (shared overlay stack), not a dialog-local keydown: focus
// can leave the dialog and Esc must still close the topmost overlay.
useOverlayEscape(
  () => detailOpen.value,
  () => {
    detailOpen.value = false;
  },
);
watch(detailOpen, (open) => {
  if (open) void nextTick(() => detailDialogRef.value?.focus());
});
const craftableError = ref("");
watch(
  [
    turnInMode,
    () => plannerPrefs.value.scope,
    () => plannerPrefs.value.excludeGather,
  ],
  () => {
    planSeq++;
    const wanted = new Set(
      keysForMode(scopedCandidates.value, turnInMode.value),
    );
    const removed = batchSelection.value.filter((k) => !wanted.has(k)).length;
    batchSelection.value = batchSelection.value.filter((k) => wanted.has(k));
    selectionNotice.value = removed
      ? `${removed} selection${removed === 1 ? "" : "s"} removed (not planable in this mode)`
      : "";
    batchRoute.value = null;
    batchError.value = "";
    batchPlanning.value = false;
  },
);

const snapshotIdentityMismatch = computed(() => {
  const snapshot = characterStore.selectedSnapshot;
  if (!snapshot) return false;
  return (
    snapshot.character_name !== settingsStore.settings.activeCharacterName ||
    snapshot.server_name !== settingsStore.settings.activeServerName
  );
});
const readinessError = ref("");
const turnInRoute = ref<PlannedRoute | null>(null);
const questRoutePlanning = ref(false);
const routeError = ref("");
const skillLevelsForRouter = computed(() => {
  const levels: Record<string, number> = {};
  for (const [name, skill] of Object.entries(gameState.skillsByName))
    levels[name] = skill.level;
  return levels;
});

const readinessWorkOrders = computed(() =>
  workOrderTodos.value.filter((o) => o.is_active),
);
const orderKeySet = computed(
  () => new Set(readinessWorkOrders.value.map((o) => o.quest_key)),
);
const readinessKeys = computed(() => [
  ...new Set([
    ...activeKeys.value,
    ...readinessWorkOrders.value.map((o) => o.quest_key),
  ]),
]);
const turnInKeySignature = computed(() => readinessKeys.value.join("\u0000"));
let readinessSeq = 0;
let planSeq = 0;
let questPlanSeq = 0;
watch(
  batchSelection,
  () => {
    planSeq++;
    batchRoute.value = null;
    batchError.value = "";
    batchPlanning.value = false;
  },
  { deep: true },
);
watch(
  () => gameState.world.area?.area_name,
  () => {
    planSeq++;
    batchRoute.value = null;
    batchError.value = "";
    batchPlanning.value = false;
    clearQuestRoute();
  },
);
watch(
  [
    () => gameData.status,
    turnInKeySignature,
    () => gameState.ownedItemStock,
    () => settingsStore.settings.activeCharacterName,
    () => settingsStore.settings.activeServerName,
    () => characterStore.selectedSnapshot?.id,
    () => skillLevelsForRouter.value,
    () => gameData.allQuestsCache.length,
  ],
  async () => {
    const seq = ++readinessSeq;
    planSeq++;
    questPlanSeq++;
    turnInRoute.value = null;
    routeError.value = "";
    questRoutePlanning.value = false;
    turnInStatuses.value = [];
    readinessError.value = "";
    craftableError.value = "";
    batchRoute.value = null;
    batchError.value = "";
    batchCandidates.value = [];
    batchPlanning.value = false;
    const keys = readinessKeys.value;
    if (
      snapshotIdentityMismatch.value ||
      gameData.status !== "ready" ||
      keys.length === 0
    ) {
      turnInStatuses.value = [];
      readinessError.value = "";
      craftableError.value = "";
      selectionNotice.value = "";
      batchSelection.value = [];
      return;
    }
    try {
      const selection = await loadTurnInCandidates({
        questKeys: keys.filter((k) => !orderKeySet.value.has(k)),
        workOrders: readinessWorkOrders.value
          .filter((o) => keys.includes(o.quest_key))
          .map((o) => ({ questKey: o.quest_key, quantity: o.quantity })),
        ownedStock: gameState.ownedItemStock,
        skills: skillLevelsForRouter.value,
        displayName: (key) =>
          `${orderKeySet.value.has(key) ? "Work order: " : ""}${toQuestInfo(key).raw?.Name ?? key}`,
      });
      if (seq === readinessSeq) {
        turnInStatuses.value = selection.statuses;
        readinessError.value = "";
        craftableError.value = selection.craftableError ?? "";
        batchCandidates.value = selection.candidates;
        if (
          selectedBatchKey.value &&
          !selection.candidates.some((c) => c.key === selectedBatchKey.value)
        ) {
          selectedBatchKey.value = null;
          detailOpen.value = false;
        }
        const wanted = new Set(
          keysForMode(selection.candidates, turnInMode.value),
        );
        selectionNotice.value = "";
        batchSelection.value = batchSelection.value.filter((k) =>
          wanted.has(k),
        );
      }
    } catch (e) {
      if (seq === readinessSeq) {
        turnInStatuses.value = [];
        readinessError.value = String(e);
        craftableError.value = "";
        batchCandidates.value = [];
        selectionNotice.value = "";
        batchSelection.value = [];
      }
    }
  },
  { immediate: true },
);

const statusByKey = computed(
  () => new Map(turnInStatuses.value.map((s) => [s.questKey, s])),
);
const selectedBatchQuest = computed(() =>
  selectedBatchKey.value
    ? (questByName.value.get(selectedBatchKey.value) ?? null)
    : null,
);
const selectedBatchStatus = computed(() =>
  selectedBatchKey.value
    ? (statusByKey.value.get(selectedBatchKey.value) ?? null)
    : null,
);

/** Candidates after the shared quest/order scope, before the name filter. */
const scopedCandidates = computed(() => {
  const scope = plannerPrefs.value.scope;
  if (scope === "both") return batchCandidates.value;
  return batchCandidates.value.filter((c) =>
    scope === "orders" ? c.isWorkOrder : !c.isWorkOrder,
  );
});
/** Candidates with nowhere to turn in - hidden from the list, counted under it. */
const notRoutableCount = computed(
  () => scopedCandidates.value.filter((c) => !c.routable).length,
);
const filteredCandidates = computed(() => {
  const filter = batchFilter.value.trim().toLowerCase();
  return scopedCandidates.value.filter(
    (c) => c.routable && (!filter || c.name.toLowerCase().includes(filter)),
  );
});

const batchGroups = computed(() => {
  const list = filteredCandidates.value;
  const notCraftable = list.filter((c) => c.routable && !c.canMake);
  return {
    ready: list.filter((c) => c.ready),
    canMake: list.filter((c) => c.routable && c.canMake && !c.ready),
    skillTooLow: notCraftable.filter((c) => c.craftReason === "skill_too_low"),
    missingIngredients: notCraftable.filter(
      (c) => c.craftReason === "missing_ingredients",
    ),
    hintUnavailable: notCraftable.filter((c) => c.craftReason === null),
    noRecipe: notCraftable.filter(
      (c) =>
        c.craftReason !== "skill_too_low" &&
        c.craftReason !== "missing_ingredients" &&
        c.craftReason !== null,
    ),
  };
});

interface TurnInGroup {
  title: string;
  rows: TurnInCandidate[];
  tone: string;
  hint: string;
}

const batchGroupRows = computed<TurnInGroup[]>(() =>
  [
    {
      title: "Ready",
      rows: batchGroups.value.ready,
      tone: "text-green-300",
      hint: "items + location known",
    },
    {
      title: "Recipe hint",
      rows: batchGroups.value.canMake,
      tone: "text-accent-gold",
      hint: "one recipe checked; planning does not gate on it",
    },
    {
      title: "Skill too low",
      rows: batchGroups.value.skillTooLow,
      tone: "text-accent-gold",
      hint: "a recipe exists, your level is short",
    },
    {
      title: "Missing ingredients",
      rows: batchGroups.value.missingIngredients,
      tone: "text-accent-gold",
      hint: "recipe known, ingredients short",
    },
    {
      title: "Hint unavailable",
      rows: batchGroups.value.hintUnavailable,
      tone: "text-text-secondary",
      hint: "craftability lookup failed; recipe unknown",
    },
    {
      title: "No recipe",
      rows: batchGroups.value.noRecipe,
      tone: "text-text-secondary",
      hint: "only a gather stop can be planned",
    },
  ].filter((group) => group.rows.length > 0),
);

const planableVisible = computed(
  () => keysForMode(filteredCandidates.value, turnInMode.value).length,
);

const modeCounts = computed<Record<TurnInMode, number>>(() => ({
  ready: keysForMode(scopedCandidates.value, "ready").length,
  recipe: keysForMode(scopedCandidates.value, "recipe").length,
  anything: keysForMode(scopedCandidates.value, "anything").length,
}));

/** One selection predicate for rows, select-all-shown and the plan count. */
function candidateSelectable(c: TurnInCandidate): boolean {
  return keysForMode([c], turnInMode.value).length > 0;
}

function selectAllShown() {
  selectionNotice.value = "";
  const wanted = new Set(
    keysForMode(filteredCandidates.value, turnInMode.value),
  );
  batchSelection.value = filteredCandidates.value
    .filter((c) => wanted.has(c.key))
    .map((c) => c.key);
}

const plannedSelection = computed(() => {
  const wanted = new Set(keysForMode(scopedCandidates.value, turnInMode.value));
  return batchSelection.value.filter((k) => wanted.has(k));
});

const plannerCaption = computed(() => {
  switch (turnInMode.value) {
    case "ready":
      return "Ready = items owned + turn-in location known. Other objectives are not verified.";
    case "recipe":
      return "Adds quests whose missing items have a known recipe; the hint checks skill and ingredients, but planning does not gate on it.";
    default:
      return "Adds every quest with a turn-in location, even without a known recipe; craft or gather stops are planned for missing items.";
  }
});

function clearBatchSelection() {
  selectionNotice.value = "";
  batchSelection.value = [];
}

async function planBatchTurnIns() {
  if (plannedSelection.value.length === 0) return;
  const seq = ++planSeq;
  const includeProd = turnInMode.value !== "ready";
  batchPlanning.value = true;
  batchError.value = "";
  batchRoute.value = null;
  try {
    const wanted = new Set(plannedSelection.value);
    const areaName = gameState.world.area?.area_name;
    const startZone =
      plannerPrefs.value.startZone ||
      (areaName && resolveZoneKey(areaName)) ||
      "AreaSerbule";
    const route = await invokeTurnInBatch({
      wantedKeys: [...wanted],
      workOrders: readinessWorkOrders.value
        .filter((o) => wanted.has(o.quest_key))
        .map((o) => ({ questKey: o.quest_key, quantity: o.quantity })),
      ownedStock: gameState.ownedItemStock,
      startZone,
      travelConfig: await loadTravelConfig(),
      includeProduction: includeProd,
      includeGather: !plannerPrefs.value.excludeGather,
    });
    if (seq === planSeq) batchRoute.value = route;
  } catch (e) {
    if (seq === planSeq) batchError.value = String(e);
  } finally {
    if (seq === planSeq) batchPlanning.value = false;
  }
}
const readyKeys = computed(
  () =>
    new Set(turnInStatuses.value.filter((s) => s.ready).map((s) => s.questKey)),
);
const selectedTurnInStatus = computed(() =>
  selectedQuestKey.value
    ? (statusByKey.value.get(selectedQuestKey.value) ?? null)
    : null,
);
const readyQuestNames = computed(() => {
  const names = new Map<string, string>();
  for (const q of activeQuestList.value)
    names.set(q.internal_name, getQuestDisplayName(q));
  for (const o of workOrderTodos.value) names.set(o.quest_key, o.name);
  return turnInStatuses.value
    .filter((s) => s.ready && names.has(s.questKey))
    .map((s) => ({
      key: s.questKey,
      name: names.get(s.questKey) ?? s.questKey,
    }));
});
const READY_BANNER_LIMIT = 6;
const visibleReadyQuestNames = computed(() =>
  readyQuestNames.value.slice(0, READY_BANNER_LIMIT),
);

// ── Per-tab quest lists ────────────────────────────────────────────────────────
const activeQuestList = computed(() => activeKeys.value.map(toQuestInfo));
const workOrderList = computed(() =>
  workOrderRows.value.map((r) => toQuestInfo(r.quest_key)),
);
const completedQuestList = computed(() => completedKeys.value.map(toQuestInfo));

// Uncompleted = every known non-work-order quest that isn't active, minus quests
// you've permanently completed. Repeatable quests you've done DO show here since
// they're available again.
const uncompletedList = computed<QuestInfo[]>(() => {
  const active = activeKeySet.value;
  const completed = completedKeySet.value;
  const out: QuestInfo[] = [];
  for (const q of gameData.allQuestsCache) {
    if (q.raw?.WorkOrderSkill) continue; // work orders live in their own tab
    if (active.has(q.internal_name)) continue; // shown in Active tab
    const done = completed.has(q.internal_name);
    if (done && !isRepeatable(q)) continue; // permanently completed → hide
    out.push(q);
  }
  return out;
});

// Repeatable quests: every non-work-order CDN quest with a reuse timer.
// Cooldown state comes from Chat.log `quest_completions` (last completion per
// quest id) joined with the CDN reuse duration.
const repeatableList = computed<QuestInfo[]>(() => {
  const out = gameData.allQuestsCache.filter(
    (q) => !q.raw?.WorkOrderSkill && isRepeatable(q),
  );
  out.sort((a, b) =>
    getQuestDisplayName(a).localeCompare(getQuestDisplayName(b)),
  );
  return out;
});

const repeatablesRef = ref<HTMLElement | null>(null);
const { onKeydown: onRepeatablesKeydown, rowTabindex: repeatableTabindex } =
  useRovingList({
    containerRef: repeatablesRef,
    keys: () => repeatableList.value.map((q) => q.internal_name),
    selectedKey: () => selectedQuestKey.value,
    onSelect: (key) => selectQuest(key),
  });

const tabs = computed(() => [
  {
    key: "active" as const,
    label: "Active",
    count: activeQuestList.value.length,
  },
  {
    key: "turn_ins" as const,
    label: "Turn-in planner",
    count: keysForMode(scopedCandidates.value, turnInMode.value).length,
  },
  {
    key: "work_orders" as const,
    label: "Work Orders",
    count: workOrderList.value.length,
  },
  {
    key: "work_orders_todo" as const,
    label: "Uncompleted WOs",
    count: workOrderTodos.value.length,
  },
  {
    key: "uncompleted" as const,
    label: "Uncompleted",
    count: uncompletedList.value.length,
  },
  {
    key: "repeatables" as const,
    label: "Repeatables",
    count: repeatableList.value.length,
  },
  {
    key: "completed" as const,
    label: "Completed",
    count: completedQuestList.value.length,
  },
]);

const currentTabQuests = computed<QuestInfo[]>(() => {
  switch (activeTab.value) {
    case "active":
      return activeQuestList.value;
    case "completed":
      return completedQuestList.value;
    case "uncompleted":
      return uncompletedList.value;
    case "repeatables":
      return repeatableList.value;
    default:
      return [];
  }
});

const currentTabCategories = computed(() => {
  const m = new Map<string, string>();
  switch (activeTab.value) {
    case "active":
      for (const k of activeKeys.value) m.set(k, "active");
      break;
    case "completed":
      for (const k of completedKeys.value) m.set(k, "completed");
      break;
    case "uncompleted":
      for (const q of uncompletedList.value) {
        m.set(q.internal_name, isRepeatable(q) ? "repeatable" : "available");
      }
      break;
    case "repeatables":
      for (const q of repeatableList.value)
        m.set(q.internal_name, "repeatable");
      break;
  }
  return m;
});

const selectedQuest = computed<QuestInfo | null>(() => {
  if (!selectedQuestKey.value) return null;
  return (
    currentTabQuests.value.find(
      (q) => q.internal_name === selectedQuestKey.value,
    ) ??
    questByName.value.get(selectedQuestKey.value) ??
    null
  );
});

const selectedQuestLastCompletedAt = computed(() => {
  if (!selectedQuestKey.value) return null;
  return (
    lastCompletionsByQuest.value.get(selectedQuestKey.value)
      ?.last_completed_at ?? null
  );
});

function lastCompletedAtForQuest(quest: QuestInfo | null): string | null {
  if (!quest) return null;
  return (
    lastCompletionsByQuest.value.get(quest.internal_name)?.last_completed_at ??
    null
  );
}

function clearQuestRoute() {
  questPlanSeq++;
  turnInRoute.value = null;
  routeError.value = "";
  questRoutePlanning.value = false;
}
function onTravelConfigChanged() {
  planSeq++;
  batchRoute.value = null;
  batchError.value = "";
  batchPlanning.value = false;
  clearQuestRoute();
}
let unlistenQuests: (() => void) | null = null;
onMounted(async () => {
  questsUnmounted = false;
  window.addEventListener("tripPlannerConfigChanged", onTravelConfigChanged);
  cooldownNowTimer = setInterval(() => {
    nowMs.value = Date.now();
  }, 60_000);
  const unlisten = await listen<string[]>("game-state-updated", (e) => {
    if (Array.isArray(e.payload) && e.payload.includes("quests")) {
      void loadQuestLastCompletions();
    }
  });
  if (questsUnmounted) {
    unlisten();
  } else {
    unlistenQuests = unlisten;
  }
});
onUnmounted(() => {
  questsUnmounted = true;
  window.removeEventListener("tripPlannerConfigChanged", onTravelConfigChanged);
  unlistenQuests?.();
  unlistenQuests = null;
  if (cooldownNowTimer) {
    clearInterval(cooldownNowTimer);
    cooldownNowTimer = null;
  }
});
function selectQuest(key: string) {
  selectedQuestKey.value = key;
  clearQuestRoute();
}

function selectTab(key: TabKey) {
  clearQuestRoute();
  activeTab.value = key;
  // Clear the selection if it isn't present in the newly-active tab.
  if (
    selectedQuestKey.value &&
    !currentTabQuests.value.some(
      (q) => q.internal_name === selectedQuestKey.value,
    )
  ) {
    selectedQuestKey.value = null;
  }
}

async function planTurnInTrip() {
  const key = selectedQuestKey.value;
  if (!key || !selectedTurnInStatus.value?.ready) return;
  const seq = ++questPlanSeq;
  questRoutePlanning.value = true;
  turnInRoute.value = null;
  routeError.value = "";
  try {
    const areaName = gameState.world.area?.area_name;
    const startZone = (areaName && resolveZoneKey(areaName)) || "AreaSerbule";
    const workOrder = readinessWorkOrders.value.find(
      (o) => o.quest_key === key,
    );
    const travelConfig = await loadTravelConfig();
    const route = workOrder
      ? await invokeTurnInBatch({
          wantedKeys: [key],
          workOrders: [{ questKey: key, quantity: workOrder.quantity }],
          ownedStock: gameState.ownedItemStock,
          startZone,
          travelConfig,
          includeProduction: false,
          includeGather: true,
        })
      : await invoke<PlannedRoute>("plan_quest_trip", {
          questKey: key,
          startZone,
          ownedStock: gameState.ownedItemStock,
          travelConfig,
        });
    if (seq === questPlanSeq && selectedQuestKey.value === key)
      turnInRoute.value = route;
  } catch (e) {
    if (seq === questPlanSeq && selectedQuestKey.value === key) {
      turnInRoute.value = null;
      routeError.value = String(e);
    }
  } finally {
    if (seq === questPlanSeq) questRoutePlanning.value = false;
  }
}

// Ensure the full CDN quest list is loaded (needed for the Uncompleted tab and to
// resolve active/completed quest details without per-quest round-trips).
watch(
  () => gameData.status,
  (status) => {
    if (status === "ready") gameData.loadAllQuests();
  },
  { immediate: true },
);
</script>
