<template>
  <div class="flex flex-col gap-3 h-full overflow-hidden">
    <div class="flex items-center gap-3">
      <BuildCompleteness v-if="store.activePreset" />
    </div>

    <!-- Shared write-failure surface for every commitFull-backed planner action
         (mods, slot items/props, abilities, CP recipes, build fields). -->
    <div
      v-if="store.writeError"
      role="alert"
      class="flex items-center justify-between gap-2 text-xs text-red-400 bg-red-900/20 border border-red-700/40 rounded px-2 py-1.5 leading-snug shrink-0"
    >
      <span>{{ store.writeError.message }}</span>
      <button
        class="px-2 py-0.5 rounded border border-red-700/50 hover:bg-red-900/40 cursor-pointer shrink-0"
        @click="store.clearWriteError()"
      >
        Dismiss
      </button>
    </div>

    <!-- No preset selected -->
    <div
      v-if="!store.activePreset"
      class="flex flex-col items-center justify-center h-full gap-3"
    >
      <EmptyState
        primary="No build selected"
        :secondary="
          store.presets.length > 0
            ? 'Select an existing build below or create a new one.'
            : 'Create a new build to start planning.'
        "
      />
      <StyledSelect
        v-if="store.presets.length > 0"
        :model-value="''"
        :options="presetOptions"
        placeholder="Select an existing build..."
        size="sm"
        class="w-64"
        @update:model-value="onSelectPreset"
      />
      <button
        class="px-3 py-1.5 text-sm bg-accent-gold/20 border border-accent-gold/40 text-accent-gold rounded cursor-pointer hover:bg-accent-gold/30"
        @click="showCreate = true"
      >
        + New Build
      </button>
      <span v-if="createError" class="text-xs text-red-400">{{
        createError
      }}</span>
    </div>

    <!-- Three-panel PaneLayout -->
    <PaneLayout
      v-else
      screen-key="build-planner"
      :left-pane="{ title: 'Equipment', fixedWidth: 280 }"
      :right-pane="{
        title: 'Build Summary',
        defaultWidth: 550,
        minWidth: 300,
        maxWidth: 900,
      }"
    >
      <template #left>
        <PaperDollLayout />
      </template>

      <!-- Center: mod browser (slot selected) or global catalog search -->
      <div class="flex flex-col h-full min-h-0">
        <SlotDetailPanel v-if="store.selectedSlot" />
        <GlobalModSearch v-else />
      </div>

      <template #right>
        <BuildSummary />
      </template>
    </PaneLayout>

    <ModalDialog
      v-if="!store.activePreset"
      :show="showCreate"
      title="New Build"
      placeholder="Build name"
      confirm-label="Create"
      @update:show="showCreate = $event"
      @confirm="handleCreate"
    />
  </div>
</template>

<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useBuildPlannerStore } from "../../../stores/buildPlannerStore";
import { useTransientMessage } from "../../../composables/useTransientMessage";
import { useSettingsStore } from "../../../stores/settingsStore";
import EmptyState from "../../Shared/EmptyState.vue";
import ModalDialog from "../../Shared/ModalDialog.vue";
import PaneLayout from "../../Shared/PaneLayout.vue";
import StyledSelect from "../../Shared/StyledSelect.vue";
import PaperDollLayout from "./PaperDollLayout.vue";
import SlotDetailPanel from "./SlotDetailPanel.vue";
import BuildCompleteness from "./BuildCompleteness.vue";
import BuildSummary from "./BuildSummary.vue";
import GlobalModSearch from "./GlobalModSearch.vue";

const store = useBuildPlannerStore();
const settings = useSettingsStore();
const showCreate = ref(false);

// The selector normally lives in PaperDollLayout, which unmounts in this empty
// branch. Offer it here too so existing builds stay reachable (M4).
const presetOptions = computed(() =>
  store.presets.map((p) => ({ value: String(p.id), label: p.name })),
);

function onSelectPreset(val: string) {
  const preset = store.presets.find((p) => p.id === Number(val));
  if (preset)
    void store
      .selectPreset(preset)
      .catch((e) => setCreateError(`Select failed: ${e}`));
}

const { message: createError, setMessage: setCreateError } =
  useTransientMessage(5000);

async function handleCreate(name: string) {
  if (!name) return;
  // The create modal belongs to the empty state; close it before the async
  // create so selecting the new build cannot leave it over the active screen.
  showCreate.value = false;
  try {
    await store.createPreset(name);
  } catch (e) {
    setCreateError(`Create failed: ${e}`);
  }
}

async function reloadForCharacter() {
  store.clearForCharacter();
  const identity = await store.resolveCharacterIdentity();
  if (!identity) return;
  await Promise.all([store.loadCombatSkills(), store.loadPresets()]);
  // Auto-select the first preset if available
  if (!store.activePreset && store.presets.length > 0) {
    await store.selectPreset(store.presets[0]);
  }
}

onMounted(() => {
  void reloadForCharacter().catch((e) =>
    console.warn("[buildPlanner] Initial load failed:", e),
  );
});

watch(
  () => store.activePreset?.id ?? null,
  (id) => {
    if (id !== null) showCreate.value = false;
  },
);

watch(
  [
    () => settings.settings.activeCharacterName,
    () => settings.settings.activeServerName,
  ],
  () => {
    void reloadForCharacter().catch((e) =>
      console.warn("[buildPlanner] Reload for character failed:", e),
    );
  },
);
</script>
