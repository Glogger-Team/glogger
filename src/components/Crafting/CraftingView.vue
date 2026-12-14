<template>
  <PaneLayout screen-key="crafting">
    <div class="h-full min-h-0 flex flex-col">
      <div class="flex-1 min-h-0 h-full">
        <!-- visited+v-show keep-alive (EconomicsView precedent): sub-tabs stay mounted so
             switching back shows cached data instead of remounting (onMounted reload) with a flash. -->
        <!-- v-show sits on plain wrapper divs, NOT on the components: a component vnode
             carrying `v-show` always has `dirs` set, and Vue's shouldUpdateComponent
             returns true whenever nextVNode.dirs is set — so every switch was forcing
             a full re-render of all 10 mounted tabs (the ~55ms longtask). Plain-element
             v-show flips only `display`, leaving hidden tabs untouched. -->
        <div v-show="activeTab === 'quick-calc'" class="h-full">
          <QuickCalcTab v-if="visited.has('quick-calc')" />
        </div>
        <div v-show="activeTab === 'projects'" class="h-full">
          <ProjectsTab v-if="visited.has('projects')" />
        </div>
        <div v-show="activeTab === 'leveling'" class="h-full">
          <LevelingTab
            v-if="visited.has('leveling')"
            :active="isActive && activeTab === 'leveling'"
          />
        </div>
        <div v-show="activeTab === 'history'" class="h-full">
          <HistoryTab
            v-if="visited.has('history')"
            :active="isActive && activeTab === 'history'"
          />
        </div>
        <div v-show="activeTab === 'cooks-helper'" class="h-full">
          <CooksHelperTab v-if="visited.has('cooks-helper')" />
        </div>
        <div v-show="activeTab === 'brewery'" class="h-full">
          <BreweryTab v-if="visited.has('brewery')" />
        </div>
        <div v-show="activeTab === 'skills'" class="h-full">
          <SkillsTab
            v-if="visited.has('skills')"
            :active="isActive && activeTab === 'skills'"
          />
        </div>
        <div v-show="activeTab === 'recipe-book'" class="h-full">
          <RecipeBookTab v-if="visited.has('recipe-book')" />
        </div>
        <div v-show="activeTab === 'dynamic-items'" class="h-full">
          <DynamicItemsTab v-if="visited.has('dynamic-items')" />
        </div>
      </div>
    </div>
  </PaneLayout>
</template>

<script setup lang="ts">
import { computed, reactive, watch } from "vue";
import PaneLayout from "../Shared/PaneLayout.vue";
import QuickCalcTab from "./QuickCalcTab.vue";
import ProjectsTab from "./ProjectsTab.vue";
import LevelingTab from "./LevelingTab.vue";
import HistoryTab from "./HistoryTab.vue";
import CooksHelperTab from "./CooksHelperTab.vue";
import BreweryTab from "./BreweryTab.vue";
import SkillsTab from "./SkillsTab.vue";
import RecipeBookTab from "./RecipeBookTab.vue";
import DynamicItemsTab from "./DynamicItemsTab.vue";

const props = withDefaults(
  defineProps<{
    activeTab: string;
    active?: boolean;
  }>(),
  { active: true },
);

// Top-level visibility ANDed with the local sub-tab below: a hidden Crafting
// view leaves every child inactive even when its sub-tab is selected
// (EconomicsView precedent).
const isActive = computed(() => props.active !== false);

// Keep-alive set (EconomicsView precedent): first visit mounts, later visits reuse.
const visited = reactive(new Set<string>([props.activeTab]));
watch(
  () => props.activeTab,
  (tab) => {
    visited.add(tab);
  },
);
</script>
