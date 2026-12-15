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
          class="px-2 py-1 text-xs bg-accent-gold/20 border border-accent-gold/40 text-accent-gold rounded cursor-pointer hover:bg-accent-gold/30 shrink-0"
          @click="showCreate = true"
        >
          + New
        </button>
        <button
          v-if="store.activePreset"
          class="px-1.5 py-1 text-xs bg-surface-elevated border border-border-default text-text-secondary rounded cursor-pointer hover:bg-surface-hover shrink-0"
          @click="showRename = true"
        >
          Rename
        </button>
        <button
          v-if="store.activePreset"
          class="px-1.5 py-1 text-xs bg-surface-elevated border border-border-default text-text-secondary rounded cursor-pointer hover:bg-surface-hover shrink-0"
          @click="showClone = true"
        >
          Clone
        </button>
        <button
          v-if="store.activePreset"
          class="px-1.5 py-1 text-xs bg-red-900/20 border border-red-700/40 text-red-400 rounded cursor-pointer hover:bg-red-900/30 shrink-0"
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
        :disabled="importingEquipped"
        title="Fill slots from your character's equipped gear (latest items report)"
        @click="openImportEquipped"
      >
        {{ importingEquipped ? "Loading…" : "Import Equipped" }}
      </button>
      <span v-if="exportMessage" class="text-xs text-accent-gold">{{
        exportMessage
      }}</span>
      <span v-if="importError" class="text-xs text-red-400">{{
        importError
      }}</span>
      <span
        v-if="equipMessage"
        class="text-xs"
        :class="equipError ? 'text-red-400' : 'text-accent-gold'"
        >{{ equipMessage }}</span
      >
    </div>

    <!-- Auto-fill from remembered gear skipped some slots; the picker is open. -->
    <div
      v-if="skippedGearNotice"
      class="text-xs text-amber-300/90 bg-amber-500/10 border border-amber-500/30 rounded px-2 py-1.5 leading-snug shrink-0"
    >
      {{ skippedGearNotice }}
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
            class="bg-surface-elevated border border-border-default rounded px-1.5 py-0.5 text-xs text-text-primary w-12 text-center"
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
      :show="showImportEquipped"
      :slots="equipCandidates"
      :remembered="equipRemembered"
      @update:show="showImportEquipped = $event"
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
import {
  useBuildPlannerStore,
  type RememberedGearPrompt,
  type RememberedGearSkip,
  type RememberedGearSkipReason,
} from "../../../stores/buildPlannerStore";
import { EQUIPMENT_SLOTS, RARITY_DEFS } from "../../../types/buildPlanner";
import { useViewPrefs } from "../../../composables/useViewPrefs";
import StyledSelect from "../../Shared/StyledSelect.vue";
import ModalDialog from "../../Shared/ModalDialog.vue";
import PaperDollSlot from "./PaperDollSlot.vue";
import PaperDollStats from "./PaperDollStats.vue";
import AbilityBarSummary from "./AbilityBarSummary.vue";
import ImportEquippedDialog from "./ImportEquippedDialog.vue";
import type {
  EquippedSlotCandidates,
  EquippedSelection,
} from "../../../types/buildPlanner";

const store = useBuildPlannerStore();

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
const showImportEquipped = ref(false);
const importingEquipped = ref(false);
const equipCandidates = ref<EquippedSlotCandidates[]>([]);
const equipRemembered = ref<Record<string, number>>({});
const exportMessage = ref("");
const importError = ref("");
const equipMessage = ref("");
const equipError = ref(false);
/** Skips reported by the create flow, kept so the notice can track filled slots. */
const skippedSlots = ref<RememberedGearSkip[]>([]);
/** A retry could not open the picker; the notice must not promise one (U-M2). */
const gearPickerUnavailable = ref(false);
/** Build the notice belongs to, so a preset switch retires it (M3). */
const noticePresetId = ref<number | null>(null);
/** Identity a confirmed picker loadout must still match at apply time (L3). */
const activePromptIdentity = ref<{
  presetId: number;
  characterId: string;
} | null>(null);
/**
 * A picker confirm belongs to the create-flow prompt until it is applied.
 * Deliberately not cleared by clearGearNotice: a preset switch clears the
 * identity but must still make a late confirm fail the apply-time guard (B-M).
 */
