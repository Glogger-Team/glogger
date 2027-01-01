<template>
  <PaneLayout
    screen-key="db-recipes"
    :left-pane="{
      title: 'Recipes',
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
          <!-- Skill filter dropdown -->
          <div class="flex gap-2">
            <select
              v-model="selectedSkillFilter"
              class="input flex-1 cursor-pointer"
            >
              <option value="All">All Skills</option>
              <option
                v-for="skill in skillsWithRecipes"
                :key="skill.id"
                :value="skill.name"
              >
                {{ skill.name }}
              </option>
            </select>
          </div>

          <!-- Search bar -->
          <div class="flex items-center gap-2 relative">
            <input
              v-model="query"
              class="input flex-1"
              placeholder="Search recipes…"
            />
            <span v-if="loading" class="text-accent-gold text-sm animate-spin"
              >⟳</span
            >
            <span
              v-else-if="filteredRecipes.length"
              class="text-text-dim text-xs min-w-6 text-right"
              >{{ filteredRecipes.length }}</span
            >
          </div>

          <div
            v-if="skillListError"
            class="text-accent-red text-xs py-1"
            role="alert"
          >
            {{ skillListError }}
          </div>

          <div
            v-if="searchError || listError"
            class="text-accent-red text-xs py-1"
            role="alert"
          >
            {{ searchError || listError }}
          </div>

          <div
            v-else-if="
              !skillListError && selectedSkillFilter === 'All' && !query
            "
            class="text-text-dim text-xs italic py-1"
          >
            Select a skill or start typing to search recipes
          </div>

          <div
            v-else-if="
              !skillListError &&
              filteredRecipes.length === 0 &&
              !loading &&
              query
            "
            class="text-text-dim text-xs italic py-1"
          >
            No recipes found for "{{ query }}"
          </div>

          <div
            v-else-if="!skillListError && allRecipes.length === 0 && !loading"
            class="text-text-dim text-xs italic py-1"
          >
            No recipes for {{ selectedSkillFilter }}
          </div>

          <ul
            ref="listRef"
            v-else-if="!skillListError || filteredRecipes.length > 0"
            class="list-none m-0 p-0 overflow-y-auto flex-1 border border-surface-elevated"
          >
            <li
              v-for="(recipe, idx) in filteredRecipes"
              :key="recipe.id"
              class="flex items-baseline gap-2 px-2 py-1 cursor-pointer border-b border-surface-dark text-xs hover:bg-surface-row-hover"
              :class="{
                'bg-surface-card border-l-2 border-l-accent-gold':
                  selected?.id === recipe.id,
                'bg-surface-elevated':
                  selectedIndex === idx && selected?.id !== recipe.id,
              }"
              @click="selectRecipe(recipe)"
            >
              <span class="text-text-muted text-[0.72rem] min-w-14 shrink-0"
                >[Lv {{ recipe.skill_level_req || 0 }}]</span
              >
              <span
                class="text-text-primary/75 flex-1 overflow-hidden text-ellipsis whitespace-nowrap"
                >{{ recipe.name }}</span
              >
            </li>
          </ul>
        </div>
      </template>
    </template>

    <!-- Right panel: recipe detail -->
    <div
      class="h-full overflow-y-auto border-l border-surface-elevated p-4 flex flex-col gap-4"
      :class="{ 'items-center justify-center': !selected }"
    >
      <div v-if="!selected" class="text-border-default italic">
        Select a recipe to inspect
      </div>

      <template v-else>
        <div class="flex gap-3 items-start">
          <!-- Icon -->
          <div class="shrink-0">
            <img
              v-if="iconSrc"
              :src="iconSrc"
              class="w-12 h-12 [image-rendering:pixelated] border border-border-default"
              alt="recipe icon"
            />
            <div
              v-else-if="iconLoading"
              class="w-12 h-12 bg-surface-base border border-surface-elevated flex items-center justify-center text-[0.65rem] text-accent-gold animate-spin"
            >
              ⟳
            </div>
            <div
              v-else-if="selected.icon_id"
              class="w-12 h-12 bg-surface-base border border-surface-elevated flex items-center justify-center text-[0.65rem] text-text-dim"
            >
              {{ selected.icon_id }}
            </div>
            <div
              v-else
              class="w-12 h-12 bg-surface-base border border-surface-elevated flex items-center justify-center text-[0.65rem] text-border-default"
            >
              —
            </div>
          </div>

          <div class="flex-1 min-w-0">
            <div class="text-accent-gold text-base font-bold mb-1">
              {{ selected.name }}
            </div>
            <div class="text-xs text-text-dim mb-1">
              ID:
              <span class="text-text-secondary font-mono">{{
                selected.id
              }}</span>
              <template v-if="selected.skill">
                · Skill:
                <SkillInline :reference="selected.skill"
              /></template>
              <template v-if="selected.skill_level_req !== null">
                · Level:
                <span class="text-text-secondary font-mono">{{
                  selected.skill_level_req
                }}</span></template
              >
              <template v-if="selected.internal_name">
                · Internal:
                <span class="text-text-secondary font-mono">{{
                  selected.internal_name
                }}</span></template
              >
            </div>
            <div
              v-if="selected.description"
              class="text-xs text-text-secondary italic"
            >
              {{ selected.description }}
            </div>
          </div>

          <button
            class="bg-transparent border-none cursor-pointer px-1 py-0 text-sm shrink-0 transition-colors"
            :class="
              isFav
                ? 'text-accent-gold'
                : 'text-text-dim hover:text-accent-gold'
            "
            :title="isFav ? 'Remove from favorites' : 'Add to favorites'"
            @click="
              dataBrowserStore.toggleFavorite({
                type: 'recipe',
                reference: selected.name,
                label: selected.name,
              })
            "
          >
            &#x2605;
          </button>
          <button
            class="bg-transparent border-none text-text-dim cursor-pointer px-1 py-0 text-sm shrink-0 hover:text-accent-red"
            @click="clearSelection"
          >
            ✕
          </button>
        </div>

        <!-- Ingredients -->
        <div v-if="selected.ingredients.length" class="flex flex-col gap-1.5">
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Ingredients
          </div>
          <div class="flex flex-col gap-1">
            <div
              v-for="(ingredient, idx) in selected.ingredients"
              :key="idx"
              class="flex gap-2 items-center text-sm px-1.5 py-0.5 bg-surface-inset border-l-2"
              :class="
                ingredient.item_id !== null
                  ? 'border-l-surface-elevated'
                  : 'border-l-[#4a3a1a]'
              "
            >
              <span class="text-text-muted text-[0.72rem] min-w-10 shrink-0"
                >{{ ingredient.stack_size }}x</span
              >
              <span class="flex-1">
                <!-- Specific item ingredient -->
                <template v-if="ingredient.item_id !== null">
                  <ItemInline
                    v-if="ingredientItems[ingredient.item_id]?.name"
                    :reference="String(ingredient.item_id)"
                  />
                  <span v-else class="text-text-secondary text-xs"
                    >Item #{{ ingredient.item_id }}</span
                  >
                </template>
                <!-- Wildcard/keyword ingredient -->
                <template v-else>
                  <span class="text-[#c8a84a]">{{
                    ingredient.description || "Any matching item"
                  }}</span>
                  <span
                    v-if="ingredient.item_keys.length"
                    class="text-text-muted text-[0.65rem] ml-1"
                  >
                    [{{ ingredient.item_keys.join(", ") }}]
                  </span>
                </template>
              </span>
              <span
                v-if="
                  ingredient.chance_to_consume !== null &&
                  ingredient.chance_to_consume < 100
                "
                class="text-text-muted text-[0.72rem] italic"
              >
                ({{ ingredient.chance_to_consume }}% consume)
              </span>
            </div>
          </div>
        </div>

        <!-- Currency costs (Combat Wisdom, Fae Energy, …) -->
        <div v-if="selected.costs?.length" class="flex flex-col gap-1.5">
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Currency Cost
          </div>
          <div class="flex flex-col gap-1">
            <div
              v-for="(cost, idx) in selected.costs"
              :key="idx"
              class="flex gap-2 items-center text-sm px-1.5 py-0.5 bg-surface-inset border-l-2 border-l-accent-gold/50"
            >
              <span
                class="text-accent-gold text-[0.72rem] min-w-10 shrink-0 tabular-nums"
                >{{ cost.price.toLocaleString() }}</span
              >
              <span class="flex-1 text-accent-gold">{{
                currencyLabel(cost.currency)
              }}</span>
            </div>
          </div>
        </div>

        <!-- Results -->
        <div v-if="selected.result_items.length" class="flex flex-col gap-1.5">
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Results
          </div>
          <div class="flex flex-col gap-1">
            <div
              v-for="(result, idx) in selected.result_items"
              :key="idx"
              class="flex gap-2 items-center text-sm px-1.5 py-0.5 bg-surface-inset border-l-2 border-l-surface-elevated"
            >
              <span class="text-text-muted text-[0.72rem] min-w-10 shrink-0"
                >{{ result.stack_size }}x</span
              >
              <span class="flex-1">
                <ItemInline
                  v-if="resultItems[result.item_id]?.name"
                  :reference="String(result.item_id)"
                />
                <span v-else class="text-text-secondary text-xs"
                  >Item #{{ result.item_id }}</span
                >
              </span>
              <span
                v-if="
                  result.percent_chance !== null && result.percent_chance < 100
                "
                class="text-text-muted text-[0.72rem] italic"
              >
                ({{ result.percent_chance }}% chance)
              </span>
            </div>
          </div>
        </div>

        <!-- Material Cost -->
        <div v-if="recipeCost.breakdown.value" class="flex flex-col gap-1.5">
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Estimated Cost
          </div>
          <div class="flex flex-col gap-1">
            <div
              v-for="(ic, idx) in recipeCost.breakdown.value.ingredients"
              :key="idx"
              class="flex gap-2 items-center text-xs px-1.5 py-0.5 bg-surface-inset border-l-2"
              :class="
                ic.total_price !== null
                  ? 'border-l-[#2a3a4a]'
                  : 'border-l-[#3a2a2a]'
              "
            >
              <span class="text-text-muted min-w-10 shrink-0 text-[0.72rem]"
                >{{ ic.stack_size }}x</span
              >
              <span class="flex-1 text-text-secondary truncate">{{
                ic.item_name
              }}</span>
              <span
                v-if="ic.total_price !== null"
                class="text-accent-gold text-[0.72rem] shrink-0"
              >
                {{ formatGold(ic.total_price) }}
              </span>
              <span v-else class="text-text-dim text-[0.72rem] italic shrink-0"
                >—</span
              >
              <span
                v-if="ic.price_source === 'craft'"
                class="text-[0.6rem] text-[#7a9a7a] shrink-0"
                :title="'Craft cost via ' + ic.craft_recipe_name"
                >craft</span
              >
              <span
                v-else-if="ic.price_source === 'market'"
                class="text-[0.6rem] text-[#7a7aaa] shrink-0"
                >market</span
              >
              <span
                v-else-if="ic.price_source === 'vendor'"
                class="text-[0.6rem] text-text-dim shrink-0"
                >vendor</span
              >
            </div>
          </div>
          <div
            class="flex items-center gap-3 text-xs px-1.5 pt-1 border-t border-surface-card"
          >
            <span class="text-text-muted">Total:</span>
            <span
              v-if="recipeCost.breakdown.value.total_cost !== null"
              class="text-accent-gold font-bold"
            >
              {{ formatGold(recipeCost.breakdown.value.total_cost) }}
            </span>
            <span v-else class="text-text-dim italic">Unknown</span>
            <span
              v-if="
                recipeCost.breakdown.value.cost_per_unit !== null &&
                (selected.result_items[0]?.stack_size ?? 1) > 1
              "
              class="text-text-muted text-[0.72rem]"
            >
              ({{ formatGold(recipeCost.breakdown.value.cost_per_unit) }}/ea)
            </span>
            <span
              v-if="recipeCost.breakdown.value.has_unknown_prices"
              class="text-text-dim text-[0.65rem] italic ml-auto"
            >
              * some prices unknown
            </span>
          </div>
        </div>
        <div
          v-else-if="recipeCost.loading.value"
          class="text-text-dim text-xs italic"
        >
          Calculating cost…
        </div>

        <!-- XP Rewards -->
        <div v-if="selected.reward_skill" class="flex flex-col gap-1.5">
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            XP Rewards
          </div>
          <div class="flex flex-col gap-1">
            <div
              class="flex gap-2 text-sm px-2 py-1 bg-surface-inset border-l-2 border-l-[#2a4a2a]"
            >
              <span class="text-[#9a9] font-bold"
                >{{ selected.reward_skill }}:</span
              >
              <span class="text-[#7a7]"
                >{{ selected.reward_skill_xp || 0 }} XP</span
              >
              <span
                v-if="
                  selected.reward_skill_xp_first_time &&
                  selected.reward_skill_xp_first_time !==
                    selected.reward_skill_xp
                "
                class="text-text-muted text-[0.72rem] italic"
              >
                ({{ selected.reward_skill_xp_first_time }} XP first time)
              </span>
            </div>
            <div
              v-if="selected.reward_skill_xp_drop_off_level"
              class="text-xs text-text-muted px-2 py-0.5"
            >
              XP drops off after level
              {{ selected.reward_skill_xp_drop_off_level }}
            </div>
          </div>
        </div>

        <!-- Result Effects -->
        <div
          v-if="selected.result_effects?.length"
          class="flex flex-col gap-1.5"
        >
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Result Effects
          </div>
          <ul class="m-0 pl-4 p-0">
            <li
              v-for="(eff, i) in selected.result_effects"
              :key="i"
              class="text-xs text-[#9a9] py-0.5"
            >
              {{ eff }}
            </li>
          </ul>
        </div>

        <!-- Usage Info -->
        <div
          v-if="selected.usage_delay || selected.action_label"
          class="flex flex-col gap-1.5"
        >
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Usage
          </div>
          <div
            class="grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-1.5"
          >
            <div v-if="selected.action_label" class="text-xs flex gap-2">
              <span class="text-text-muted min-w-20">Action:</span>
              <span class="text-text-secondary">{{
                selected.action_label
              }}</span>
            </div>
            <div v-if="selected.usage_delay" class="text-xs flex gap-2">
              <span class="text-text-muted min-w-20">Delay:</span>
              <span class="text-text-secondary"
                >{{ selected.usage_delay }}s</span
              >
            </div>
            <div v-if="selected.sort_skill" class="text-xs flex gap-2">
              <span class="text-text-muted min-w-20">Sort Skill:</span>
              <span class="text-text-secondary">{{ selected.sort_skill }}</span>
            </div>
          </div>
        </div>

        <!-- Prerequisites -->
        <div v-if="selected.prereq_recipe" class="flex flex-col gap-1.5">
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Prerequisites
          </div>
          <div
            class="text-sm px-2 py-1 bg-surface-inset border-l-2 border-l-[#4a2a2a] text-text-secondary flex items-center gap-1"
          >
            Requires: <RecipeInline :reference="selected.prereq_recipe" />
          </div>
        </div>

        <!-- Sources -->
        <div v-if="sourcesError" class="text-accent-red text-xs" role="alert">
          {{ sourcesError }}
        </div>
        <SourcesPanel :sources="sources" :loading="sourcesLoading" />

        <!-- Keywords -->
        <div v-if="selected.keywords.length" class="flex flex-col gap-1.5">
          <div
            class="text-[0.65rem] uppercase tracking-widest text-text-dim border-b border-surface-card pb-0.5"
          >
            Keywords
          </div>
          <div class="flex flex-wrap gap-1">
            <span
              v-for="kw in selected.keywords"
              :key="kw"
              class="text-[0.72rem] px-1.5 py-0.5 bg-surface-card border border-border-subtle text-[#7ec8e3]"
              :class="{
                'bg-[#1e1a10]! border-[#3a3010]! text-[#887040]!':
                  kw.startsWith('Lint_'),
              }"
              >{{ kw }}</span
            >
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
            >{{ JSON.stringify(selected, null, 2) }}</pre>
        </div>
      </template>
    </div>
  </PaneLayout>
