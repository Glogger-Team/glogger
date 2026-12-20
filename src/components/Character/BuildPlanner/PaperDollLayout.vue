<template>
  <div class="flex flex-col h-full min-h-0 gap-3 px-2 py-2">
    <!-- Build selector -->
    <div class="flex flex-col gap-1.5 shrink-0">
      <StyledSelect
        :model-value="String(store.activePreset?.id ?? '')"
        :options="presetOptions"
        placeholder="Select a build..."
        size="sm"
        class="w-full"
        @update:model-value="onPresetChange"
      />
      <div class="flex items-center gap-2">
        <button
          class="px-2 py-1 text-xs bg-accent-gold/20 border border-accent-gold/40 text-accent-gold rounded cursor-pointer hover:bg-accent-gold/30 shrink-0 disabled:opacity-50 disabled:cursor-not-allowed"
          :disabled="store.presetLoadError"
          @click="showCreate = true"
        >
          + New
        </button>
        <button
          v-if="store.activePreset"
          class="px-1.5 py-1 text-xs bg-surface-elevated border border-border-default text-text-secondary rounded cursor-pointer hover:bg-surface-hover shrink-0 disabled:opacity-50 disabled:cursor-not-allowed"
          :disabled="store.presetLoadError"
          @click="showRename = true"
        >
          Rename
        </button>
        <button
          v-if="store.activePreset"
          class="px-1.5 py-1 text-xs bg-surface-elevated border border-border-default text-text-secondary rounded cursor-pointer hover:bg-surface-hover shrink-0 disabled:opacity-50 disabled:cursor-not-allowed"
          :disabled="store.presetLoadError"
          @click="showClone = true"
        >
          Clone
        </button>
        <button
          v-if="store.activePreset"
          class="px-1.5 py-1 text-xs bg-red-900/20 border border-red-700/40 text-red-400 rounded cursor-pointer hover:bg-red-900/30 shrink-0 disabled:opacity-50 disabled:cursor-not-allowed"
          :disabled="store.presetLoadError"
          @click="showDelete = true"
        >
          Del
        </button>
      </div>
    </div>

    <!-- Import/Export row -->
    <div class="flex items-center gap-2 shrink-0">
      <button
        v-if="store.activePreset"
        class="px-2 py-1 text-xs bg-surface-elevated border border-border-default text-text-secondary rounded cursor-pointer hover:bg-surface-hover"
        @click="handleExport"
      >
        Export
      </button>
      <button
        class="px-2 py-1 text-xs bg-surface-elevated border border-border-default text-text-secondary rounded cursor-pointer hover:bg-surface-hover"
        @click="showImport = true"
      >
        Import
      </button>
      <button
        v-if="store.activePreset"
        class="px-2 py-1 text-xs bg-surface-elevated border border-border-default text-text-secondary rounded cursor-pointer hover:bg-surface-hover disabled:opacity-50 disabled:cursor-wait"
        :disabled="importingEquipped || store.presetLoadError"
        title="Fill slots from your character's equipped gear (latest items report)"
        @click="openImportEquipped()"
      >
        {{ importingEquipped ? "Loading…" : "Import Equipped" }}
      </button>
      <span v-if="exportMessage" class="text-xs text-accent-gold">{{
        exportMessage
      }}</span>
      <span v-if="importError" class="text-xs text-red-400">{{
        importError
      }}</span>
      <span v-if="actionError" class="text-xs text-red-400">{{
        actionError
      }}</span>
      <span
        v-if="equipMessage"
        class="text-xs"
        :class="equipError ? 'text-red-400' : 'text-accent-gold'"
        >{{ equipMessage }}</span
      >
    </div>

    <!-- Slots the backend could not auto-fill; the picker may be open for review. -->
    <div
      v-if="skippedGearNotice"
      class="text-xs text-amber-300/90 bg-amber-500/10 border border-amber-500/30 rounded px-2 py-1.5 leading-snug shrink-0"
    >
      {{ skippedGearNotice }}
    </div>

    <!-- A failed aggregate read leaves the children empty; edits are paused so
         the empty arrays cannot overwrite the stored build (B10 M2). -->
    <div
      v-if="store.presetLoadError"
      class="flex items-center justify-between gap-2 text-xs text-red-400 bg-red-900/20 border border-red-700/40 rounded px-2 py-1.5 leading-snug shrink-0"
    >
      <span>Build data failed to load — edits are paused.</span>
      <button
        class="px-2 py-0.5 rounded border border-red-700/50 hover:bg-red-900/40 cursor-pointer shrink-0"
        @click="store.retryPresetLoad()"
      >
        Retry
      </button>
    </div>

    <!-- Set Defaults (collapsible) -->
    <div v-if="store.activePreset" class="shrink-0">
      <button
        class="flex items-center gap-1 text-[10px] font-semibold text-text-muted uppercase tracking-wider cursor-pointer hover:text-text-secondary w-full"
        @click="showDefaults = !showDefaults"
      >
        <span
          class="transition-transform"
          :class="showDefaults ? 'rotate-90' : ''"
          >&#9654;</span
        >
        Set Defaults
      </button>
      <div v-if="showDefaults" class="flex flex-col gap-1.5 mt-1 pl-3">
        <!-- Rarity + Level -->
        <div class="flex items-center gap-2">
          <label class="text-[10px] text-text-muted">Rarity</label>
          <StyledSelect
            :model-value="store.activePreset.target_rarity"
            :options="rarityOptions"
            size="xs"
            @update:model-value="onRarityChange"
          />
          <label class="text-[10px] text-text-muted ml-1">Lv</label>
          <input
            type="number"
            :value="store.activePreset.target_level"
            min="1"
            max="125"
            :disabled="store.presetLoadError"
            class="bg-surface-elevated border border-border-default rounded px-1.5 py-0.5 text-xs text-text-primary w-12 text-center disabled:opacity-50"
            @change="onLevelChange"
          />
        </div>
        <!-- Default combat skills — applied to every slot unless overridden per-item -->
        <div class="flex items-center gap-2">
          <label class="text-[10px] text-text-muted">Skill 1</label>
          <StyledSelect
            :model-value="store.activePreset.skill_primary ?? ''"
            :options="combatSkillOptions"
            size="xs"
            searchable
            search-placeholder="Type a skill..."
            class="flex-1"
            @update:model-value="onPrimarySkillChange"
          />
        </div>
        <div class="flex items-center gap-2">
          <label class="text-[10px] text-text-muted">Skill 2</label>
          <StyledSelect
            :model-value="store.activePreset.skill_secondary ?? ''"
            :options="combatSkillOptions"
            size="xs"
            searchable
            search-placeholder="Type a skill..."
            class="flex-1"
            @update:model-value="onSecondarySkillChange"
          />
        </div>
      </div>
    </div>

    <!-- Paper Doll Grid (collapsible) -->
    <div v-if="store.activePreset" class="shrink-0">
      <button
        class="flex items-center gap-1 text-[10px] font-semibold text-text-muted uppercase tracking-wider cursor-pointer hover:text-text-secondary w-full"
        @click="showEquipment = !showEquipment"
      >
        <span
          class="transition-transform"
          :class="showEquipment ? 'rotate-90' : ''"
          >&#9654;</span
        >
        Equipment
      </button>
      <div
        v-if="showEquipment"
        class="grid grid-cols-[auto_1fr_auto] gap-x-2 gap-y-1.5 items-start mt-1"
      >
        <!-- Left column: Armor slots -->
        <div class="flex flex-col gap-1.5 items-center">
          <PaperDollSlot
            v-for="slot in leftSlots"
            :key="slot.id"
            :slot="slot"
          />
        </div>

        <!-- Center: Stats -->
        <PaperDollStats />

        <!-- Right column: Non-armor slots -->
        <div class="flex flex-col gap-1.5 items-center">
          <PaperDollSlot
            v-for="slot in rightSlots"
            :key="slot.id"
            :slot="slot"
          />
        </div>
      </div>
    </div>

    <!-- Ability bars (collapsible) -->
    <div
      v-if="store.activePreset"
      class="flex flex-col border-t border-border-default pt-2"
      :class="showAbilities ? 'flex-1 min-h-0' : 'shrink-0'"
    >
      <button
        class="flex items-center gap-1 text-[10px] font-semibold text-text-muted uppercase tracking-wider cursor-pointer hover:text-text-secondary w-full"
        @click="showAbilities = !showAbilities"
      >
        <span
          class="transition-transform"
          :class="showAbilities ? 'rotate-90' : ''"
          >&#9654;</span
        >
        Abilities
      </button>
      <div v-if="showAbilities" class="flex-1 min-h-0 overflow-y-auto mt-1">
        <AbilityBarSummary />
      </div>
    </div>

    <!-- Dialogs -->
    <ModalDialog
      :show="showCreate"
      title="New Build"
      placeholder="Build name"
      confirm-label="Create"
      @update:show="showCreate = $event"
      @confirm="handleCreate"
    />

    <ModalDialog
      :show="showRename"
      title="Rename Build"
      placeholder="Build name"
      :initial-value="store.activePreset?.name ?? ''"
      confirm-label="Rename"
      @update:show="showRename = $event"
      @confirm="handleRename"
    />

    <ModalDialog
      :show="showClone"
      title="Clone Build"
      placeholder="Name for the clone"
      :initial-value="
        store.activePreset ? `${store.activePreset.name} (Copy)` : ''
      "
      confirm-label="Clone"
      @update:show="showClone = $event"
      @confirm="handleClone"
    />

    <ModalDialog
      :show="showImport"
      title="Import Build"
      placeholder="Paste build code here..."
      confirm-label="Import"
      @update:show="showImport = $event"
      @confirm="handleImport"
    />

    <ImportEquippedDialog
      :show="showPicker"
      :slots="equipCandidates"
      :remembered="equipRemembered"
      @update:show="setImportEquippedOpen($event)"
      @confirm="handleImportEquipped"
    />

    <ModalDialog
      :show="showDelete"
      title="Delete Build"
      type="confirm"
      :message="`Are you sure you want to delete &quot;${store.activePreset?.name}&quot;? This cannot be undone.`"
      confirm-label="Delete"
      :danger="true"
      @update:show="showDelete = $event"
      @confirm="handleDelete"
    />
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch } from "vue";
import { useBuildPlannerStore } from "../../../stores/buildPlannerStore";
import { useGearImportFlow } from "../../../composables/useGearImportFlow";
import { useTransientMessage } from "../../../composables/useTransientMessage";
import { EQUIPMENT_SLOTS, RARITY_DEFS } from "../../../types/buildPlanner";
import { useViewPrefs } from "../../../composables/useViewPrefs";
import StyledSelect from "../../Shared/StyledSelect.vue";
import ModalDialog from "../../Shared/ModalDialog.vue";
import PaperDollSlot from "./PaperDollSlot.vue";
import PaperDollStats from "./PaperDollStats.vue";
import AbilityBarSummary from "./AbilityBarSummary.vue";
import ImportEquippedDialog from "./ImportEquippedDialog.vue";