const gearPromptAwaitingConfirm = ref(false);
/** Dedupe the two immediate watchers firing for the same prompt (LOW). */
let handledPromptKey = "";

const skipReasonLabels: Record<RememberedGearSkipReason, string> = {
  "no-remembered": "no saved pick",
  "no-candidate": "not in report",
  "ambiguous-type": "multiple copies",
  "augment-uncertain": "augment unclear",
  "apply-failed": "apply failed — recheck",
  "fetch-failed": "gear report unavailable",
  "switched-away": "review after switching back",
};

function gearNotice(
  skipped: RememberedGearSkip[],
  pickerAvailable = true,
): string {
  const labelFor = (id: string) =>
    id === ""
      ? "Equipped gear"
      : id === "mods"
        ? "Gear mods"
        : (EQUIPMENT_SLOTS.find((s) => s.id === id)?.label ?? id);
  const shown = skipped
    .slice(0, 3)
    .map((s) => `${labelFor(s.slotId)} — ${skipReasonLabels[s.reason]}`);
  const extra = skipped.length > 3 ? ` +${skipped.length - 3} more` : "";
  const action = pickerAvailable
    ? "Review in the picker."
    : "Picker unavailable — check the gear report first.";
  return `Couldn't auto-fill ${skipped.length} slot${skipped.length === 1 ? "" : "s"}: ${shown.join(", ")}${extra}. ${action}`;
}

// Reconcile against the live slot items: a slot the user has since filled (via
// the picker or the paper doll) is no longer outstanding (L6).
const outstandingSkips = computed(() => {
  // selectPreset swaps activePreset before slotItems reloads; without this
  // self-guard the notice cross-filters another build's items (L4).
  if (
    noticePresetId.value === null ||
    noticePresetId.value !== store.activePreset?.id
  )
    return [];
  return skippedSlots.value.filter(
    (s) =>
      !store.slotItems.some(
        (si) => si.equip_slot === s.slotId && si.item_id !== 0,
      ),
  );
});
const skippedGearNotice = computed(() =>
  outstandingSkips.value.length > 0
    ? gearNotice(outstandingSkips.value, !gearPickerUnavailable.value)
    : "",
);

function clearGearNotice() {
  skippedSlots.value = [];
  noticePresetId.value = null;
  activePromptIdentity.value = null;
  gearPickerUnavailable.value = false;
}

/**
 * Consume a create-flow gear prompt. A prompt armed while the user was on a
 * different build is left pending until that build is selected again (M2).
 */
