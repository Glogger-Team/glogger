import {
  computed,
  onUnmounted,
  ref,
  watch,
  type ComputedRef,
  type Ref,
} from "vue";
import {
  useBuildPlannerStore,
  type RememberedGearPrompt,
  type RememberedGearSkip,
  type RememberedGearSkipReason,
} from "../stores/buildPlannerStore";
import {
  characterIdentityMatches,
  noticeBelongsToConfirmedBuild,
  outstandingRememberedSkips,
  shouldLatchSyntheticSkip,
} from "./buildPlannerIntents";
import { EQUIPMENT_SLOTS } from "../types/buildPlanner";
import type {
  EquippedSelection,
  EquippedSlotCandidates,
  RememberedGearChoice,
} from "../types/buildPlanner";

export type GearImportPhase =
  "idle" | "prompting" | "picker-open" | "awaiting-confirm" | "done";

export interface GearImportFlow {
  showPicker: Ref<boolean>;
  loading: Ref<boolean>;
  candidates: Ref<EquippedSlotCandidates[]>;
  remembered: Ref<Record<string, RememberedGearChoice>>;
  message: Ref<string>;
  error: Ref<boolean>;
  notice: ComputedRef<string>;
  openManual: () => Promise<void>;
  setPickerOpen: (open: boolean) => void;
  confirmSelections: (selections: EquippedSelection[]) => Promise<void>;
}

type PromptIdentity = { presetId: number; characterId: string; token: number };

const REASON_LABELS: Record<RememberedGearSkipReason, string> = {
  "no-candidate": "not in report",
  "ambiguous-type": "multiple copies",
  "augment-uncertain": "augment unclear",
  "invalid-state": "invalid mods — review manually",
  "apply-failed": "apply failed — recheck",
  unknown: "unrecognized reason — review manually",
};