const store = useBuildPlannerStore();
const {
  showPicker,
  loading: importingEquipped,
  candidates: equipCandidates,
  remembered: equipRemembered,
  message: equipMessage,
  error: equipError,
  notice: skippedGearNotice,
  openManual: openImportEquipped,
  setPickerOpen: setImportEquippedOpen,
  confirmSelections: handleImportEquipped,
} = useGearImportFlow();

// Left column: armor slots (Head, Chest, Legs, Feet, Hands)
const leftSlots = computed(() =>
  EQUIPMENT_SLOTS.filter((s) => s.group === "armor"),
);

// Right column: non-armor slots (MainHand, OffHand, Necklace, Ring, Belt)
const rightSlots = computed(() =>
  EQUIPMENT_SLOTS.filter((s) => s.group !== "armor"),
);

const presetOptions = computed(() =>
  store.presets.map((p) => ({ value: String(p.id), label: p.name })),
);

const rarityOptions = RARITY_DEFS.map((r) => ({ value: r.id, label: r.label }));

// Default combat skills for the whole build. "None" clears the default; each
// equipment slot still falls back to these unless it sets its own skill.
const combatSkillOptions = computed(() => [
  { value: "", label: "None" },
  ...store.combatSkills
    .map((s) => ({ value: s.name, label: s.name }))
    .sort((a, b) => a.label.localeCompare(b.label)),
]);