</template>

<script setup lang="ts">
import PaneLayout from "../Shared/PaneLayout.vue";
import { ref, onMounted, watch, computed } from "vue";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useGameDataStore } from "../../stores/gameDataStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { useKeyboard } from "../../composables/useKeyboard";
import { useLatestRequest } from "../../composables/useLatestRequest";
import {
  useDataBrowserSearch,
  checkSkillFilter,
  checkLevelFilter,
} from "../../composables/useDataBrowserSearch";
import { combineFields } from "../../utils/SearchParser";
import { useDataBrowserStore } from "../../stores/dataBrowserStore";
import type { EntityNavigationTarget } from "../../composables/useEntityNavigation";
import type {
  SkillInfo,
  RecipeInfo,
  ItemInfo,
  EntitySources,
} from "../../types/gameData";
import ItemInline from "../Shared/Item/ItemInline.vue";
import SkillInline from "../Shared/Skill/SkillInline.vue";
import RecipeInline from "../Shared/Recipe/RecipeInline.vue";
import SourcesPanel from "../Shared/SourcesPanel.vue";
import { useRecipeCost } from "../../composables/useRecipeCost";
import { formatGold } from "../../composables/recipeCostLogic";
import { currencyLabel } from "../../utils/recipeCurrency";

const props = defineProps<{
  navTarget?: EntityNavigationTarget | null;
}>();

