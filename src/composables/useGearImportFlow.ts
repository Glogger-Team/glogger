import { computed, ref, watch } from "vue";
import {
  useBuildPlannerStore,
  type RememberedGearPrompt,
  type RememberedGearSkip,
  type RememberedGearSkipReason,
} from "../stores/buildPlannerStore";
import { EQUIPMENT_SLOTS } from "../types/buildPlanner";
import type {
  EquippedSelection,
  EquippedSlotCandidates,
} from "../types/buildPlanner";

export type GearImportPhase =
  "idle" | "prompting" | "picker-open" | "awaiting-confirm" | "done";

type PromptIdentity = { presetId: number; characterId: string };

const REASON_LABELS: Record<RememberedGearSkipReason, string> = {
  "no-remembered": "no saved pick",
  "no-candidate": "not in report",
  "ambiguous-type": "multiple copies",
  "augment-uncertain": "augment unclear",
  "apply-failed": "apply failed — recheck",
  "fetch-failed": "gear report unavailable",
  "switched-away": "review after switching back",
};

function noticeText(
  skipped: RememberedGearSkip[],
  pickerAvailable: boolean,
): string {
  const labelFor = (id: string) =>
    id === ""
      ? "Equipped gear"
      : id === "mods"
        ? "Gear mods"
        : (EQUIPMENT_SLOTS.find((s) => s.id === id)?.label ?? id);
  const shown = skipped
    .slice(0, 3)
    .map((s) => `${labelFor(s.slotId)} — ${REASON_LABELS[s.reason]}`);
  const extra = skipped.length > 3 ? ` +${skipped.length - 3} more` : "";
  const action = pickerAvailable
    ? "Review in the picker."
    : "Picker unavailable — check the gear report first.";
  return `Couldn't auto-fill ${skipped.length} slot${skipped.length === 1 ? "" : "s"}: ${shown.join(", ")}${extra}. ${action}`;
}

/**
 * The create-flow gear prompt and the Import Equipped picker, owned by one
 * state machine. The component renders only; all identity, retry, reconciliation
 * and consume rules live here.
 */