async function handleGearPrompt(prompt: RememberedGearPrompt) {
  const token = prompt.token;
  const stillOurs = () => store.pendingGearPrompt?.token === token;
  const consume = () => {
    if (stillOurs()) store.pendingGearPrompt = null;
  };
  if (
    prompt.skipped.length === 0 ||
    prompt.characterId !== store.characterId ||
    !stillOurs()
  ) {
    consume();
    return;
  }
  if (prompt.presetId !== store.activePreset?.id) return;
  const key = `${token}:${prompt.presetId}`;
  if (handledPromptKey === key) return;
  handledPromptKey = key;
  skippedSlots.value = prompt.skipped;
  noticePresetId.value = prompt.presetId;
  activePromptIdentity.value = {
    presetId: prompt.presetId,
    characterId: prompt.characterId,
  };
  // Arm as soon as a prompt-driven confirm is outstanding, including when the
  // picker was already open/in flight; otherwise a preset switch during that
  // fetch disarms the guard and a stale confirm applies to the wrong build.
  gearPromptAwaitingConfirm.value = true;
  const pickerWasOpen = showImportEquipped.value;
  const opened = await openImportEquipped();
  if (store.pendingGearPrompt && !stillOurs()) {
    if (opened) showImportEquipped.value = false;
    activePromptIdentity.value = null;
    gearPromptAwaitingConfirm.value = false;
    return;
  }
  if (
    !stillOurs() ||
    prompt.presetId !== store.activePreset?.id ||
    prompt.characterId !== store.characterId
  ) {
    if (opened) showImportEquipped.value = false;
    activePromptIdentity.value = null;
    gearPromptAwaitingConfirm.value = false;
    consume();
    return;
  }
  if (!opened && !pickerWasOpen) {
    // Keep the reported skips (doc intent) but reword the notice: no picker
    // is available for a failed/no-gear retry fetch (U-M2).
    gearPickerUnavailable.value = true;
    gearPromptAwaitingConfirm.value = false;
  } else {
    gearPickerUnavailable.value = false;
  }
  consume();
}

// Every preset switch retires the previous build's notice, and re-fires a
// prompt that was waiting for the build now being selected (M2/M3).
watch(
  () => store.activePreset?.id ?? null,
  (id) => {
    if (id !== noticePresetId.value) clearGearNotice();
    const waiting = store.pendingGearPrompt;
    if (id != null && waiting?.presetId === id) void handleGearPrompt(waiting);
  },
  { immediate: true },
);

watch(
  () => store.pendingGearPrompt,
  (prompt) => {
    if (prompt) void handleGearPrompt(prompt);
  },
  { immediate: true },
);

// Sentinel skips have no matching slot item, so reconcile them when a new
// item lands on the build the notice belongs to (LOW).
watch(
  () => store.slotItems.length,
  (count, previous) => {
    if (
      count > previous &&
      noticePresetId.value === store.activePreset?.id &&
      skippedSlots.value.some((s) => s.slotId === "" || s.slotId === "mods")
    )
      skippedSlots.value = skippedSlots.value.filter(
        (s) => s.slotId !== "" && s.slotId !== "mods",
      );
  },
);

// Cancel or confirm closes the picker; a later manual picker must start with
// no prompt session, otherwise a stale identity blocks its confirm (H1).
watch(
  () => showImportEquipped.value,
  (open) => {
    if (!open) {
      gearPromptAwaitingConfirm.value = false;
      activePromptIdentity.value = null;
    }
  },
);

function onPresetChange(val: string) {
  // The active-preset watcher clears the notice only on a real switch;
  // re-picking the current build must not drop it (B-L1).
  const id = Number(val);
  const preset = store.presets.find((p) => p.id === id);
  if (preset)
    void store
      .selectPreset(preset)
      .catch((e) => console.warn("[buildPlanner] Select preset failed:", e));
}

async function handleCreate(name: string) {
  if (!name) return;
  await store.createPreset(name);
}

async function handleRename(name: string) {
  if (!name || name === store.activePreset?.name) return;
  await store.updatePreset({ name });
}

async function handleClone(name: string) {
  if (!name || !store.activePreset) return;
  await store.clonePreset(store.activePreset.id, name);
}

async function handleExport() {
  if (!store.activePreset) return;
  try {
    const code = await store.exportPreset(store.activePreset.id);
    await navigator.clipboard.writeText(code);
    exportMessage.value = "Copied to clipboard!";
    setTimeout(() => {
      exportMessage.value = "";
    }, 3000);
  } catch (e) {
    exportMessage.value = `Export failed: ${e}`;
    setTimeout(() => {
      exportMessage.value = "";
    }, 5000);
  }
}

async function handleImport(code: string) {
  if (!code) return;
  importError.value = "";
  try {
    await store.importPreset(code);
  } catch (e) {
    importError.value = `${e}`;
    setTimeout(() => {
      importError.value = "";
    }, 5000);
  }
}