const store = useGameDataStore();
const settingsStore = useSettingsStore();
const dataBrowserStore = useDataBrowserStore();
const recipeCost = useRecipeCost();

const isFav = computed(() =>
  selected.value
    ? dataBrowserStore.isFavorite("recipe", selected.value.name)
    : false,
);

const allSkills = ref<SkillInfo[]>([]);
const skillRecipeCounts = ref<Record<string, number>>({});
const selectedSkillFilter = ref<string>("All");
const allRecipes = ref<RecipeInfo[]>([]);
const selected = ref<RecipeInfo | null>(null);
const sources = ref<EntitySources | null>(null);
const {
  loading: sourcesLoading,
  error: sourcesError,
  run: runSources,
  invalidate: invalidateSources,
} = useLatestRequest();
const ingredientRequest = useLatestRequest();
const resultRequest = useLatestRequest();
const ingredientItems = ref<Record<string, ItemInfo>>({});
const resultItems = ref<Record<string, ItemInfo>>({});
const iconSrc = ref<string | null>(null);
const iconRequest = useLatestRequest();
const iconLoading = iconRequest.loading;
// All-mode search, per-skill recipes, and the skill list share the template
// spinner; own each flag so a stale finally cannot clear a newer one.
const searchRequest = useLatestRequest();
const searchLoading = searchRequest.loading;
const searchError = searchRequest.error;
const listRequest = useLatestRequest();
const listLoading = listRequest.loading;
const listError = listRequest.error;
const skillListRequest = useLatestRequest();
const skillListLoading = skillListRequest.loading;
const skillListError = skillListRequest.error;
const loading = computed(
  () => searchLoading.value || listLoading.value || skillListLoading.value,
);
const selectedIndex = ref(0);
const listRef = ref<HTMLElement | null>(null);

