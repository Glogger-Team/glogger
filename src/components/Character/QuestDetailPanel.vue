<template>
  <div
    class="flex-1 overflow-y-auto border border-surface-elevated p-4 flex flex-col gap-4"
    :class="{ 'items-center justify-center': !quest }"
  >
    <div v-if="!quest" class="text-border-default italic">
      Select a quest to inspect
    </div>

    <template v-else>
      <!-- Header -->
      <div class="flex flex-col gap-1">
        <div class="flex items-center gap-2">
          <div class="text-accent-gold text-base font-bold">
            {{ getQuestDisplayName(quest) }}
          </div>
          <span
            v-if="evaluated.requirements.length"
            class="text-[10px] px-1.5 py-0.5 rounded border shrink-0"
            :class="eligibilityClasses(evaluated.eligibility)"
          >
            {{ eligibilityLabel(evaluated.eligibility) }}
          </span>
        </div>
        <div class="text-xs text-text-dim flex gap-2 flex-wrap">
          <span class="text-text-secondary">{{ quest.internal_name }}</span>
          <span v-if="getQuestLevel(quest)">Lv {{ getQuestLevel(quest) }}</span>
          <span v-if="getQuestArea(quest)">
            <AreaInline :reference="getQuestArea(quest)!" />
          </span>
        </div>
      </div>

      <!-- Description -->
      <div
        v-if="quest.raw?.Description"
        class="text-sm text-text-primary/75 italic leading-relaxed"
      >
        {{ quest.raw.Description }}
      </div>

      <!-- Preface Text -->
      <div v-if="quest.raw?.PrefaceText" class="flex flex-col gap-2">
        <div
          class="text-[10px] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
        >
          Quest Giver Dialog
        </div>
        <div
          class="text-sm text-text-secondary leading-relaxed px-3 py-2 bg-surface-base border-l-3 border-l-[#4a4a2a]"
        >
          {{ quest.raw.PrefaceText }}
        </div>
      </div>

      <!-- Quest Info -->
      <div class="flex flex-col gap-2">
        <div
          class="text-[10px] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
        >
          Quest Info
        </div>
        <div class="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-2">
          <div
            v-if="quest.raw?.FavorNpc"
            class="text-sm flex items-baseline gap-2"
          >
            <span class="text-text-muted min-w-24">Favor NPC:</span>
            <NpcInline
              :reference="extractNpcKeyFromFavorPath(quest.raw.FavorNpc)"
            />
          </div>
          <div
            v-if="quest.raw?.IsCancellable !== undefined"
            class="text-sm flex gap-2"
          >
            <span class="text-text-muted min-w-24">Cancellable:</span>
            <span class="text-text-secondary">{{
              quest.raw.IsCancellable ? "Yes" : "No"
            }}</span>
          </div>
          <div v-if="reuseTime" class="text-sm flex gap-2">
            <span class="text-text-muted min-w-24">Reuse Time:</span>
            <span class="text-text-secondary">{{ reuseTime }}</span>
          </div>
          <div v-if="reuseTime" class="text-sm flex gap-2">
            <span class="text-text-muted min-w-24">Last Completed:</span>
            <span class="text-text-secondary">
              <template v-if="completionsError">
                Unknown (completion history unavailable)
              </template>
              <template v-else-if="completionsLoading">
                Loading completion history...
              </template>
              <template v-else-if="cooldownView.kind === 'unreadable'">
                Unreadable timestamp
              </template>
              <template v-else-if="cooldownView.lastCompletedAt">
                {{ formatQuestTimestamp(cooldownView.lastCompletedAt) }}
              </template>
              <template v-else>No completion recorded</template>
            </span>
          </div>
          <div v-if="reuseTime" class="text-sm flex gap-2">
            <span class="text-text-muted min-w-24">Cooldown:</span>
            <span
              :class="
                completionsError ||
                completionsLoading ||
                cooldownView.kind === 'unreadable' ||
                cooldownView.kind === 'no_record'
                  ? 'text-text-secondary'
                  : cooldownView.kind === 'on_cooldown'
                    ? 'text-amber-300'
                    : 'text-green-300'
              "
            >
              <template v-if="completionsError">
                Unknown (completion history unavailable)
              </template>
              <template v-else-if="completionsLoading">
                Loading completion history...
              </template>
              <template v-else-if="cooldownView.kind === 'unreadable'">
                Unknown (unreadable timestamp)
              </template>
              <template v-else-if="cooldownView.kind === 'no_record'">
                Unknown (no completion recorded)
              </template>
              <template
                v-else-if="
                  cooldownView.kind === 'on_cooldown' && cooldownView.endsAt
                "
              >
                On cooldown
                {{ formatCooldownRemaining(cooldownView.endsAt, nowMs) }}
              </template>
              <template v-else>Ready now</template>
            </span>
          </div>
          <div
            v-if="quest.raw?.WorkOrderSkill"
            class="text-sm flex items-baseline gap-2"
          >
            <span class="text-text-muted min-w-24">Work Order:</span>
            <SkillInline :reference="quest.raw.WorkOrderSkill" />
          </div>
        </div>
      </div>

      <!-- Requirements -->
      <QuestRequirementsSection
        :requirements="evaluated.requirements"
        :skills-by-name="skillsByName"
      />

      <!-- Objectives -->
      <QuestObjectivesSection
        :objectives="
          Array.isArray(quest.raw?.Objectives) ? quest.raw.Objectives : []
        "
      />

      <!-- Turn-in readiness: material objectives only -->
      <div v-if="turnInStatus" class="flex flex-col gap-2">
        <div
          class="text-xs uppercase tracking-widest text-text-secondary border-b border-surface-card pb-0.5"
        >
          Turn-in readiness
        </div>
        <div class="text-xs flex items-center gap-2 flex-wrap">
          <span
            :class="
              turnInStatus.ready ? 'text-green-300' : 'text-text-secondary'
            "
          >
            {{
              turnInStatus.ready
                ? "Turn-in-ready (items owned)"
                : "Not turn-in-ready"
            }}
          </span>
          <span v-if="turnInStatus.turnInZone" class="text-text-secondary">
            Turn-in location: {{ zoneName(turnInStatus.turnInZone) }}
          </span>
          <button
            v-if="planAction && turnInStatus.ready && turnInStatus.turnInZone"
            type="button"
            :disabled="planning"
            class="text-xs px-2 py-1 rounded border border-accent-gold/40 text-accent-gold cursor-pointer hover:bg-accent-gold/10 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60 disabled:opacity-40"
            @click="emit('plan-turn-in')"
          >
            {{ planning ? "Planning..." : "Plan turn-in trip" }}
          </button>
          <span
            v-else-if="turnInStatus.ready && !turnInStatus.turnInZone"
            class="text-text-secondary"
          >
            No turn-in location known
          </span>
        </div>
        <div
          v-for="(obj, i) in turnInStatus.objectives"
          :key="i"
          class="text-xs text-text-secondary"
        >
          {{ obj.itemName }}: {{ obj.owned }} / {{ obj.required }}
          <span v-if="obj.missing" class="text-text-error">
            (missing {{ obj.missing }})</span
          >
        </div>
        <div
          v-if="turnInStatus.objectives.length"
          class="text-[0.6rem] text-text-dim"
        >
          Owned counts reflect units remaining in the shared stock ledger at
          this quest's turn.
        </div>
        <div
          v-if="turnInStatus.unverified.length"
          class="text-xs text-text-secondary italic"
        >
          Not verified: {{ turnInStatus.unverified.join("; ") }}
        </div>
        <div v-if="routeError" class="text-xs text-text-error">
          {{ routeError }}
        </div>
        <RouteStepsPanel v-if="route" :route="route" variant="panel" />
      </div>

      <!-- Rewards -->
      <QuestRewardsSection :quest="quest" />

      <!-- Success Text -->
      <div v-if="quest.raw?.SuccessText" class="flex flex-col gap-2">
        <div
          class="text-[10px] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
        >
          Completion Dialog
        </div>
        <div
          class="text-sm text-text-secondary leading-relaxed px-3 py-2 bg-surface-base border-l-3 border-l-[#4a4a2a]"
        >
          {{ quest.raw.SuccessText }}
        </div>
      </div>

      <!-- Sources -->
      <div v-if="sourcesError" class="text-accent-red text-xs" role="alert">
        {{ sourcesError }}
      </div>
      <SourcesPanel :sources="sources" :loading="sourcesLoading" />

      <!-- Keywords -->
      <div v-if="quest.raw?.Keywords?.length" class="flex flex-col gap-2">
        <div
          class="text-[10px] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
        >
          Keywords
        </div>
        <div class="flex flex-wrap gap-1">
          <span
            v-for="kw in quest.raw.Keywords"
            :key="kw"
            class="text-xs px-2 py-0.5 bg-[#1a1a2a] text-[#8888bb] rounded-sm"
          >
            {{ kw }}
          </span>
        </div>
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onUnmounted } from "vue";
import type {
  QuestTurnInStatus,
  PlannedRoute,
} from "../../types/tripRouter.specta";
import type { QuestInfo, EntitySources } from "../../types/gameData";
import RouteStepsPanel from "../Shared/RouteStepsPanel.vue";
import type { GameStateSkill, GameStateFavor } from "../../types/gameState";
import { useGameDataStore } from "../../stores/gameDataStore";
import {
  evaluateQuestEligibility,
  eligibilityLabel,
  eligibilityClasses,
} from "../../composables/useQuestRequirements";
import {
  getQuestDisplayName,
  getQuestLevel,
  getQuestArea,
  formatReuseTime,
  formatQuestTimestamp,
  formatCooldownRemaining,
  getQuestCooldownState,
  extractNpcKeyFromFavorPath,
} from "../../utils/questDisplay";
import QuestRequirementsSection from "./QuestDetailSections/QuestRequirementsSection.vue";
import QuestObjectivesSection from "./QuestDetailSections/QuestObjectivesSection.vue";
import QuestRewardsSection from "./QuestDetailSections/QuestRewardsSection.vue";
import SourcesPanel from "../Shared/SourcesPanel.vue";
import NpcInline from "../Shared/NPC/NpcInline.vue";
import SkillInline from "../Shared/Skill/SkillInline.vue";
import AreaInline from "../Shared/Area/AreaInline.vue";
import { zoneName } from "../../composables/useZoneKeys";

