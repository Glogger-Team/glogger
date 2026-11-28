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
        <div v-show="activeTab === 'quick-calc'"><QuickCalcTab v-if="visited.has('quick-calc')" /></div>
        <div v-show="activeTab === 'projects'"><ProjectsTab v-if="visited.has('projects')" /></div>
        <div v-show="activeTab === 'leveling'"><LevelingTab v-if="visited.has('leveling')" /></div>
        <div v-show="activeTab === 'history'"><HistoryTab v-if="visited.has('history')" /></div>
        <div v-show="activeTab === 'work-orders'"><WorkOrdersTab v-if="visited.has('work-orders')" /></div>
        <div v-show="activeTab === 'cooks-helper'"><CooksHelperTab v-if="visited.has('cooks-helper')" /></div>
        <div v-show="activeTab === 'brewery'"><BreweryTab v-if="visited.has('brewery')" /></div>
        <div v-show="activeTab === 'skills'"><SkillsTab v-if="visited.has('skills')" /></div>
        <div v-show="activeTab === 'recipe-book'"><RecipeBookTab v-if="visited.has('recipe-book')" /></div>
        <div v-show="activeTab === 'dynamic-items'"><DynamicItemsTab v-if="visited.has('dynamic-items')" /></div>
      </div>
    </div>
  </PaneLayout>
</template>

<script setup lang="ts">
import { reactive, watch } from "vue";
import PaneLayout from "../Shared/PaneLayout.vue";
import QuickCalcTab from "./QuickCalcTab.vue";
import ProjectsTab from "./ProjectsTab.vue";
import LevelingTab from "./LevelingTab.vue";
import HistoryTab from "./HistoryTab.vue";
import WorkOrdersTab from "./WorkOrdersTab.vue";
import CooksHelperTab from "./CooksHelperTab.vue";
import BreweryTab from "./BreweryTab.vue";
import SkillsTab from "./SkillsTab.vue";
import RecipeBookTab from "./RecipeBookTab.vue";
import DynamicItemsTab from "./DynamicItemsTab.vue";

const props = defineProps<{
  activeTab: string;
}>();

// Keep-alive set (EconomicsView precedent): first visit mounts, later visits reuse.
const visited = reactive(new Set<string>([props.activeTab]));
watch(() => props.activeTab, (tab) => { visited.add(tab); });
</script>