onMounted(async () => {
  if (store.status === "ready") {
    await loadSkillList();
  }
});

watch(
  () => store.status,
  async (newStatus) => {
    if (newStatus === "ready") {
      await loadSkillList();
    }
  },
);

async function loadSkillList() {
  await skillListRequest.run(
    async (request) => {
      const skills = await store.getAllSkills();
      if (!request.isCurrent()) return;
      skills.sort((a, b) => a.name.localeCompare(b.name));

      // Count recipes per skill to filter out empty skills.
      const counts: Record<string, number> = {};
      for (const skill of skills) {
        const recipes = await store.getRecipesForSkill(skill.name);
        if (!request.isCurrent()) return;
        counts[skill.name] = recipes.length;
      }
      if (!request.isCurrent()) return;
      request.install(allSkills, skills);
      request.install(skillRecipeCounts, counts);
    },
    {
      logLabel: "Failed to load recipe skill list:",
      errorPrefix: "Failed to load recipe skill list",
    },
  );
}

watch(selectedSkillFilter, async (skillName) => {
  if (skillName === "All") {
    // Invalidate any in-flight skill load; no All-branch install to guard.
    listRequest.invalidate();
    allRecipes.value = [];
    // The query may have been edited during skill mode (the query
    // watcher early-returns there): re-run the All-mode search for the
    // CURRENT query instead of resurfacing stale results for an old one.
    if (searchTimer) clearTimeout(searchTimer);
    searchRequest.invalidate();
    if (query.value.trim()) {
      void doSearch(query.value.trim());
    } else {
      tauriSearchResults.value = [];
    }
    return;
  }
  // Entering skill mode supersedes any All-mode search (pending timer
  // or in flight): cancel both so their finally cannot clear this
  // load's spinner or install into the hidden results ref.
  if (searchTimer) clearTimeout(searchTimer);
  searchRequest.invalidate();
  await listRequest.run(
    async (request) => {
      const recipes = await store.getRecipesForSkill(skillName);
      request.install(
        allRecipes,
        recipes.sort(
          (a, b) => (a.skill_level_req || 0) - (b.skill_level_req || 0),
        ),
      );
    },
    {
      logLabel: "Failed to load recipes:",
      errorPrefix: "Failed to load recipes",
      onError: () => {
        allRecipes.value = [];
      },
    },
  );
});