async function handleDelete() {
  if (!store.activePreset) return;
  // A rejected/cancelled delete must keep the notice; a successful delete
  // clears it via the active-preset watcher (B-L1).
  await store.deletePreset(store.activePreset.id);
}

/** Returns true only when the picker actually opened (L7). */
async function openImportEquipped(): Promise<boolean> {
  if (
    !store.activePreset ||
    importingEquipped.value ||
    showImportEquipped.value
  )
    return false;
  importingEquipped.value = true;
  equipMessage.value = "";
  equipError.value = false;
  let opened = false;
  try {
    const result = await store.fetchEquippedCandidates();
    if (result.reason === "no-character") {
      equipError.value = true;
      equipMessage.value = "No active character selected.";
    } else if (result.reason === "no-gear") {
      equipError.value = true;
      equipMessage.value =
        "No equippable items found — import an items report first.";
    } else if (result.reason === null) {
      equipCandidates.value = result.slots;
      equipRemembered.value = result.remembered;
      showImportEquipped.value = true;
      gearPickerUnavailable.value = false;
      opened = true;
    }
  } catch (e) {
    equipError.value = true;
    equipMessage.value = `Load failed: ${e}`;
  } finally {
    importingEquipped.value = false;
    if (equipError.value)
      setTimeout(() => {
        equipMessage.value = "";
      }, 5000);
  }
  return opened;
}

async function handleImportEquipped(selections: EquippedSelection[]) {
  equipMessage.value = "";
  equipError.value = false;
  // A prompt-driven confirm must still match the build/character that armed
  // it; a cleared identity means the build changed while the picker was open
  // and applying these candidates would target the wrong preset (B-M).
  if (gearPromptAwaitingConfirm.value) {
    const identity = activePromptIdentity.value;
    if (
      !identity ||
      identity.presetId !== store.activePreset?.id ||
      identity.characterId !== store.characterId
    ) {
      equipError.value = true;
      equipMessage.value =
        "Build changed while the picker was open — reopen Import Equipped.";
      activePromptIdentity.value = null;
      gearPromptAwaitingConfirm.value = false;
      setTimeout(() => {
        equipMessage.value = "";
      }, 5000);
      return;
    }
  }
  // Leave skippedSlots intact: the computed notice drops slots now filled (L6).
  try {
    const count = await store.applyEquippedGear(
      selections,
      activePromptIdentity.value ?? undefined,
    );
    equipMessage.value = `Imported ${count} slot${count === 1 ? "" : "s"}.`;
    if (count > 0) {
      // Sentinel skips never match a slot item; clear them on a successful
      // import instead of leaving them outstanding forever (LOW).
      skippedSlots.value = skippedSlots.value.filter(
        (s) => s.slotId !== "" && s.slotId !== "mods",
      );
    }
  } catch (e) {
    equipError.value = true;
    equipMessage.value = `Import failed: ${e}`;
  } finally {
    activePromptIdentity.value = null;
    gearPromptAwaitingConfirm.value = false;
    setTimeout(() => {
      equipMessage.value = "";
    }, 5000);
  }
}

async function onRarityChange(val: string) {
  await store.updatePreset({ target_rarity: val });
  await store.onBuildParamsChanged();
}

async function onPrimarySkillChange(val: string) {
  await store.updatePreset({ skill_primary: val || null });
  await store.onBuildParamsChanged();
}

async function onSecondarySkillChange(val: string) {
  await store.updatePreset({ skill_secondary: val || null });
  await store.onBuildParamsChanged();
}

async function onLevelChange(e: Event) {
  const val = Number((e.target as HTMLInputElement).value);
  if (val >= 1 && val <= 125) {
    await store.updatePreset({ target_level: val });
    await store.onBuildParamsChanged();
  }
}
</script>