// Collapsible section states, persisted per-install via view prefs so the
// planner reopens with the same sections shown/hidden.
const { prefs: sectionPrefs, update: updateSectionPrefs } = useViewPrefs(
  "build-planner",
  {
    showDefaults: false,
    showEquipment: true,
    showAbilities: true,
  },
);
const showDefaults = ref(sectionPrefs.value.showDefaults);
const showEquipment = ref(sectionPrefs.value.showEquipment);
const showAbilities = ref(sectionPrefs.value.showAbilities);
watch([showDefaults, showEquipment, showAbilities], ([d, e, a]) => {
  updateSectionPrefs({ showDefaults: d, showEquipment: e, showAbilities: a });
});
const showCreate = ref(false);
const showRename = ref(false);
const showClone = ref(false);
const showDelete = ref(false);
const showImport = ref(false);
// Token-guarded transient messages: only the newest may be cleared by its
// own timer (an older timer must not truncate a newer message).
const { message: exportMessage, setMessage: setExportMessage } =
  useTransientMessage(3000);
const {
  message: importError,
  setMessage: setImportError,
  clear: clearImportError,
} = useTransientMessage(5000);
const { message: actionError, setMessage: setActionError } =
  useTransientMessage(5000);
function reportActionError(action: string, e: unknown) {
  setActionError(`${action} failed: ${e}`);
}
function reportUpdateError(action: string, e: unknown) {
  // updatePreset failures are recorded in the shared writeError banner; show
  // the row message only when no shared error was recorded (reload discard).
  if (!store.writeError) reportActionError(action, e);
}
function onPresetChange(val: string) {
  // The active-preset watcher suppresses the notice on a switch away (it
  // resurrects on return); re-picking the current build must not drop it (B-L1).
  const id = Number(val);
  const preset = store.presets.find((p) => p.id === id);
  if (preset)
    void store
      .selectPreset(preset)
      .catch((e) => reportActionError("Select", e));
}