const props = withDefaults(
  defineProps<{
    quest: QuestInfo | null;
    skillsByName: Record<string, GameStateSkill>;
    favorByNpc: Record<string, GameStateFavor>;
    turnInStatus?: QuestTurnInStatus | null;
    route?: PlannedRoute | null;
    routeError?: string;
    planning?: boolean;
    /** Hide the plan action when another surface owns planning (turn-in planner). */
    planAction?: boolean;
    /** Last Chat.log completion timestamp for this quest (quest_completions). */
    lastCompletedAt?: string | null;
    /** Loading completion history; suppress "no completion" claims. */
    completionsLoading?: boolean;
    /** Error loading completion history; suppress "no completion" claims. */
    completionsError?: string;
  }>(),
  {
    planAction: true,
    lastCompletedAt: null,
    completionsLoading: false,
    completionsError: "",
  },
);

const emit = defineEmits<{ "plan-turn-in": [] }>();

const gameData = useGameDataStore();

const sources = ref<EntitySources | null>(null);
const sourcesLoading = ref(false);
const sourcesError = ref("");
let sourcesGen = 0;

const evaluated = computed(() => {
  if (!props.quest)
    return { eligibility: "unknown" as const, requirements: [] };
  return evaluateQuestEligibility(
    props.quest,
    props.skillsByName,
    props.favorByNpc,
  );
});