const skillsWithRecipes = computed(() => {
  return allSkills.value.filter(
    (skill) => (skillRecipeCounts.value[skill.name] || 0) > 0,
  );
});

// Unified search for client-side filtering (when a skill is selected)
const { query, filtered: skillFilteredRecipes } = useDataBrowserSearch(
  allRecipes,
  {
    searchText: (r) => combineFields(r.name, r.description, r.skill),
    applyFilters: (r, q) =>
      checkSkillFilter(r.skill, q) && checkLevelFilter(r.skill_level_req, q),
  },
);

// For "All Skills" mode, do Tauri search on query change
let searchTimer: ReturnType<typeof setTimeout> | null = null;
const tauriSearchResults = ref<RecipeInfo[]>([]);

watch(query, (val) => {
  if (selectedSkillFilter.value !== "All") return; // client-side handles it
  if (searchTimer) clearTimeout(searchTimer);
  if (!val.trim()) {
    searchRequest.invalidate();
    tauriSearchResults.value = [];
    return;
  }
  // Invalidate any in-flight search now, not when the timer fires.
  searchRequest.invalidate({ clearLoading: false });
  searchTimer = setTimeout(() => doSearch(val.trim()), 250);
});

async function doSearch(q: string) {
  await searchRequest.run(
    async (request) => {
      const found = await store.searchRecipes(q, 50);
      request.install(tauriSearchResults, found);
    },
    {
      logLabel: "Recipe search failed:",
      errorPrefix: "Search failed",
      // A failed search must not keep showing the previous query's rows
      // as this query's results.
      onError: () => {
        tauriSearchResults.value = [];
      },
    },
  );
}