async function handleCreate(name: string) {
  if (!name) return;
  showCreate.value = false;
  try {
    await store.createPreset(name);
  } catch (e) {
    reportActionError("Create", e);
  }
}

async function handleRename(name: string) {
  if (!name || name === store.activePreset?.name) return;
  try {
    await store.updatePreset({ name });
  } catch (e) {
    reportUpdateError("Rename", e);
  }
}

async function handleClone(name: string) {
  const sourceId = store.activePreset?.id;
  if (!name || sourceId === undefined) return;
  try {
    // Clone copies the committed DB; wait for queued edits first.
    await store.flushWrites();
    if (store.activePreset?.id !== sourceId) {
      reportActionError("Clone", "build changed while saving");
      return;
    }
    await store.clonePreset(sourceId, name);
  } catch (e) {
    reportActionError("Clone", e);
  }
}

async function handleExport() {
  const presetId = store.activePreset?.id;
  if (presetId === undefined) return;
  try {
    // Export reads the committed DB; wait for queued edits first.
    await store.flushWrites();
    // A switch during the flush must not export a different build under
    // this click (the pre-await check is stale by now).
    if (store.activePreset?.id !== presetId) {
      setExportMessage("Build changed while saving — export again.", 5000);
      return;
    }
    const code = await store.exportPreset(presetId);
    await navigator.clipboard.writeText(code);
    setExportMessage("Copied to clipboard!");
  } catch (e) {
    setExportMessage(`Export failed: ${e}`, 5000);
  }
}

async function handleImport(code: string) {
  if (!code) return;
  clearImportError();
  try {
    await store.importPreset(code);
  } catch (e) {
    setImportError(`${e}`);
  }
}

async function handleDelete() {
  if (!store.activePreset) return;
  // A rejected/cancelled delete must keep the notice; a successful delete
  // drops its queued reports in the store and the watcher suppresses any
  // leftover notice for the vanished build (B-L1).
  try {
    await store.deletePreset(store.activePreset.id);
  } catch (e) {
    reportActionError("Delete", e);
  }
}

async function onRarityChange(val: string) {
  if (store.presetLoadError) return;
  try {
    await store.updatePreset({ target_rarity: val });
    await store.onBuildParamsChanged();
  } catch (e) {
    reportUpdateError("Update rarity", e);
  }
}

async function onPrimarySkillChange(val: string) {
  if (store.presetLoadError) return;
  try {
    await store.updatePreset({ skill_primary: val || null });
    await store.onBuildParamsChanged();
  } catch (e) {
    reportUpdateError("Update skill", e);
  }
}

async function onSecondarySkillChange(val: string) {
  if (store.presetLoadError) return;
  try {
    await store.updatePreset({ skill_secondary: val || null });
    await store.onBuildParamsChanged();
  } catch (e) {
    reportUpdateError("Update skill", e);
  }
}

async function onLevelChange(e: Event) {
  if (store.presetLoadError) return;
  const val = Number((e.target as HTMLInputElement).value);
  if (val >= 1 && val <= 125) {
    try {
      await store.updatePreset({ target_level: val });
      await store.onBuildParamsChanged();
    } catch (e) {
      reportUpdateError("Update level", e);
    }
  }
}
</script>