const nowMs = ref(Date.now());
let cooldownNowTimer: ReturnType<typeof setInterval> | null = null;
onMounted(() => {
  cooldownNowTimer = setInterval(() => {
    nowMs.value = Date.now();
  }, 60_000);
});
onUnmounted(() => {
  if (cooldownNowTimer) {
    clearInterval(cooldownNowTimer);
    cooldownNowTimer = null;
  }
});

const reuseTime = computed(() =>
  props.quest ? formatReuseTime(props.quest) : null,
);
const cooldownView = computed(() => {
  if (!props.quest) {
    return {
      kind: "no_record" as const,
      lastCompletedAt: null as string | null,
      endsAt: null as Date | null,
    };
  }
  const s = getQuestCooldownState(
    props.quest,
    props.lastCompletedAt,
    nowMs.value,
  );
  if (s.kind === "no_record" || s.kind === "unreadable") {
    return {
      kind: s.kind,
      lastCompletedAt: null as string | null,
      endsAt: null as Date | null,
    };
  }
  return {
    kind: s.kind,
    lastCompletedAt: s.lastCompletedAt as string | null,
    endsAt: s.endsAt as Date | null,
  };
});
watch(
  () => props.quest,
  (quest) => {
    const gen = ++sourcesGen;
    sources.value = null;
    sourcesError.value = "";
    if (!quest) {
      sourcesLoading.value = false;
      return;
    }

    sourcesLoading.value = true;
    gameData
      .getQuestSources(quest.internal_name)
      .then((s) => {
        if (gen === sourcesGen) sources.value = s;
      })
      .catch((e) => {
        console.warn("Sources fetch failed:", e);
        if (gen === sourcesGen) {
          sourcesError.value = `Failed to load sources: ${
            e instanceof Error ? e.message : String(e)
          }`;
        }
      })
      .finally(() => {
        if (gen === sourcesGen) sourcesLoading.value = false;
      });
  },
);
</script>