const filteredRecipes = computed(() => {
  if (selectedSkillFilter.value === "All") {
    return tauriSearchResults.value;
  }
  return skillFilteredRecipes.value;
});

watch(filteredRecipes, () => {
  selectedIndex.value = 0;
});

useKeyboard({
  listNavigation: {
    items: filteredRecipes,
    selectedIndex,
    onConfirm: (idx: number) => {
      const recipe = filteredRecipes.value[idx];
      if (recipe) selectRecipe(recipe);
    },
    scrollContainerRef: listRef,
  },
});

async function selectRecipe(recipe: RecipeInfo) {
  selected.value = recipe;
  iconSrc.value = null;
  dataBrowserStore.addToHistory({
    type: "recipe",
    reference: recipe.name,
    label: recipe.name,
  });
  sources.value = null;
  ingredientItems.value = {};
  resultItems.value = {};

  // Invalidate any previous selection's in-flight detail loads.
  invalidateSources();
  iconRequest.invalidate();
  ingredientRequest.invalidate();
  resultRequest.invalidate();

  // Load cost breakdown
  recipeCost.calculate(recipe);

  // Load sources
  void runSources(
    async (request) => {
      const s = await store.getRecipeSources(recipe.id);
      request.install(sources, s);
    },
    {
      logLabel: "Sources fetch failed:",
      errorPrefix: "Failed to load sources",
    },
  );

  // Load icon if present
  const iconId = recipe.icon_id;
  if (iconId) {
    void iconRequest.run(
      async (request) => {
        const path = await store.getIconPath(iconId);
        request.install(iconSrc, convertFileSrc(path));
      },
      { logLabel: "Icon fetch failed:" },
    );
  }

  // Load ingredient items
  if (recipe.ingredient_item_ids.length > 0) {
    const ingredientIds = recipe.ingredient_item_ids.map(String);
    void ingredientRequest.run(
      async (request) => {
        const resolved = await store.resolveItemsBatch(ingredientIds);
        request.install(ingredientItems, resolved);
      },
      { logLabel: "Failed to load ingredient items:" },
    );
  }

  // Load result items
  if (recipe.result_item_ids.length > 0) {
    const resultIds = recipe.result_item_ids.map(String);
    void resultRequest.run(
      async (request) => {
        const resolved = await store.resolveItemsBatch(resultIds);
        request.install(resultItems, resolved);
      },
      { logLabel: "Failed to load result items:" },
    );
  }
}

function clearSelection() {
  selected.value = null;
  iconSrc.value = null;
  invalidateSources();
  iconRequest.invalidate();
  ingredientRequest.invalidate();
  resultRequest.invalidate();
  sources.value = null;
  ingredientItems.value = {};
  resultItems.value = {};
}

// Navigate to a specific recipe when navTarget changes
watch(
  () => props.navTarget,
  async (target) => {
    if (!target || target.type !== "recipe") return;
    const name = String(target.id);
    if (selected.value?.name === name) return;
    const selectedAtStart = selected.value?.name ?? null;

    const recipe = await store.resolveRecipe(name);
    // A newer navigation (or a manual selection) superseded this one
    // while resolving: installing now would overwrite the newer intent.
    const current = props.navTarget;
    if (!current || current.type !== "recipe" || String(current.id) !== name)
      return;
    if ((selected.value?.name ?? null) !== selectedAtStart) return;
    if (recipe) {
      query.value = recipe.name;
      selectRecipe(recipe);
    }
  },
  { immediate: true },
);
</script>