export function useGearImportFlow() {
  const store = useBuildPlannerStore();

  const phase = ref<GearImportPhase>("idle");
  const showPicker = ref(false);
  const loading = ref(false);
  const candidates = ref<EquippedSlotCandidates[]>([]);
  const remembered = ref<Record<string, number>>({});
  const message = ref("");
  const error = ref(false);
  const skipped = ref<RememberedGearSkip[]>([]);
  const noticePresetId = ref<number | null>(null);
  const pickerUnavailable = ref(false);

  // Non-reactive prompt session: consumed once, never inherited by a manual
  // picker (a cancelled prompt must not poison a later import).
  let identity: PromptIdentity | null = null;
  let handledKey = "";

  const outstanding = computed(() => {
    if (
      noticePresetId.value === null ||
      noticePresetId.value !== store.activePreset?.id
    )
      return [];
    return skipped.value.filter(
      (s) =>
        !store.slotItems.some(
          (si) => si.equip_slot === s.slotId && si.item_id !== 0,
        ),
    );
  });
  const notice = computed(() =>
    outstanding.value.length > 0
      ? noticeText(outstanding.value, !pickerUnavailable.value)
      : "",
  );

  function clearMessageLater() {
    setTimeout(() => {
      message.value = "";
    }, 5000);
  }

  function disarm() {
    identity = null;
    phase.value = "done";
  }

  function clearNotice() {
    skipped.value = [];
    noticePresetId.value = null;
    pickerUnavailable.value = false;
    identity = null;
  }

  /** Fetch candidates and open the picker; returns whether it actually opened. */
  async function openPicker(): Promise<boolean> {
    if (!store.activePreset || loading.value || showPicker.value) return false;
    loading.value = true;
    message.value = "";
    error.value = false;
    let opened = false;
    try {
      const result = await store.fetchEquippedCandidates();
      if (result.reason === "no-character") {
        error.value = true;
        message.value = "No active character selected.";
      } else if (result.reason === "no-gear") {
        error.value = true;
        message.value =
          "No equippable items found — import an items report first.";
      } else if (result.reason === null) {
        candidates.value = result.slots;
        remembered.value = result.remembered;
        pickerUnavailable.value = false;
        showPicker.value = true;
        opened = true;
      }
    } catch (e) {
      error.value = true;
      message.value = `Load failed: ${e}`;
    } finally {
      loading.value = false;
      if (error.value) clearMessageLater();
    }
    return opened;
  }

  /** Manual "Import Equipped" click: no prompt identity is involved. */
  async function openManual() {
    if (await openPicker()) phase.value = "picker-open";
  }

  function setPickerOpen(open: boolean) {
    if (open) return;
    // Cancel or confirm closes the picker: end any prompt session so a later
    // manual import starts clean.
    showPicker.value = false;
    if (phase.value === "awaiting-confirm" || phase.value === "prompting")
      disarm();
  }

  /** Consume a create-flow prompt, leaving it armed until its build is active. */
  async function handlePrompt(prompt: RememberedGearPrompt) {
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
    if (handledKey === key) return;
    handledKey = key;

    skipped.value = prompt.skipped;
    noticePresetId.value = prompt.presetId;
    identity = {
      presetId: prompt.presetId,
      characterId: prompt.characterId,
    };
    phase.value = "prompting";
    const pickerWasOpen = showPicker.value;
    const opened = await openPicker();

    if (store.pendingGearPrompt && !stillOurs()) {
      if (opened) showPicker.value = false;
      disarm();
      return;
    }
    if (
      !stillOurs() ||
      prompt.presetId !== store.activePreset?.id ||
      prompt.characterId !== store.characterId
    ) {
      if (opened) showPicker.value = false;
      disarm();
      consume();
      return;
    }
    if (!opened && !pickerWasOpen) {
      pickerUnavailable.value = true;
      disarm();
    } else if (opened) {
      phase.value = "awaiting-confirm";
    }
    consume();
  }

  /** Confirm the picker's selections, refusing a stale prompt identity. */
  async function confirmSelections(selections: EquippedSelection[]) {
    message.value = "";
    error.value = false;
    if (phase.value === "awaiting-confirm") {
      if (
        !identity ||
        identity.presetId !== store.activePreset?.id ||
        identity.characterId !== store.characterId
      ) {
        error.value = true;
        message.value =
          "Build changed while the picker was open — reopen Import Equipped.";
        disarm();
        clearMessageLater();
        return;
      }
    }
    try {
      const count = await store.applyEquippedGear(
        selections,
        identity ?? undefined,
      );
      message.value = `Imported ${count} slot${count === 1 ? "" : "s"}.`;
      if (count > 0)
        skipped.value = skipped.value.filter(
          (s) => s.slotId !== "" && s.slotId !== "mods",
        );
    } catch (e) {
      error.value = true;
      message.value = `Import failed: ${e}`;
    } finally {
      disarm();
      clearMessageLater();
    }
  }

  // A real preset switch retires the notice; a prompt waiting on the new build
  // re-fires when that build becomes active.
  watch(
    () => store.activePreset?.id ?? null,
    (id) => {
      if (id !== noticePresetId.value) clearNotice();
      const waiting = store.pendingGearPrompt;
      if (id != null && waiting?.presetId === id) void handlePrompt(waiting);
    },
    { immediate: true },
  );
  watch(
    () => store.pendingGearPrompt,
    (prompt) => {
      if (prompt) void handlePrompt(prompt);
    },
    { immediate: true },
  );
  // Sentinel skips cannot match a slot item; reconcile them when an item lands.
  watch(
    () => store.slotItems.length,
    (count, previous) => {
      if (
        count > previous &&
        noticePresetId.value === store.activePreset?.id &&
        skipped.value.some((s) => s.slotId === "" || s.slotId === "mods")
      )
        skipped.value = skipped.value.filter(
          (s) => s.slotId !== "" && s.slotId !== "mods",
        );
    },
  );

  return {
    phase,
    showPicker,
    loading,
    candidates,
    remembered,
    message,
    error,
    notice,
    openManual,
    setPickerOpen,
    confirmSelections,
  };
}