function noticeText(
  skipped: RememberedGearSkip[],
  pickerAvailable: boolean,
): string {
  const labelFor = (id: string) =>
    id === ""
      ? "Equipped gear"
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
export function useGearImportFlow(): GearImportFlow {
  const store = useBuildPlannerStore();

  const phase = ref<GearImportPhase>("idle");
  const showPicker = ref(false);
  const loading = ref(false);
  const candidates = ref<EquippedSlotCandidates[]>([]);
  const remembered = ref<Record<string, RememberedGearChoice>>({});
  const message = ref("");
  const error = ref(false);
  /** Store-owned skip report gated by the active character so a stale identity
   * never displays or latches a report while a character switch settles. */
  const report = computed(() => {
    const current = store.gearPromptReport;
    return current &&
      characterIdentityMatches(current.characterId, store.characterId)
      ? current
      : null;
  });
  const skipped = computed(() => report.value?.skipped ?? []);
  const noticePresetId = computed(() => report.value?.presetId ?? null);
  const pickerUnavailable = computed(
    () => report.value?.pickerUnavailable ?? false,
  );
  /** Suppress display without wiping an in-flight session's skipped/identity. */
  const noticeSuppressed = ref(false);

  // Non-reactive prompt session: consumed once, never inherited by a manual
  // picker (a cancelled prompt must not poison a later import).
  let identity: PromptIdentity | null = null;
  let handledKey = "";

  // Async continuations (notably handlePrompt's fetch) must not mutate shared
  // prompt/session state or consume tokens after the owning view unmounted.
  let mounted = true;
  onUnmounted(() => {
    mounted = false;
  });

  const outstanding = computed(() => {
    const current = report.value;
    if (!current || current.presetId !== store.activePreset?.id) return [];
    return outstandingRememberedSkips(
      current.skipped,
      store.slotItems,
      current.syntheticSatisfied,
    );
  });
  const notice = computed(() =>
    !noticeSuppressed.value && outstanding.value.length > 0
      ? noticeText(outstanding.value, !pickerUnavailable.value)
      : "",
  );

  let messageSeq = 0;
  function clearMessageLater() {
    // Only the newest message may be cleared: an older timer must not truncate
    // a message written after it.
    const seq = ++messageSeq;
    setTimeout(() => {
      if (seq === messageSeq) message.value = "";
    }, 5000);
  }

  function disarm() {
    identity = null;
    phase.value = "done";
  }

  function clearNotice() {
    store.clearGearPromptReport();
    noticeSuppressed.value = false;
    identity = null;
    handledKey = "";
  }

  /** Fetch candidates and open the picker; returns whether it actually opened. */
  async function openPicker(): Promise<boolean> {
    if (!store.activePreset || loading.value || showPicker.value) return false;
    const presetId = store.activePreset.id;
    const characterId = store.characterId;
    loading.value = true;
    message.value = "";
    error.value = false;
    let opened = false;
    try {
      const result = await store.fetchEquippedCandidates();
      if (!mounted) return false;
      if (result.reason === "no-preset") {
        error.value = true;
        store.setGearPromptReportPickerUnavailable(true, presetId, characterId);
        message.value = "Select a build before importing equipped gear.";
      } else if (result.reason === "no-character") {
        error.value = true;
        store.setGearPromptReportPickerUnavailable(true, presetId, characterId);
        message.value = "No active character selected.";
      } else if (result.reason === "no-gear") {
        error.value = true;
        store.setGearPromptReportPickerUnavailable(true, presetId, characterId);
        message.value =
          "No equippable items found — import an items report first.";
      } else if (result.reason === null) {
        candidates.value = result.slots;
        remembered.value = result.remembered;
        store.setGearPromptReportPickerUnavailable(
          false,
          presetId,
          characterId,
        );
        showPicker.value = true;
        opened = true;
      }
    } catch (e) {
      if (!mounted) return false;
      error.value = true;
      store.setGearPromptReportPickerUnavailable(true, presetId, characterId);
      message.value = `Load failed: ${e}`;
    } finally {
      loading.value = false;
      if (error.value) clearMessageLater();
    }
    return opened;
  }

  /** Manual "Import Equipped" click: no prompt identity is involved. */
  async function openManual() {
    const presetId = store.activePreset?.id;
    const characterId = store.characterId;
    if (await openPicker()) {
      if (!mounted) return;
      phase.value = "picker-open";
      // A manual picker opened for one build must not survive a switch (LOW).
      if (
        store.activePreset?.id !== presetId ||
        !characterIdentityMatches(store.characterId, characterId)
      ) {
        showPicker.value = false;
        error.value = true;
        message.value =
          "Build changed while loading gear — reopen Import Equipped.";
        phase.value = "done";
        clearMessageLater();
      }
    }
  }

  function setPickerOpen(open: boolean) {
    if (open) return;
    // Cancel or confirm closes the picker: end any prompt session so a later
    // manual import starts clean.
    showPicker.value = false;
    if (phase.value === "awaiting-confirm" || phase.value === "prompting")
      disarm();
  }

  function reportOwnedBy(presetId: number, characterId: string): boolean {
    const current = store.gearPromptReport;
    return (
      current?.presetId === presetId &&
      characterIdentityMatches(current.characterId, characterId)
    );
  }

  /** Consume a create-flow prompt, leaving it armed until its build is active. */
  async function handlePrompt(prompt: RememberedGearPrompt) {
    const token = prompt.token;
    const stillOurs = () => store.pendingGearPrompt?.token === token;
    const consume = () => {
      if (stillOurs()) store.consumeGearPrompt(token);
    };
    // A report for another character stays queued until that character is
    // active again; dropping it would contradict "every slot is reported".
    if (!characterIdentityMatches(prompt.characterId, store.characterId))
      return;
    if (prompt.skipped.length === 0 || !stillOurs()) {
      consume();
      return;
    }
    if (prompt.presetId !== store.activePreset?.id) return;
    // A prompt already satisfied by manual edits must not reopen the picker.
    if (
      reportOwnedBy(prompt.presetId, prompt.characterId) &&
      skipped.value.length > 0 &&
      outstanding.value.length === 0
    ) {
      // Mirror the post-fetch sibling: a consumed prompt must not leave a
      // session that can resurrect the notice when a slot is later cleared.
      consume();
      clearNotice();
      phase.value = "done";
      return;
    }
    const key = `${token}:${prompt.presetId}`;
    if (handledKey === key) return;
    // Compute the guard BEFORE assigning session state (B11 M1): a prompt
    // arriving during a manual picker load/open must not be inherited by
    // that manual confirm. Retry re-enters once the blocker clears.
    // presetLoadError too: confirming while the aggregate failed to load is
    // guaranteed to apply 0; the retry watcher re-fires after a good reload.
    const guardBlocked =
      showPicker.value || loading.value || store.presetLoadError;
    if (guardBlocked) {
      noticeSuppressed.value = true;
      handledKey = "";
      return;
    }
    handledKey = key;

    store.installGearPromptReport({
      presetId: prompt.presetId,
      characterId: prompt.characterId,
      skipped: prompt.skipped,
      slotSignature: JSON.stringify(store.slotItems),
      syntheticSatisfied: false,
      pickerUnavailable: false,
    });
    // The pending path owns the notice; unsuppress the mount/switch default.
    // Availability is re-derived by the fetch below; the store preserves any
    // same-build pickerUnavailable flag across this install so the label
    // never transiently flips to available before the fetch resolves.
    noticeSuppressed.value = false;
    identity = {
      presetId: prompt.presetId,
      characterId: prompt.characterId,
      token,
    };
    const session = identity;
    phase.value = "prompting";
    const opened = await openPicker();
    // The view unmounted during the fetch: leave the prompt armed for the
    // next instance and never consume its token or touch its picker.
    if (!mounted) return;

    if (store.pendingGearPrompt && !stillOurs()) {
      // A newer prompt took over: leave it armed and disarm this session —
      // but only if the shared session slot is still ours; a retry during
      // the await may already have installed the newer session.
      if (opened) showPicker.value = false;
      if (identity === session) {
        disarm();
        if (handledKey === key) handledKey = "";
      }
      return;
    }
    if (
      !stillOurs() ||
      prompt.presetId !== store.activePreset?.id ||
      !characterIdentityMatches(prompt.characterId, store.characterId)
    ) {
      // The build changed during the fetch: close any stale picker but keep
      // the prompt armed for when the user returns to its build (M1).
      if (opened) showPicker.value = false;
      if (identity === session) {
        identity = null;
        handledKey = "";
        phase.value = "done";
      }
      return;
    }
    if (
      reportOwnedBy(prompt.presetId, prompt.characterId) &&
      skipped.value.length > 0 &&
      outstanding.value.length === 0
    ) {
      // The fetch may have satisfied the skips; do not leave a stale picker
      // open behind this early return (M1), and reset the session so a later
      // confirm cannot act on an identity that was already consumed (LOW).
      if (opened) showPicker.value = false;
      consume();
      // Only clear the notice/session this invocation installed; a newer
      // session installed during the await owns the shared slots now.
      if (identity === session) {
        clearNotice();
        phase.value = "done";
      }
      return;
    }
    if (!opened) {
      store.setGearPromptReportPickerUnavailable(
        true,
        prompt.presetId,
        prompt.characterId,
      );
      disarm();
    } else {
      store.setGearPromptReportPickerUnavailable(
        false,
        prompt.presetId,
        prompt.characterId,
      );
      phase.value = "awaiting-confirm";
    }
    consume();
  }

  /** Confirm the picker's selections, refusing a stale prompt identity. */
  async function confirmSelections(selections: EquippedSelection[]) {
    message.value = "";
    error.value = false;
    // Bind the consume to THIS session's token, never the ambient queue head:
    // a manual confirm must not eat a still-armed prompt, and a prompt confirm
    // must not eat the next queued token after its own was consumed (H1).
    const session = identity;
    const sessionToken = session?.token;
    const noticePresetAtStart = noticePresetId.value;
    const presetAtStart = store.activePreset?.id;
    if (session) {
      if (
        session.presetId !== store.activePreset?.id ||
        !characterIdentityMatches(session.characterId, store.characterId)
      ) {
        error.value = true;
        message.value =
          "Build changed while the picker was open — reopen Import Equipped.";
        if (identity === session) disarm();
        clearMessageLater();
        return;
      }
    }
    try {
      const result = await store.applyEquippedGear(
        selections,
        session ?? undefined,
      );
      if (!mounted) return;
      const count = result.applied;
      if (count === 0) {
        // A stale discard or a blocked write is not a successful import.
        // When the shared writeError banner owns the failure message, leave
        // the local notice empty instead of duplicating it.
        error.value = true;
        message.value = store.writeError
          ? ""
          : "Nothing imported — the build may have changed or is still loading.";
      } else {
        const slots = `${count} slot${count === 1 ? "" : "s"}`;
        const switched =
          result.supersededAfterCommit ||
          presetAtStart !== store.activePreset?.id;
        const target = switched ? " into the previous build" : "";
        if (result.rememberError) {
          // The aggregate write landed; keep the successful import count and
          // report only the best-effort remember step that failed.
          error.value = true;
          message.value = `Imported ${slots}${target}, but could not remember gear choices: ${result.rememberError}`;
        } else {
          message.value = `Imported ${slots}${target}.`;
        }
        // Only clear the notice this confirm started with, for the build it
        // belongs to; a switch or retry during the write must not be wiped,
        // and a notice for another build must survive a Y write that lands
        // after switching back to X.
        if (
          noticeBelongsToConfirmedBuild(
            noticePresetId.value,
            noticePresetAtStart,
            presetAtStart,
            store.activePreset?.id ?? null,
          )
        )
          clearNotice();
      }
    } catch (e) {
      if (!mounted) return;
      error.value = true;
      message.value = `Import failed: ${e}`;
    } finally {
      // Unmount guard: a dead instance must not mutate shared prompt/session
      // state after its await (mirrors handlePrompt's unmount path).
      if (mounted) {
        // Idempotent: the token may already have been consumed by handlePrompt.
        if (sessionToken !== undefined) store.consumeGearPrompt(sessionToken);
        // A guard retry may have installed a newer session while we awaited.
        if (identity === session) disarm();
        clearMessageLater();
      }
    }
  }

  // A real preset switch suppresses the notice (it resurrects on return to
  // its build); a prompt waiting on the new build re-fires when that build
  // becomes active.
  watch(
    () => store.activePreset?.id ?? null,
    (id) => {
      // A picker opened for one build must not apply to another (M1); route
      // through setPickerOpen so its session is disarmed too (B11 LOW).
      if (showPicker.value) setPickerOpen(false);
      // Suppress the notice on a switch away/back without wiping an in-flight
      // session's identity or handled key (B10 LOW).
      noticeSuppressed.value = id !== noticePresetId.value;
      // pickerUnavailable is session-scoped: a fresh report for the same
      // build preserves it, and only a later successful fetch (or ending the
      // notice session) clears it, so returning to the build cannot relabel
      // a still-failing picker as available.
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
  // A manual slot-item edit can satisfy the synthetic apply-failed skip; latch
  // the edit so a later revert/clear cannot resurrect it. Re-evaluate on
  // loadingFull transitions too: a write applied during a same-preset reload
  // or create-flow apply hold changes slotItems while loadingFull is true and
  // only latches on completion.
  watch(
    [() => JSON.stringify(store.slotItems), () => store.loadingFull],
    ([signature]) => {
      if (
        shouldLatchSyntheticSkip({
          signature,
          noticeSignature: report.value?.slotSignature ?? "",
          activePresetId: store.activePreset?.id ?? null,
          noticePresetId: noticePresetId.value,
          loadingFull: store.loadingFull,
          presetLoadError: store.presetLoadError,
        })
      )
        store.markGearPromptReportSyntheticSatisfied();
    },
    { immediate: true },
  );
  // Once every skip is satisfied while its build is active, end the notice
  // session permanently so later slot clears cannot resurrect a stale notice.
  watch(
    [outstanding, showPicker, loading],
    () => {
      if (noticePresetId.value === null || skipped.value.length === 0) return;
      if (store.activePreset?.id !== noticePresetId.value) return;
      if (showPicker.value || loading.value || phase.value === "prompting")
        return;
      if (outstanding.value.length === 0) clearNotice();
    },
    { immediate: true },
  );
  // Retry a guard-blocked prompt once the picker closes / the fetch finishes.
  function retryPrompt() {
    if (showPicker.value || loading.value) return;
    const waiting = store.pendingGearPrompt;
    if (waiting && waiting.presetId === store.activePreset?.id) {
      noticeSuppressed.value = false;
      void handlePrompt(waiting);
    }
  }
  watch([showPicker, loading], retryPrompt);
  watch(() => store.characterId, retryPrompt);
  // A prompt guard-blocked by a failed aggregate load retries once a reload
  // succeeds (presetLoadError clears); the preset id itself may not change.
  watch(
    () => store.presetLoadError,
    (failed) => {
      if (!failed) retryPrompt();
    },
  );
  return {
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
