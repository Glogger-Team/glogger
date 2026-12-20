import { defineStore, acceptHMRUpdate } from "pinia";
import { ref, computed, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useSettingsStore } from "./settingsStore";
import { useToastStore } from "./toastStore";
import type {
  BuildPreset,
  BuildPresetMod,
  BuildPresetSlotItem,
  BuildPresetAbility,
  BuildPresetCpRecipe,
  CpRecipeOption,
  BuildPresetFull,
  SavePresetFullInput,
  SlotTsysPower,
  EquippedSlotCandidates,
  EquippedCandidatesResult,
  EquippedSelection,
  RememberedGearChoice,
  RememberedGearInput,
  RememberedGearSlot,
  CanonicalCharacterIdentity,
} from "../types/buildPlanner";
import {
  EQUIPMENT_SLOTS,
  ARMOR_SET_SLOTS,
  AUGMENT_CP_COST,
  getRarityDef,
  getArmorTypeFromKeywords,
  getSlotModCapacity,
  getSlotRecipeCpUsed,
} from "../types/buildPlanner";
import {
  addModIntent,
  applyEquippedGearIntent,
  catalogModIntent,
  changeModTierIntent,
  clearAbilitySlotIntent,
  clearBarIntent,
  clearSlotItemIntent,
  fullIntent,
  newValidationErrors,
  removeAbilityIntent,
  removeCpRecipeIntent,
  removeModIntent,
  setAbilityIntent,
  setSlotItemIntent,
  updatePresetFieldsIntent,
  updateSlotPropsIntent,
  addCpRecipeIntent,
  blockedWriteDetail,
  characterIdentityMatches,
  describeWriteError,
  equippedGearApplyOutcome,
  intentRejectionMessage,
  nextWriteError,
  nextWriteErrorAfterSelection,
  resolveIdentityOutcome,
  validatePresetInput,
  writeFailureMessage,
  type EquippedGearApplyOutcome,
  type PresetAggregate,
  type WriteErrorState,
  type WriteOutcome,
} from "../composables/buildPlannerIntents";
import type { ArmorType } from "../types/buildPlanner";
import type { SkillInfo } from "../types/gameData/skills";
import type { ItemInfo } from "../types/gameData/items";

/** Why a remembered slot could not be auto-filled into a new build. */
export type RememberedGearSkipReason =
  | "no-candidate"
  | "ambiguous-type"
  | "augment-uncertain"
  | "invalid-state"
  | "apply-failed"
  | "unknown";

/** Monotonic prompt ids: retiring a prompt must not reset the sequence (L2). */
let gearPromptSeq = 0;
/** Deleted ids are remembered so a create whose apply outlives a delete cannot
 * re-arm a prompt for a preset no build can activate (B10 M1). */

export interface RememberedGearSkip {
  slotId: string;
  reason: RememberedGearSkipReason;
}

export interface RememberedGearApplyResult {
  applied: number;
  skipped: { slot: string; reason: string }[];
}

const APPLY_SKIP_REASONS = new Set<RememberedGearSkipReason>([
  "no-candidate",
  "ambiguous-type",
  "augment-uncertain",
  "invalid-state",
  "apply-failed",
]);

/** A create-flow request to review skipped gear, bound to its preset + character. */
export interface RememberedGearPrompt {
  presetId: number;
  characterId: string;
  token: number;
  skipped: RememberedGearSkip[];
}

/** A consumed prompt's skip report/notice session, bound to its preset +
 * character. Store-owned so an active report survives planner unmount/remount;
 * only one session is active at a time. */
export interface RememberedGearReport {
  presetId: number;
  characterId: string;
  skipped: RememberedGearSkip[];
  /** Slot-items snapshot captured when the session was installed. */
  slotSignature: string;
  /** Latch for the synthetic apply-failed skip. */
  syntheticSatisfied: boolean;
  /** Picker-unavailable label; preserved across same-build report reinstalls
   * (regardless of the incoming flag) until a same-build picker load
   * re-derives it. A report for a different build/character starts from its
   * incoming flag; ending the session clears it. */
  pickerUnavailable: boolean;
}

interface CommitFullOptions {
  /** User-facing verb phrase used to build failure messages, e.g. "add mod". */
  action: string;
  /** Override the message used when the intent builder returns null. */
  rejectionMessage?: () => string | undefined;
  /** Called with this write's seq when its failure became the writeError banner. */
  onFailureRecorded?: (seq: number) => void;
}

type CharacterIdentityResolution =
  | { status: "resolved"; identity: CanonicalCharacterIdentity }
  | { status: "no-character" }
  | { status: "superseded" };

export const useBuildPlannerStore = defineStore("buildPlanner", () => {
  // ── State ─────────────────────────────────────────────────────────────────

  const presets = ref<BuildPreset[]>([]);
  const activePreset = ref<BuildPreset | null>(null);
  /** Canonical planner identity resolved by the backend for the current
   * settings scope. Every planner read/write key derives from this value. */
  const characterIdentity = ref<CanonicalCharacterIdentity | null>(null);
  const presetMods = ref<BuildPresetMod[]>([]);
  const combatSkills = ref<SkillInfo[]>([]);
  const selectedSlot = ref<string | null>(null);
  const slotPowers = ref<SlotTsysPower[]>([]);
  /** CDN-cached power-name → skill for run-time validation/display, independent of the selected slot's loaded list. */
  const powerSkills = ref<Record<string, string | null>>({});
  /** CDN-cached power-name → raw CDN slot list (e.g. "Waist") for Waist-filter validation. */
  const powerSlots = ref<Record<string, string[]>>({});
  const loadingPowers = ref(false);
  const modFilter = ref("");
  const slotItems = ref<BuildPresetSlotItem[]>([]);
  const presetAbilities = ref<BuildPresetAbility[]>([]);
  const activeBar = ref<"primary" | "secondary" | "sidebar" | null>(null);
  /** Resolved full item data for slot items (for keyword/armor type detection) */
  const resolvedSlotItems = ref<Record<string, ItemInfo>>({});
  /** CP-consuming recipes assigned to slots in the active preset */
  const slotCpRecipes = ref<BuildPresetCpRecipe[]>([]);
  /** Available CP recipes for the currently selected slot */
  const availableCpRecipes = ref<CpRecipeOption[]>([]);
  const loadingCpRecipes = ref(false);
  /** A failed aggregate read leaves the children empty; block replace-all
   * writes until the build is reloaded so the empty arrays cannot wipe the DB. */
  const presetLoadError = ref(false);
  /** True while the active preset's aggregate read is in flight or a
   * create-flow remembered-gear apply holds the active preset; edits to that
   * preset are disabled. Other presets stay editable while an apply runs. */
  const loadingFull = ref(false);
  /** Most recent write failure for the active build (or a null-preset list
   * refresh failure). Build errors clear on a successful write, preset or
   * character switch, active-preset delete, or dismiss; list errors are
   * preserved across preset selection and clear on a successful list refresh,
   * a newer successful write, character switch, dismiss, or active-preset
   * delete reset. */
  const writeError = ref<WriteErrorState | null>(null);
  function clearWriteError() {
    writeError.value = null;
  }
  /** Configurable sidebar slot count (default 6, max 12) */
  const sidebarSlotCount = ref(6);
  /** Queued create-flow reports: a second create must not drop the first (M1). */
  /** Preset ids deleted during this store's lifetime, so a stale auto-select
   * or create/apply continuation cannot resurrect them. */
  const deletedPresetIds = new Set<number>();
  const gearPromptQueue = ref<RememberedGearPrompt[]>([]);
  /** Active consumed-prompt skip report; survives planner unmount/remount for
   * the same preset/character (cleared on identity reset or preset delete). */
  const gearPromptReport = ref<RememberedGearReport | null>(null);
  /** First queued report actionable for the active character/build: a retained
   * prompt for another identity must never head-block a later one (B11 M2). */
  const pendingGearPrompt = computed<RememberedGearPrompt | null>(() => {
    const character = getCharacterId();
    const presetId = activePreset.value?.id;
    return (
      gearPromptQueue.value.find(
        (p) =>
          characterIdentityMatches(p.characterId, character) &&
          (presetId === undefined || p.presetId === presetId),
      ) ?? null
    );
  });

  function consumeGearPrompt(token: number) {
    gearPromptQueue.value = gearPromptQueue.value.filter(
      (p) => p.token !== token,
    );
  }

  /** Re-key queued prompts/report when the same character's cached fallback
   * identity becomes its canonical real server (or a trimmed legacy alias). */
  function rekeyCharacterScopedState(fromId: string, toId: string) {
    if (
      !fromId ||
      !toId ||
      fromId === toId ||
      !characterIdentityMatches(fromId, toId)
    )
      return;
    gearPromptQueue.value = gearPromptQueue.value.map((p) =>
      p.characterId !== toId && characterIdentityMatches(p.characterId, toId)
        ? { ...p, characterId: toId }
        : p,
    );
    const report = gearPromptReport.value;
    if (
      report &&
      report.characterId !== toId &&
      characterIdentityMatches(report.characterId, toId)
    ) {
      gearPromptReport.value = { ...report, characterId: toId };
    }
  }

  function canonicalCurrentCharacterId(characterId: string): string {
    const current = getCharacterId();
    return current && characterIdentityMatches(characterId, current)
      ? current
      : characterId;
  }

  /** Install/replace the active skip report session (a newer report wins). A
   * fresh report for the same preset + character preserves the current
   * pickerUnavailable label (the incoming flag is ignored) so a same-build
   * reinstall cannot transiently relabel a failing picker as available before
   * the fetch re-derives it; a report for a different build or character
   * starts from its incoming flag. */
  function installGearPromptReport(report: RememberedGearReport) {
    const current = gearPromptReport.value;
    const sameBuild =
      current !== null &&
      current.presetId === report.presetId &&
      characterIdentityMatches(current.characterId, report.characterId);
    const canonicalReport = {
      ...report,
      characterId: canonicalCurrentCharacterId(report.characterId),
    };
    gearPromptReport.value = sameBuild
      ? {
          ...canonicalReport,
          characterId: canonicalCurrentCharacterId(current.characterId),
          pickerUnavailable: current.pickerUnavailable,
        }
      : canonicalReport;
  }

  function clearGearPromptReport() {
    gearPromptReport.value = null;
  }

  /** Update the picker-unavailable label only on the report session owned by
   * the build/character whose picker load produced the result. */
  function setGearPromptReportPickerUnavailable(
    pickerUnavailable: boolean,
    presetId: number,
    characterId: string,
  ) {
    const report = gearPromptReport.value;
    if (
      !report ||
      report.presetId !== presetId ||
      !characterIdentityMatches(report.characterId, characterId) ||
      report.pickerUnavailable === pickerUnavailable
    )
      return;
    gearPromptReport.value = {
      ...report,
      characterId: canonicalCurrentCharacterId(report.characterId),
      pickerUnavailable,
    };
  }

  function markGearPromptReportSyntheticSatisfied() {
    const report = gearPromptReport.value;
    if (!report || report.syntheticSatisfied) return;
    gearPromptReport.value = { ...report, syntheticSatisfied: true };
  }

  // Incremented whenever the active character changes, so in-flight loads from
  // the previous identity are discarded instead of overwriting the new one.
  let generation = 0;
  /** Monotonic per-select token: distinguishes same-generation A→B→A loads (M5). */
  let selectSeq = 0;
  /** Separate axis for read refreshes: a reload must not invalidate a writer. */
  let readSeq = 0;
  /** Bumped per preset-list load so overlapping loads cannot last-win. */
  let presetsSeq = 0;
  /** In-flight counts keep a stale finally from clearing a newer load's flag. */
  let powersLoads = 0;
  let cpRecipeLoads = 0;
  /** Per-load tokens: overlapping loads for the same slot are last-to-start wins. */
  let powersLoadSeq = 0;
  let cpRecipeLoadSeq = 0;
  /** In-flight identity resolutions keyed by settings stamp: concurrent
   * callers share one request instead of invalidating each other. */
  const identityResolutions = new Map<
    string,
    Promise<CharacterIdentityResolution>
  >();
  /** Monotonic token so only the newest reload owns list refresh + auto-select. */
  let reloadSeq = 0;
  /** Settings scope stamp captured with the resolved identity; a settings
   * change invalidates the resolved key until the new scope resolves. */
  let identityStamp = "";
  /** Settings scope stamp captured when the active preset was selected; a
   * settings-only switch must not keep presenting the old preset's key. */
  let activePresetStamp = "";

  function isCurrent(generationAtStart: number, presetId?: number): boolean {
    return (
      generationAtStart === generation &&
      (presetId === undefined || activePreset.value?.id === presetId)
    );
  }

  /** True when neither the planner generation nor the settings scope changed
   *  while an operation awaited identity resolution or a backend write. */
  function isOperationScopeCurrent(
    generationAtStart: number,
    stampAtStart: string,
  ): boolean {
    return (
      generationAtStart === generation &&
      settingsIdentityStamp() === stampAtStart
    );
  }

  function isSelectCurrent(seq: number, presetId?: number): boolean {
    return (
      seq === selectSeq &&
      (presetId === undefined || activePreset.value?.id === presetId)
    );
  }

  /** The backend projection an intent is derived from. Never mutated locally
   * ahead of a write: children are assigned only from backend responses. */
  function aggregate(): PresetAggregate {
    return {
      preset: activePreset.value!,
      mods: presetMods.value,
      slot_items: slotItems.value,
      abilities: presetAbilities.value,
      cp_recipes: slotCpRecipes.value,
    };
  }

  function resolveModSkill(powerName: string): string | null | undefined {
    if (Object.prototype.hasOwnProperty.call(powerSkills.value, powerName))
      return powerSkills.value[powerName];
    const power = slotPowers.value.find(
      (p) => (p.internal_name ?? p.key) === powerName,
    );
    return power ? power.skill : undefined;
  }

  function resolveModSlots(powerName: string): string[] | undefined {
    if (Object.prototype.hasOwnProperty.call(powerSlots.value, powerName))
      return powerSlots.value[powerName];
    const power = slotPowers.value.find(
      (p) => (p.internal_name ?? p.key) === powerName,
    );
    return power ? power.slots : undefined;
  }

  function mergePowerSkills(powers: SlotTsysPower[]) {
    let nextSkills: Record<string, string | null> | null = null;
    let nextSlots: Record<string, string[]> | null = null;
    for (const power of powers) {
      const name = power.internal_name ?? power.key;
      if (!Object.prototype.hasOwnProperty.call(powerSkills.value, name)) {
        nextSkills ??= { ...powerSkills.value };
        nextSkills[name] = power.skill ?? null;
      }
      if (!Object.prototype.hasOwnProperty.call(powerSlots.value, name)) {
        nextSlots ??= { ...powerSlots.value };
        nextSlots[name] = [...(power.slots ?? [])];
      }
    }
    if (nextSkills) powerSkills.value = nextSkills;
    if (nextSlots) powerSlots.value = nextSlots;
  }

  async function loadPowerSkillsForMods(mods: BuildPresetMod[]) {
    const needed: [string, number][] = [];
    const seen = new Set<string>();
    for (const mod of mods) {
      if (
        Object.prototype.hasOwnProperty.call(
          powerSkills.value,
          mod.power_name,
        ) &&
        Object.prototype.hasOwnProperty.call(powerSlots.value, mod.power_name)
      )
        continue;
      const tier = mod.tier ?? 0;
      const key = `${mod.power_name}:${tier}`;
      if (seen.has(key)) continue;
      seen.add(key);
      needed.push([mod.power_name, tier]);
    }
    if (needed.length === 0) return;
    try {
      const result = await invoke<
        Record<string, { skill: string | null; slots?: string[] }>
      >("get_tsys_power_info_batch", { powers: needed });
      let nextSkills: Record<string, string | null> | null = null;
      let nextSlots: Record<string, string[]> | null = null;
      for (const [name, tier] of needed) {
        const info = result[`${name}:${tier}`];
        if (!info) continue;
        if (!Object.prototype.hasOwnProperty.call(powerSkills.value, name)) {
          nextSkills ??= { ...powerSkills.value };
          nextSkills[name] = info.skill ?? null;
        }
        if (
          !Object.prototype.hasOwnProperty.call(powerSlots.value, name) &&
          Array.isArray(info.slots)
        ) {
          nextSlots ??= { ...powerSlots.value };
          nextSlots[name] = info.slots;
        }
      }
      if (nextSkills) powerSkills.value = nextSkills;
      if (nextSlots) powerSlots.value = nextSlots;
    } catch (e) {
      console.warn("[buildPlanner] Could not resolve mod skills:", e);
    }
  }

  /** Assign a backend aggregate in one shot; no local optimistic writes. */
  function applyFull(full: BuildPresetFull) {
    activePreset.value = full.preset;
    activePresetStamp = settingsIdentityStamp();
    // Keep the selector row in sync (a placeholder row from a failed list
    // refresh would otherwise keep its synthetic label until the next
    // loadPresets). Position is preserved; loadPresets re-sorts wholesale.
    const listIdx = presets.value.findIndex((p) => p.id === full.preset.id);
    if (listIdx >= 0) presets.value[listIdx] = full.preset;
    presetMods.value = full.mods;
    slotItems.value = full.slot_items;
    resolvedSlotItems.value = {};
    presetAbilities.value = full.abilities.map((a) => ({
      ...a,
      bar: a.bar as BuildPresetAbility["bar"],
    }));
    slotCpRecipes.value = full.cp_recipes;
    presetLoadError.value = false;
    projectionCleared = false;
    readSeq++;
    void loadPowerSkillsForMods(full.mods);
    void resolveSlotItemData(selectSeq, readSeq);
  }

  /** Writes are serialized so each intent is derived from the projection left
   * by the previous write; a stale response is discarded by generation and
   * preset id (a same-preset reselect keeps the response — see commitFull). */
  let writeChain: Promise<unknown> = Promise.resolve();
  let pendingWrites = 0;
  let fullLoads = 0;
  /** Presets with a create-flow remembered-gear apply in flight. The apply
   * writes directly (bypassing writeChain), so the edit/queued-write hold is
   * per preset: the held preset blocks writes while another active preset
   * stays editable. */
  const gearApplyHolds = new Set<number>();
  /** Monotonic token so an older write outcome cannot replace/clear a newer message. */
  let writeSeq = 0;
  /** True while the projection holds cleared (not yet reloaded) children.
   * Queued builders must never derive a replace-all save from that state.
   * Cleared only by applyFull, which assigns a complete backend aggregate —
   * so a predecessor write landing mid-reselect makes the projection valid
   * again even while the reselect's own read is still in flight. */
  let projectionCleared = true;

  function syncLoadingFull() {
    const activeId = activePreset.value?.id;
    loadingFull.value =
      fullLoads > 0 || (activeId !== undefined && gearApplyHolds.has(activeId));
  }

  function endFullLoad() {
    fullLoads--;
    syncLoadingFull();
  }

  function beginGearApplyHold(presetId: number) {
    gearApplyHolds.add(presetId);
    syncLoadingFull();
  }

  function endGearApplyHold(presetId: number) {
    gearApplyHolds.delete(presetId);
    syncLoadingFull();
  }

  /**
   * Record a write outcome on the store surface. Failures for stale identities
   * become non-error supersessions; everything else follows nextWriteError's
   * coalescing rules (newer messages win, committed clears older errors).
   */
  function recordCommitOutcome(
    seq: number,
    presetId: number,
    generationAtStart: number,
    characterAtStart: string,
    outcome: WriteOutcome,
  ): WriteOutcome {
    const activeCharacterId = getCharacterId();
    const identityMatches =
      isCurrent(generationAtStart, presetId) &&
      characterIdentityMatches(characterAtStart, activeCharacterId);
    if (!identityMatches) return resolveIdentityOutcome(outcome, false);
    writeError.value = nextWriteError(writeError.value, {
      outcome,
      presetId,
      characterId: activeCharacterId,
      seq,
      activePresetId: activePreset.value?.id ?? null,
      activeCharacterId,
    });
    return outcome;
  }

  function recordWriteFailure(
    action: string,
    detail: string,
    onFailureRecorded?: (seq: number) => void,
  ): WriteOutcome {
    const presetId = activePreset.value?.id;
    if (presetId === undefined)
      return { status: "discarded", reason: "superseded" };
    const characterAtStart = getCharacterId();
    const seq = ++writeSeq;
    const outcome = recordCommitOutcome(
      seq,
      presetId,
      generation,
      characterAtStart,
      {
        status: "failed",
        message: writeFailureMessage(action, detail),
      },
    );
    if (writeError.value?.seq === seq) onFailureRecorded?.(seq);
    return outcome;
  }

  /** Record a preset-list refresh failure on the shared planner error banner;
   * the null preset id keeps it character-scoped and clearable by the next
   * successful list load without clearing a build write failure. */
  function recordPresetListFailure(detail: string): void {
    const characterId = getCharacterId();
    writeError.value = nextWriteError(writeError.value, {
      outcome: {
        status: "failed",
        message: writeFailureMessage("refresh preset list", detail),
      },
      presetId: null,
      characterId,
      seq: ++writeSeq,
      activePresetId: activePreset.value?.id ?? null,
      activeCharacterId: getCharacterId(),
    });
  }

  function blockedWriteOutcome(
    action: string,
    onFailureRecorded?: (seq: number) => void,
  ): WriteOutcome {
    const presetId = activePreset.value?.id;
    if (presetId === undefined)
      return { status: "discarded", reason: "superseded" };
    return recordWriteFailure(
      action,
      blockedWriteDetail(Boolean(presetLoadError.value), loadingFull.value),
      onFailureRecorded,
    );
  }

  async function commitFull(
    build: () => SavePresetFullInput | null,
    presetId: number,
    generationAtStart: number,
    options: CommitFullOptions,
  ): Promise<WriteOutcome> {
    const seq = ++writeSeq;
    const characterAtStart = getCharacterId();
    pendingWrites++;
    const recordFailure = (message: string): WriteOutcome => {
      const outcome = recordCommitOutcome(
        seq,
        presetId,
        generationAtStart,
        characterAtStart,
        { status: "failed", message },
      );
      if (outcome.status === "failed" && writeError.value?.seq === seq)
        options.onFailureRecorded?.(seq);
      return outcome;
    };
    const run = async (): Promise<WriteOutcome> => {
      try {
        if (
          !isCurrent(generationAtStart, presetId) ||
          activePreset.value?.id !== presetId
        )
          return { status: "discarded", reason: "superseded" };
        // A queued write must never derive from the projection cleared by
        // an in-flight select of the same preset: building then would send
        // empty children as a replace-all wipe. Drop it (user re-clicks
        // after the load) — entry-time writable() already passed, so this
        // run-time bail is the only guard on that path. Keyed on the
        // cleared projection itself, not loadingFull: a predecessor write
        // that landed mid-reselect restored a valid projection, and a
        // queued successor may build from it. A preset held by an in-flight
        // remembered-gear apply is dropped too: the direct backend apply
        // would otherwise be overwritten by a queued replace-all built from
        // the pre-apply projection.
        if (
          projectionCleared ||
          presetLoadError.value ||
          gearApplyHolds.has(presetId)
        ) {
          console.warn(
            "[buildPlanner] Queued write dropped: build is (re)loading or applying remembered gear.",
          );
          return { status: "discarded", reason: "reloading" };
        }
        const input = build();
        if (!input) {
          const message =
            options.rejectionMessage?.() ??
            writeFailureMessage(
              options.action,
              "the change is not allowed in the current build state",
            );
          console.warn("[buildPlanner] Rejected preset write:", message);
          return recordFailure(message);
        }
        const validationContext = {
          skillForPower: resolveModSkill,
          slotsForPower: resolveModSlots,
        };
        const blocking = newValidationErrors(
          validatePresetInput(
            fullIntent(aggregate(), input.character_id),
            validationContext,
          ),
          validatePresetInput(input, validationContext),
        );
        if (blocking.length > 0) {
          const detail = blocking.map((issue) => issue.message).join("; ");
          console.warn("[buildPlanner] Rejected invalid preset write:", detail);
          return recordFailure(writeFailureMessage(options.action, detail));
        }
        const full = await invoke<BuildPresetFull>("save_preset_full", {
          presetId,
          input,
        });
        // A canonicalizing save may re-key legacy fallback planner rows; pick
        // up the backend's canonical identity before recording/applying.
        const refresh = refreshCharacterIdentityBestEffort();
        if (refresh) await refresh;
        // Generation + preset id are the response guards: an A→B→A interlude
        // still names this preset, and discarding the response would leave a
        // stale projection the next replace-all write could clobber with. A
        // pre-save read landing later is rejected by its own readSeq check.
        // The write already landed in the DB, so callers that own an
        // independent side effect (gear remembering) must distinguish it from
        // a write that never ran, while the new active preset stays untouched.
        if (
          !isCurrent(generationAtStart, presetId) ||
          activePreset.value?.id !== presetId
        )
          return { status: "landed-discarded" };
        applyFull(full);
        return recordCommitOutcome(
          seq,
          presetId,
          generationAtStart,
          characterAtStart,
          {
            status: "committed",
          },
        );
      } catch (e) {
        const stillCurrent =
          isCurrent(generationAtStart, presetId) &&
          activePreset.value?.id === presetId;
        if (!stillCurrent) {
          console.warn(
            "[buildPlanner] Save failed after the build changed; discarded:",
            e,
          );
          return { status: "discarded", reason: "superseded" };
        }
        console.error("[buildPlanner] Failed to save preset:", e);
        return recordFailure(
          writeFailureMessage(options.action, describeWriteError(e)),
        );
      } finally {
        pendingWrites--;
      }
    };
    const result = writeChain.then(run, run);
    writeChain = result.then(
      () => undefined,
      () => undefined,
    );
    return result;
  }

  /**
   * Replace-all writes are unsafe while a failed read left children empty or
   * a read is still in flight (the projection is cleared mid-load). A save in
   * flight does NOT block: commitFull serializes writes through writeChain
   * and each intent builder re-derives from the projection the previous
   * write left behind, so back-to-back actions (remove→add replaces) queue
   * instead of being silently dropped at this gate.
   */
  function writable(): boolean {
    if (presetLoadError.value) {
      console.warn("[buildPlanner] Edits blocked until the build is reloaded.");
      return false;
    }
    if (loadingFull.value) {
      console.warn("[buildPlanner] Edits blocked during a load.");
      return false;
    }
    return true;
  }

  // ── Computed ──────────────────────────────────────────────────────────────

  function settingsIdentityStamp(): string {
    const settings = useSettingsStore();
    return `${settings.settings.activeCharacterName ?? ""}\u0000${settings.settings.activeServerName ?? ""}`;
  }

  function getCharacterId(): string {
    const stamp = settingsIdentityStamp();
    if (characterIdentity.value) {
      return identityStamp === stamp
        ? characterIdentity.value.character_id
        : "";
    }
    return activePreset.value && activePresetStamp === stamp
      ? activePreset.value.character_id
      : "";
  }

  /** Resolve the backend's canonical planner identity for the current
   * settings scope. Concurrent callers for one settings stamp share a single
   * in-flight promise; absent selection and supersession stay distinct. Never
   * constructs a `Name@Unknown` alias locally. */
  function resolveCharacterIdentityOutcome(): Promise<CharacterIdentityResolution> {
    const settings = useSettingsStore();
    const characterName = settings.settings.activeCharacterName;
    const stamp = settingsIdentityStamp();
    if (!characterName) {
      identityStamp = stamp;
      characterIdentity.value = null;
      return Promise.resolve({ status: "no-character" });
    }
    const inFlight = identityResolutions.get(stamp);
    if (inFlight) return inFlight;
    const serverName = settings.settings.activeServerName;
    const promise = Promise.resolve()
      .then(() =>
        invoke<CanonicalCharacterIdentity>(
          "resolve_build_planner_character_identity",
          {
            characterName,
            serverName: serverName || undefined,
          },
        ),
      )
      .then<CharacterIdentityResolution>((identity) => {
        if (stamp !== settingsIdentityStamp()) {
          return { status: "superseded" };
        }
        const previousId = getCharacterId();
        if (previousId && previousId !== identity.character_id) {
          rekeyCharacterScopedState(previousId, identity.character_id);
        }
        identityStamp = stamp;
        characterIdentity.value = identity;
        identityRefreshWarningShown = false;
        return { status: "resolved", identity };
      })
      .finally(() => {
        if (identityResolutions.get(stamp) === promise) {
          identityResolutions.delete(stamp);
        }
      });
    identityResolutions.set(stamp, promise);
    return promise;
  }

  function cachedFallbackIdentityNeedsRefresh(): boolean {
    const cached = characterIdentity.value;
    if (!cached || identityStamp !== settingsIdentityStamp()) return false;
    if (cached.source === "unknown_fallback") return true;
    const at = cached.character_id.lastIndexOf("@");
    const server =
      at < 0
        ? ""
        : cached.character_id
            .slice(at + 1)
            .trim()
            .toLowerCase();
    return !server || server === "unknown";
  }

  /** Resolve until the current settings scope has a canonical identity or
   * genuinely has no active character. A superseded resolution retries the
   * current stamp instead of surfacing as "no character". A cached fallback
   * identity is re-resolved so a real server discovered after import/login/
   * manual save can move the planner onto its canonical key. */
  async function resolveCharacterIdentitySettled(): Promise<CanonicalCharacterIdentity | null> {
    for (;;) {
      const settings = useSettingsStore();
      const stamp = settingsIdentityStamp();
      if (
        characterIdentity.value &&
        identityStamp === stamp &&
        !cachedFallbackIdentityNeedsRefresh()
      )
        return characterIdentity.value;
      if (!settings.settings.activeCharacterName) {
        identityStamp = stamp;
        characterIdentity.value = null;
        return null;
      }
      const outcome = await resolveCharacterIdentityOutcome();
      if (outcome.status === "resolved") return outcome.identity;
      if (outcome.status === "no-character") return null;
      // Superseded by a settings change: loop to reuse/join the new stamp's
      // resolution without ever invalidating another caller.
    }
  }

  async function resolveCharacterIdentity(): Promise<CanonicalCharacterIdentity | null> {
    return await resolveCharacterIdentitySettled();
  }

  async function ensureCharacterIdentity(): Promise<CanonicalCharacterIdentity | null> {
    return await resolveCharacterIdentitySettled();
  }

  /** Ask the backend to re-resolve a cached `Name@Unknown` identity after an
   * operation that canonicalizes planner rows. Real cached identities are
   * already canonical and skip the extra round-trip; null means no await is
   * needed so non-fallback callers keep their existing microtask flow. */
  function refreshCharacterIdentityIfFallback(): Promise<void> | null {
    if (!cachedFallbackIdentityNeedsRefresh()) return null;
    return resolveCharacterIdentityOutcome().then(() => undefined);
  }

  let identityRefreshWarningShown = false;
  function reportIdentityRefreshFailure(error: unknown, stale: boolean) {
    console.warn(
      stale
        ? "[buildPlanner] Identity refresh failed; using cached identity:"
        : "[buildPlanner] Post-write identity refresh failed; keeping cached identity:",
      error,
    );
    if (!identityRefreshWarningShown) {
      identityRefreshWarningShown = true;
      useToastStore().add(
        "warning",
        "Character identity refresh failed — build data may be stale until reloaded.",
      );
    }
  }

  /** Post-write identity refresh is best effort: the backend mutation has
   *  already committed, so a transient resolve failure must keep the cached
   *  identity stale rather than turn the landed write into a failure. Returns
   *  null when no refresh is needed so callers keep their existing microtask
   *  flow. */
  function refreshCharacterIdentityBestEffort(): Promise<void> | null {
    const refresh = refreshCharacterIdentityIfFallback();
    if (!refresh) return null;
    return refresh.catch((e) => reportIdentityRefreshFailure(e, false));
  }

  async function currentCharacterId(): Promise<string> {
    const stampAtStart = settingsIdentityStamp();
    const current = getCharacterId();
    if (current && !cachedFallbackIdentityNeedsRefresh()) return current;
    let identity: CanonicalCharacterIdentity | null;
    try {
      identity = await resolveCharacterIdentitySettled();
    } catch (e) {
      // Only reuse a cached identity when the settings scope is still the
      // scope this caller started under; a switch (even one whose own
      // resolution already completed) must abort the stale operation.
      if (settingsIdentityStamp() !== stampAtStart) throw e;
      const fallback = getCharacterId();
      if (fallback) {
        reportIdentityRefreshFailure(e, true);
        return fallback;
      }
      throw e;
    }
    if (settingsIdentityStamp() !== stampAtStart) {
      throw new Error("Active character changed; operation abandoned");
    }
    if (!identity) throw new Error("No active character");
    return identity.character_id;
  }

  /** Reactive character identity, so UI prompts can be validated against it. */
  const characterId = computed(() => getCharacterId());

  // The skip report belongs to one character identity: clear it only when the
  // active character actually changes, not on a same-character planner reload
  // or fallback-to-real canonicalization (clearForCharacter runs on every
  // BuildPlannerScreen mount).
  watch(
    characterId,
    (newId, oldId) => {
      if (!newId) {
        gearPromptReport.value = null;
        return;
      }
      if (oldId && characterIdentityMatches(oldId, newId)) return;
      gearPromptReport.value = null;
    },
    { flush: "sync" },
  );

  /** Mods for the currently selected slot */
  const selectedSlotMods = computed(() => {
    if (!selectedSlot.value) return [];
    return presetMods.value.filter((m) => m.equip_slot === selectedSlot.value);
  });

  /** Count of mods per slot */
  const slotModCounts = computed(() => {
    const counts: Record<string, number> = {};
    for (const slot of EQUIPMENT_SLOTS) {
      counts[slot.id] = presetMods.value.filter(
        (m) => m.equip_slot === slot.id && !m.is_augment,
      ).length;
    }
    return counts;
  });

  /** Whether each slot has an augment */
  const slotHasAugment = computed(() => {
    const aug: Record<string, boolean> = {};
    for (const slot of EQUIPMENT_SLOTS) {
      aug[slot.id] = presetMods.value.some(
        (m) => m.equip_slot === slot.id && m.is_augment,
      );
    }
    return aug;
  });

  /** CP recipes assigned to the currently selected slot */
  const selectedSlotCpRecipes = computed(() => {
    if (!selectedSlot.value) return [];
    return slotCpRecipes.value.filter(
      (r) => r.equip_slot === selectedSlot.value,
    );
  });

  /** Total CP used on a specific slot (augment + cp recipes) */
  function getSlotCpUsed(slotId: string): number {
    return (
      getSlotRecipeCpUsed(slotCpRecipes.value, slotId) +
      (slotHasAugment.value[slotId] ? AUGMENT_CP_COST : 0)
    );
  }

  /** Max mods for a specific slot based on its rarity (per-slot) */
  function getMaxModsForSlot(slotId: string): number {
    // Same rarity resolution as getSlotRarity: a slot default (Belt→Uncommon)
    // wins over the preset target when no item exists yet. The shared helper
    // applies slot-specific capacity (Belt = 1 at Uncommon, 0 at Common).
    return getSlotModCapacity(slotId, getSlotRarity(slotId));
  }

  /** Max mods for the currently selected slot (convenience for the mod picker) */
  const maxModsPerSlot = computed(() => {
    if (!selectedSlot.value) {
      const rarity = activePreset.value?.target_rarity ?? "Epic";
      return getRarityDef(rarity).totalMods;
    }
    return getMaxModsForSlot(selectedSlot.value);
  });

  /** Get the level for a specific slot */
  function getSlotLevel(slotId: string): number {
    const item = getSlotItem(slotId);
    return item?.slot_level ?? activePreset.value?.target_level ?? 90;
  }

  /** Get the rarity for a specific slot */
  function getSlotRarity(slotId: string): string {
    const item = getSlotItem(slotId);
    if (item?.slot_rarity) return item.slot_rarity;
    // Use slot-specific default (e.g., Uncommon for Belt) or preset target
    const slotDef = EQUIPMENT_SLOTS.find((s) => s.id === slotId);
    if (slotDef?.defaultRarity) return slotDef.defaultRarity;
    return activePreset.value?.target_rarity ?? "Epic";
  }

  /** Get the primary skill for a specific slot (per-slot override or preset default) */
  function getSlotSkillPrimary(slotId: string): string | null {
    const item = getSlotItem(slotId);
    return (
      item?.slot_skill_primary ?? activePreset.value?.skill_primary ?? null
    );
  }

  /** Get the secondary skill for a specific slot (per-slot override or preset default) */
  function getSlotSkillSecondary(slotId: string): string | null {
    const item = getSlotItem(slotId);
    return (
      item?.slot_skill_secondary ?? activePreset.value?.skill_secondary ?? null
    );
  }

  /** Available powers for the selected slot, filtered by search */
  const filteredPowers = computed(() => {
    if (!modFilter.value) return slotPowers.value;
    const q = modFilter.value.toLowerCase();
    return slotPowers.value.filter((p) => {
      const name = (
        p.prefix ??
        p.suffix ??
        p.internal_name ??
        ""
      ).toLowerCase();
      const effects = p.effects.join(" ").toLowerCase();
      return name.includes(q) || effects.includes(q);
    });
  });

  /** Get the item assigned to a specific slot */
  function getSlotItem(slotId: string): BuildPresetSlotItem | undefined {
    return slotItems.value.find((si) => si.equip_slot === slotId);
  }

  /** Abilities for a specific bar */
  function getBarAbilities(bar: string): BuildPresetAbility[] {
    return presetAbilities.value
      .filter((a) => a.bar === bar)
      .sort((a, b) => a.slot_position - b.slot_position);
  }

  /** Count of abilities per bar */
  const barAbilityCounts = computed(() => ({
    primary: presetAbilities.value.filter((a) => a.bar === "primary").length,
    secondary: presetAbilities.value.filter((a) => a.bar === "secondary")
      .length,
    sidebar: presetAbilities.value.filter((a) => a.bar === "sidebar").length,
  }));

  /** Armor type for each slot (derived from resolved item keywords) */
  const slotArmorTypes = computed(() => {
    const types: Record<string, ArmorType | null> = {};
    for (const slot of EQUIPMENT_SLOTS) {
      const slotItem = getSlotItem(slot.id);
      if (!slotItem || slotItem.item_id === 0) {
        types[slot.id] = null;
        continue;
      }
      const itemInfo = resolvedSlotItems.value[slot.id];
      types[slot.id] = itemInfo
        ? getArmorTypeFromKeywords(itemInfo.keywords ?? [])
        : null;
    }
    return types;
  });

  /** Count of each armor type across armor slots (for 3-piece bonus) */
  const armorTypeCounts = computed(() => {
    const counts: Record<string, number> = {};
    for (const slotId of ARMOR_SET_SLOTS) {
      const type = slotArmorTypes.value[slotId];
      if (type) {
        counts[type] = (counts[type] ?? 0) + 1;
      }
    }
    return counts;
  });

  /** Build summary: all mods grouped by skill */
  const buildSummary = computed(() => {
    const groups: Record<
      string,
      { slot: string; name: string; effects: string[] }[]
    > = {
      primary: [],
      secondary: [],
      generic: [],
    };

    for (const mod of presetMods.value) {
      const entry = {
        slot: mod.equip_slot,
        name: mod.power_name,
        effects: [] as string[],
      };
      groups.generic.push(entry);
    }
    return groups;
  });

  // ── Actions ───────────────────────────────────────────────────────────────

  /**
   * Drop every piece of state tied to the active preset (not the preset list).
   * The prompt queue is owned by the caller: character switches retain it and
   * deletes remove only the deleted preset's entries. The active skip report
   * is cleared by the character-identity watcher and deletePreset.
   */
  function clearActivePresetState() {
    // Invalidate every in-flight load so a deleted preset's mods/items/powers
    // cannot resurrect themselves after this clear (L1 sweep: loadSlotPowers,
    // resolveSlotItemData, loadAvailableCpRecipes, selectPreset).
    generation++;
    selectSeq++;
    projectionCleared = true;
    writeError.value = null;
    activePreset.value = null;
    activePresetStamp = "";
    syncLoadingFull();
    presetMods.value = [];
    slotItems.value = [];
    presetAbilities.value = [];
    slotCpRecipes.value = [];
    selectedSlot.value = null;
    activeBar.value = null;
    slotPowers.value = [];
    modFilter.value = "";
    resolvedSlotItems.value = {};
    availableCpRecipes.value = [];
    loadingCpRecipes.value = false;
    loadingPowers.value = false;
    presetLoadError.value = false;
  }

  /** Drop all per-character state synchronously on a character switch/reload.
   * The skip report is cleared by the character-identity watcher only on an
   * actual character change, so same-character remounts preserve it. */
  function clearForCharacter() {
    presets.value = [];
    clearActivePresetState();
  }

  /** Reload the planner for the current settings identity and auto-select the
   * first preset when none is active. Superseded resolutions retry only while
   * this reload is still the newest request and the settings scope is intact;
   * older continuations never drive list refresh or auto-selection. */
  async function reloadForCharacter(): Promise<void> {
    const requestSeq = ++reloadSeq;
    clearForCharacter();
    const stamp = settingsIdentityStamp();
    let outcome: CharacterIdentityResolution | null = null;
    for (;;) {
      outcome = await resolveCharacterIdentityOutcome();
      if (outcome.status !== "superseded") break;
      if (requestSeq !== reloadSeq || stamp !== settingsIdentityStamp()) return;
    }
    if (!outcome || outcome.status !== "resolved") return;
    const identity = outcome.identity;
    await Promise.all([loadCombatSkills(), loadPresets()]);
    if (requestSeq !== reloadSeq) return;
    if (stamp !== settingsIdentityStamp()) return;
    if (!characterIdentityMatches(getCharacterId(), identity.character_id))
      return;
    if (!activePreset.value && presets.value.length > 0) {
      await selectPreset(presets.value[0]);
    }
  }

  async function loadCombatSkills() {
    if (combatSkills.value.length > 0) return;
    combatSkills.value = await invoke<SkillInfo[]>("get_combat_skills");
  }

  async function loadPresets() {
    const generationAtStart = generation;
    const presetsSeqAtStart = ++presetsSeq;
    const stampAtStart = settingsIdentityStamp();
    let characterId = getCharacterId();
    if (!characterId || cachedFallbackIdentityNeedsRefresh()) {
      try {
        const identity = await resolveCharacterIdentitySettled();
        if (!identity) return;
        if (settingsIdentityStamp() !== stampAtStart) return;
        characterId = identity.character_id;
      } catch (e) {
        // Only fall back within the same settings scope; a concurrent switch
        // must not load presets under the old or newly selected character.
        if (settingsIdentityStamp() !== stampAtStart) throw e;
        const fallback = getCharacterId();
        if (!fallback) throw e;
        reportIdentityRefreshFailure(e, true);
        characterId = fallback;
      }
    }
    let result: BuildPreset[];
    try {
      result = await invoke<BuildPreset[]>("get_build_presets", {
        characterId,
      });
    } catch (e) {
      // A failed reload must not discard the last good list, even when it is
      // the newest request (LOW). Surface the failure without letting a stale
      // load/identity poison a newer request.
      if (
        generationAtStart !== generation ||
        presetsSeqAtStart !== presetsSeq ||
        settingsIdentityStamp() !== stampAtStart ||
        !characterIdentityMatches(characterId, getCharacterId())
      )
        return;
      recordPresetListFailure(describeWriteError(e));
      return;
    }
    if (
      generationAtStart !== generation ||
      presetsSeqAtStart !== presetsSeq ||
      settingsIdentityStamp() !== stampAtStart ||
      !characterIdentityMatches(characterId, getCharacterId())
    )
      return;
    presets.value = result;
    // A successful refresh clears only its own list-level banner; build write
    // failures stay until a committed write or identity switch clears them.
    if (writeError.value?.presetId === null) writeError.value = null;
  }

  /**
   * Stand-in row for a just-created preset missing from a failed list
   * refresh: selectPreset replaces it with the backend row on a successful
   * read, so the build stays selectable instead of vanishing until remount.
   */
  function placeholderPreset(
    id: number,
    partial: Partial<BuildPreset>,
  ): BuildPreset {
    const preset: BuildPreset = {
      id,
      character_id: getCharacterId(),
      name: "",
      skill_primary: null,
      skill_secondary: null,
      target_level: 90,
      target_rarity: "Epic",
      notes: null,
      created_at: "",
      updated_at: "",
      ...partial,
    };
    // List it too: selected-only would vanish from the selector on switch
    // until the next successful list refresh. The backend row replaces
    // this entry wholesale on the next loadPresets.
    if (!presets.value.some((p) => p.id === id))
      presets.value = [preset, ...presets.value];
    return preset;
  }

  async function createPreset(
    name: string,
    skillPrimary?: string,
    skillSecondary?: string,
  ) {
    const generationAtStart = generation;
    const stampAtStart = settingsIdentityStamp();
    const selectSeqAtStart = selectSeq;
    let characterId = await currentCharacterId();
    if (!isOperationScopeCurrent(generationAtStart, stampAtStart))
      throw new Error("Active character changed; create abandoned");
    const activeAtStart = activePreset.value?.id ?? null;
    const id = await invoke<number>("create_build_preset", {
      input: {
        character_id: characterId,
        name,
        skill_primary: skillPrimary ?? null,
        skill_secondary: skillSecondary ?? null,
        target_level: 90,
        target_rarity: "Epic",
      },
    });
    const refresh = refreshCharacterIdentityBestEffort();
    if (refresh) await refresh;
    const refreshedCharacterId = getCharacterId();
    if (
      refreshedCharacterId &&
      characterIdentityMatches(characterId, refreshedCharacterId)
    )
      characterId = refreshedCharacterId;
    // Refresh the list regardless of a concurrent switch, then recheck before
    // selecting so a manual choice is never yanked back (S-M2). No early return
    // here: the remembered-gear apply below must still run for the new preset
    // after a same-character preset switch during create/load (M2); a
    // character identity change is handled by the guard below.
    await loadPresets();
    if (
      isOperationScopeCurrent(generationAtStart, stampAtStart) &&
      characterIdentityMatches(characterId, getCharacterId()) &&
      selectSeqAtStart === selectSeq &&
      (activePreset.value?.id ?? null) === activeAtStart
    ) {
      const preset =
        presets.value.find((p) => p.id === id) ??
        placeholderPreset(id, {
          name,
          skill_primary: skillPrimary ?? null,
          skill_secondary: skillSecondary ?? null,
        });
      await selectPreset(preset);
    }
    // The backend resolves and writes the remembered loadout in one
    // transaction; the frontend only consumes its report (CHANGE 2). A rejected
    // invoke is still surfaced as a report instead of an uncaught rejection.
    //
    // Identity guard: a mid-create character switch (generation/character
    // change) abandons the remembered-gear apply instead of writing under the
    // captured identity for the new active character; no refresh, hold, or
    // prompt is left for the switched-to identity. A same-character preset
    // switch does not bump generation, so the apply still runs for the new
    // build (M2).
    let gear: RememberedGearApplyResult | null = null;
    if (
      isOperationScopeCurrent(generationAtStart, stampAtStart) &&
      characterIdentityMatches(characterId, getCharacterId())
    ) {
      // Hold the edit/queued-write gate for the target preset while the
      // backend apply writes directly (it bypasses the store queue): a
      // replace-all edit landing after it would rewrite children from the
      // pre-apply projection and wipe the auto-filled gear with no skip
      // report. The hold is per preset (other presets stay editable) and
      // remains held through the post-apply refresh so switching away and
      // back during the apply cannot expose a pre-apply projection to edits.
      beginGearApplyHold(id);
      try {
        // Drain any write queued before the hold; queued writes that have not
        // started are dropped by commitFull's hold guard.
        await writeChain;
        if (
          isOperationScopeCurrent(generationAtStart, stampAtStart) &&
          characterIdentityMatches(characterId, getCharacterId())
        ) {
          try {
            gear = await invoke<RememberedGearApplyResult>(
              "apply_remembered_gear",
              {
                presetId: id,
                character: characterId,
              },
            );
          } catch (e) {
            console.warn("[buildPlanner] Remembered gear apply failed:", e);
            gear = {
              applied: 0,
              skipped: [{ slot: "", reason: "apply-failed" }],
            };
          }
          // The backend wrote gear into the created preset; refresh the
          // displayed aggregate so the newly created build is not shown empty
          // (H1). A manual re-pick of the same build during apply must not
          // discard this refresh: that load can snapshot pre-apply state, and
          // gear.skipped may be empty so no prompt would cover the gap —
          // preset + current-character identity is the guard.
          if (
            isOperationScopeCurrent(generationAtStart, stampAtStart) &&
            activePreset.value?.id === id &&
            characterIdentityMatches(characterId, getCharacterId()) &&
            !deletedPresetIds.has(id)
          ) {
            const refreshed =
              presets.value.find((p) => p.id === id) ??
              (activePreset.value?.id === id ? activePreset.value : null);
            if (refreshed) await selectPreset(refreshed);
          }
        }
      } finally {
        endGearApplyHold(id);
      }
    }
    // Reports are queued, never replaced, and bound to the creating character
    // rather than the volatile presets list: a same-character switch during
    // apply/select must not drop the report (M2). A character change during
    // apply drops the report with the abandoned identity so no stale prompt is
    // queued for another character; a delete that completed during the awaits
    // is the other exception (recheck liveness at push time so no dead head is
    // queued) (M1). It stays queued until that build is active.
    if (
      gear !== null &&
      gear.skipped.length > 0 &&
      isOperationScopeCurrent(generationAtStart, stampAtStart) &&
      characterIdentityMatches(characterId, getCharacterId()) &&
      !deletedPresetIds.has(id)
    ) {
      gearPromptQueue.value.push({
        presetId: id,
        characterId,
        token: ++gearPromptSeq,
        skipped: gear.skipped.map((s) => {
          const reason = s.reason as RememberedGearSkipReason;
          return {
            slotId: s.slot,
            reason: APPLY_SKIP_REASONS.has(reason)
              ? reason
              : ("unknown" as RememberedGearSkipReason),
          };
        }),
      });
    }
    return id;
  }

  async function exportPreset(presetId: number): Promise<string> {
    return await invoke<string>("export_build_preset", { presetId });
  }

  async function importPreset(encoded: string) {
    const generationAtStart = generation;
    const stampAtStart = settingsIdentityStamp();
    const selectSeqAtStart = selectSeq;
    let characterId = await currentCharacterId();
    if (!isOperationScopeCurrent(generationAtStart, stampAtStart))
      throw new Error("Active character changed; import abandoned");
    const activeAtStart = activePreset.value?.id ?? null;
    const id = await invoke<number>("import_build_preset", {
      characterId,
      encoded,
    });
    const refresh = refreshCharacterIdentityBestEffort();
    if (refresh) await refresh;
    const refreshedCharacterId = getCharacterId();
    if (
      refreshedCharacterId &&
      characterIdentityMatches(characterId, refreshedCharacterId)
    )
      characterId = refreshedCharacterId;
    // Refresh even if the character changed during the invoke (S-M2/B10 LOW):
    // the list must not stay stale just because this import is no longer ours.
    await loadPresets();
    if (
      !isOperationScopeCurrent(generationAtStart, stampAtStart) ||
      selectSeqAtStart !== selectSeq ||
      !characterIdentityMatches(characterId, getCharacterId()) ||
      (activePreset.value?.id ?? null) !== activeAtStart
    )
      return id;
    const preset =
      presets.value.find((p) => p.id === id) ??
      placeholderPreset(id, { name: "Imported build" });
    await selectPreset(preset);
    return id;
  }

  async function clonePreset(sourceId: number, newName: string) {
    const generationAtStart = generation;
    const stampAtStart = settingsIdentityStamp();
    const selectSeqAtStart = selectSeq;
    let characterId = await currentCharacterId();
    if (!isOperationScopeCurrent(generationAtStart, stampAtStart))
      throw new Error("Active character changed; clone abandoned");
    const activeAtStart = activePreset.value?.id ?? null;
    const id = await invoke<number>("clone_build_preset", {
      presetId: sourceId,
      newName,
    });
    const refresh = refreshCharacterIdentityBestEffort();
    if (refresh) await refresh;
    const refreshedCharacterId = getCharacterId();
    if (
      refreshedCharacterId &&
      characterIdentityMatches(characterId, refreshedCharacterId)
    )
      characterId = refreshedCharacterId;
    await loadPresets();
    if (
      !isOperationScopeCurrent(generationAtStart, stampAtStart) ||
      selectSeqAtStart !== selectSeq ||
      !characterIdentityMatches(characterId, getCharacterId()) ||
      (activePreset.value?.id ?? null) !== activeAtStart
    )
      return id;
    const source = presets.value.find((p) => p.id === sourceId);
    const preset =
      presets.value.find((p) => p.id === id) ??
      placeholderPreset(id, {
        name: newName,
        skill_primary: source?.skill_primary ?? null,
        skill_secondary: source?.skill_secondary ?? null,
        target_level: source?.target_level ?? 90,
        target_rarity: source?.target_rarity ?? "Epic",
      });
    await selectPreset(preset);
    return id;
  }

  async function selectPreset(preset: BuildPreset) {
    const generationAtStart = generation;
    // A switch (or reload) drops any stale build write-error from the previous
    // view; in-flight writes from the old identity cannot re-arm it. A
    // character-scoped list refresh failure (presetId null) survives selection
    // so auto-select after a failed list reload does not silence it.
    writeError.value = nextWriteErrorAfterSelection(writeError.value);
    // A write applying mid-read bumps readSeq; this read's snapshot may then
    // predate that write, so its result must not overwrite the fresher state.
    const readSeqAtStart = readSeq;
    // Every selection advances the sequence: an earlier A load must not be
    // able to commit over a newer A load after an A→B→A interlude (M1).
    const selectSeqAtStart = ++selectSeq;
    // Writes are blocked during the in-flight read, but the error banner is
    // only shown on a real failure (no flash on every normal switch).
    fullLoads++;
    activePreset.value = preset;
    activePresetStamp = settingsIdentityStamp();
    syncLoadingFull();
    selectedSlot.value = null;
    activeBar.value = null;
    slotPowers.value = [];
    loadingPowers.value = false;
    availableCpRecipes.value = [];
    loadingCpRecipes.value = false;
    // Never render the previous build's children under the new header (M4).
    projectionCleared = true;
    presetMods.value = [];
    slotItems.value = [];
    resolvedSlotItems.value = {};
    presetAbilities.value = [];
    slotCpRecipes.value = [];
    // One IPC round-trip reads preset + all children from one snapshot; the
    // per-select sequence still guards the commit against A→B→A (CHANGE 1).
    let full: BuildPresetFull | null;
    let readFailed = false;
    try {
      full = await invoke<BuildPresetFull | null>("get_build_preset_full", {
        presetId: preset.id,
      });
    } catch (e) {
      console.warn("[buildPlanner] Aggregate read failed:", e);
      full = null;
      readFailed = true;
      // A late failure from a superseded build must not poison a healthy one.
      if (
        isCurrent(generationAtStart, preset.id) &&
        isSelectCurrent(selectSeqAtStart, preset.id)
      )
        presetLoadError.value = true;
    }
    if (
      !isCurrent(generationAtStart, preset.id) ||
      !isSelectCurrent(selectSeqAtStart, preset.id)
    ) {
      endFullLoad();
      return;
    }
    if (!full) {
      // A transient read failure is not a deletion: keep the header and
      // refresh the selector instead of blanking the tab (LOW).
      activePreset.value = readFailed ? preset : null;
      void loadPresets();
      endFullLoad();
      return;
    }
    if (readSeqAtStart !== readSeq) {
      // A write landed while this read was in flight and already applied a
      // fresher aggregate; discard the possibly pre-save snapshot.
      endFullLoad();
      return;
    }
    applyFull(full);
    endFullLoad();
  }

  /** Retry the failed aggregate read; a successful read re-enables writes. */
  function retryPresetLoad() {
    if (activePreset.value) void selectPreset(activePreset.value);
  }

  /** Resolve once every queued aggregate write has settled (ok or failed).
   * Commands that read the committed DB (export/clone) await this so they
   * never report pre-queue state as final. */
  function flushWrites(): Promise<void> {
    return writeChain.then(
      () => undefined,
      () => undefined,
    );
  }

  async function updatePreset(
    updates: Partial<BuildPreset>,
  ): Promise<WriteOutcome> {
    if (!activePreset.value)
      return { status: "discarded", reason: "superseded" };
    // Entry-blocked (loading / failed read) throws like a save failure so
    // callers don't proceed as if the change landed (e.g. clearing a bar
    // after a skill change that was dropped at the gate).
    if (!writable()) {
      const detail = presetLoadError.value
        ? "Build failed to load — retry the load"
        : "Build is still loading";
      recordWriteFailure("save build", detail);
      throw new Error(detail);
    }
    const generationAtStart = generation;
    const presetId = activePreset.value.id;
    const outcome = await commitFull(
      () => {
        // Derive fields from the projection at run time: a queued earlier
        // preset-field write must not be clobbered by entry-time captures.
        // The `in` checks let an explicit null clear a default skill.
        const current = aggregate().preset;
        const fields = {
          name: updates.name ?? current.name,
          skill_primary:
            "skill_primary" in updates
              ? (updates.skill_primary ?? null)
              : current.skill_primary,
          skill_secondary:
            "skill_secondary" in updates
              ? (updates.skill_secondary ?? null)
              : current.skill_secondary,
          target_level: updates.target_level ?? current.target_level,
          target_rarity: updates.target_rarity ?? current.target_rarity,
          notes: "notes" in updates ? (updates.notes ?? null) : current.notes,
        };
        return updatePresetFieldsIntent(aggregate(), getCharacterId(), fields);
      },
      presetId,
      generationAtStart,
      { action: "save build" },
    );
    if (outcome.status === "committed") {
      await loadPresets();
      return outcome;
    }
    if (outcome.status === "landed-discarded") {
      // The write landed on the captured build, but a switch discarded the
      // response; this is not an error and the new build needs no reload.
      return outcome;
    }
    if (outcome.status === "discarded") {
      // A switch discard is not an error. Return it so dependent callers
      // (ability-bar clear) can gate on a landed commit; a same-preset reload
      // discard means the write never ran, so keep throwing.
      if (outcome.reason === "superseded") return outcome;
      throw new Error("Build is still loading");
    }
    // Still on this build: the save failed (commitFull recorded the detail),
    // and callers surface errors by catching — resolve-void would silently
    // revert their control with no reason shown.
    throw new Error("Failed to save build changes");
  }

  async function deletePreset(id: number) {
    const generationAtStart = generation;
    const characterAtStart = getCharacterId();
    // Capture a successor by id before the reload: the backend orders by
    // updated_at with no tiebreaker, so a positional lookup is not stable (L2).
    const before = presets.value;
    const oldIndex = before.findIndex((p) => p.id === id);
    const successorId =
      oldIndex >= 0 && oldIndex + 1 < before.length
        ? before[oldIndex + 1].id
        : oldIndex > 0
          ? before[oldIndex - 1].id
          : null;
    await invoke("delete_build_preset", { presetId: id });
    deletedPresetIds.add(id);
    if (gearPromptReport.value?.presetId === id) gearPromptReport.value = null;
    // Drop only reports for the deleted build, including non-head queued ones,
    // before any guard can early-return: a stale head would block the FIFO
    // forever (M3). Other builds' order survives.
    gearPromptQueue.value = gearPromptQueue.value.filter(
      (p) => p.presetId !== id,
    );
    if (
      !isCurrent(generationAtStart) ||
      !characterIdentityMatches(characterAtStart, getCharacterId())
    )
      return;
    // A manual switch during the invoke wins; never clear the newly selected
    // build's state (M1). Drop the deleted id from the selector immediately so
    // it is not offered during the reload window (L6).
    presets.value = presets.value.filter((p) => p.id !== id);
    const stillActive = activePreset.value?.id === id;
    if (stillActive) clearActivePresetState();
    // clearActivePresetState invalidates in-flight loads, so re-anchor guards.
    const generationAfterClear = generation;
    await loadPresets();
    if (
      !isCurrent(generationAfterClear) ||
      !characterIdentityMatches(characterAtStart, getCharacterId())
    )
      return;
    // Fill only the void we created; a selection made in flight wins (L1/M1).
    if (stillActive && !activePreset.value && presets.value.length > 0) {
      const next =
        presets.value.find((p) => p.id === successorId) ?? presets.value[0];
      await selectPreset(next);
    }
  }

  async function selectSlot(slotId: string) {
    // Clicking the already-selected slot deselects it, collapsing the slot detail
    // panel and revealing the global "Search All Mods" catalog in the center pane.
    if (selectedSlot.value === slotId) {
      selectedSlot.value = null;
      activeBar.value = null;
      modFilter.value = "";
      return;
    }
    selectedSlot.value = slotId;
    activeBar.value = null;
    modFilter.value = "";
    await Promise.all([loadSlotPowers(), loadAvailableCpRecipes()]);
  }

  async function loadSlotPowers() {
    if (!selectedSlot.value || !activePreset.value) {
      slotPowers.value = [];
      return;
    }
    loadingPowers.value = true;
    powersLoads++;
    const generationAtStart = generation;
    const selectSeqAtStart = selectSeq;
    const loadSeqAtStart = ++powersLoadSeq;
    const presetId = activePreset.value.id;
    const slotId = selectedSlot.value;
    const stillCurrent = () =>
      loadSeqAtStart === powersLoadSeq &&
      isCurrent(generationAtStart, presetId) &&
      isSelectCurrent(selectSeqAtStart, presetId) &&
      selectedSlot.value === slotId;
    try {
      const level = getSlotLevel(slotId);
      const powers = await invoke<SlotTsysPower[]>("get_tsys_powers_for_slot", {
        skillPrimary: getSlotSkillPrimary(slotId),
        skillSecondary: getSlotSkillSecondary(slotId),
        equipSlot: slotId,
        targetLevel: level,
      });
      if (!stillCurrent()) return;
      slotPowers.value = powers;
      mergePowerSkills(powers);
    } catch (e) {
      console.error("[buildPlanner] Failed to load slot powers:", e);
      if (stillCurrent()) slotPowers.value = [];
    } finally {
      // Only the last in-flight load may clear the global flag.
      powersLoads--;
      if (powersLoads === 0) loadingPowers.value = false;
    }
  }

  /** Add a mod to the currently selected slot */
  async function addMod(
    power: SlotTsysPower,
    isAugment: boolean = false,
    tierId?: string,
  ) {
    if (!activePreset.value) return;
    if (!selectedSlot.value) {
      recordWriteFailure("add mod", "no slot is selected");
      return;
    }
    if (!writable()) {
      blockedWriteOutcome("add mod");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    const slotId = selectedSlot.value;
    // Skill lookup for the run-time constraint re-derivation: the slot
    // browser's loaded powers for this (entry-time selected) slot.
    const powersAtEntry = slotPowers.value;
    mergePowerSkills([power]);
    await commitFull(
      () =>
        addModIntent(
          aggregate(),
          getCharacterId(),
          slotId,
          power,
          isAugment,
          tierId ?? power.tier_id ?? undefined,
          // Captured slot's cap, NOT maxModsPerSlot (the current selection's
          // cap at run time): a slot switch during the queued wait must not
          // drop this add or over-fill the target slot.
          getMaxModsForSlot(slotId),
          getSlotRarity(slotId),
          powersAtEntry,
          { skillForPower: resolveModSkill, slotLevel: getSlotLevel(slotId) },
        ),
      presetId,
      generationAtStart,
      {
        action: "add mod",
        rejectionMessage: () =>
          writeFailureMessage(
            "add mod",
            "the slot is full, already has that mod, or the mod does not fit this slot",
          ),
      },
    );
  }

  /** Change the tier of an existing mod */
  async function changeModTier(mod: BuildPresetMod, tierId: string) {
    if (!activePreset.value) return;
    if (!writable()) {
      blockedWriteOutcome("change mod tier");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    await commitFull(
      () => changeModTierIntent(aggregate(), getCharacterId(), mod, tierId),
      presetId,
      generationAtStart,
      {
        action: "change mod tier",
        rejectionMessage: () =>
          writeFailureMessage(
            "change mod tier",
            "the mod is no longer on this build",
          ),
      },
    );
  }

  /** Remove a mod from the build */
  async function removeMod(mod: BuildPresetMod) {
    if (!activePreset.value) return;
    if (!writable()) {
      blockedWriteOutcome("remove mod");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    await commitFull(
      () => removeModIntent(aggregate(), getCharacterId(), mod),
      presetId,
      generationAtStart,
      {
        action: "remove mod",
        rejectionMessage: () =>
          writeFailureMessage(
            "remove mod",
            "the mod is no longer on this build",
          ),
      },
    );
  }

  /**
   * Apply a mod (by internal name) to an explicit slot from the global catalog
   * search — without selecting the slot or disturbing the slot-detail view.
   * Loads that slot's eligible powers for its level, then enforces the same
   * capacity/duplicate/skill-rarity constraints the slot mod browser uses.
   * Returns { ok } plus a reason code when it can't be applied.
   */
  async function addCatalogModToSlot(
    slotId: string,
    internalName: string,
  ): Promise<{
    ok: boolean;
    reason?: string;
    recordedErrorSeq: number | null;
  }> {
    if (!activePreset.value)
      return { ok: false, reason: "no-preset", recordedErrorSeq: null };
    let recordedErrorSeq: number | null = null;
    const recordIfOwned = (seq: number) => {
      recordedErrorSeq = seq;
    };
    if (!writable()) {
      blockedWriteOutcome("add mod", recordIfOwned);
      return {
        ok: false,
        reason: presetLoadError.value ? "load-error" : "load-failed",
        recordedErrorSeq,
      };
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    const selectSeqAtStart = selectSeq;

    let powers: SlotTsysPower[];
    try {
      powers = await invoke<SlotTsysPower[]>("get_tsys_powers_for_slot", {
        skillPrimary: getSlotSkillPrimary(slotId),
        skillSecondary: getSlotSkillSecondary(slotId),
        equipSlot: slotId,
        targetLevel: getSlotLevel(slotId),
      });
    } catch {
      return { ok: false, reason: "load-error", recordedErrorSeq: null };
    }
    // A switch mid-fetch must not commit this slot's mod to the new build (M3).
    if (
      !isSelectCurrent(selectSeqAtStart, presetId) ||
      !isCurrent(generationAtStart, presetId)
    )
      return { ok: false, reason: "preset-changed", recordedErrorSeq: null };

    const power = powers.find(
      (p) => (p.internal_name ?? p.key) === internalName,
    );
    if (!power)
      return { ok: false, reason: "not-eligible", recordedErrorSeq: null };
    mergePowerSkills(powers);

    const rarity = getSlotRarity(slotId);
    const maxMods = getMaxModsForSlot(slotId);
    const character = getCharacterId();
    const preview = catalogModIntent(
      aggregate(),
      character,
      slotId,
      power,
      powers,
      rarity,
      maxMods,
      { slotLevel: getSlotLevel(slotId), skillForPower: resolveModSkill },
    );
    // With a write queued ahead, the preview reflects the pre-write
    // projection (e.g. "full" before a queued remove frees the slot): defer
    // the verdict to the run-time re-derivation instead of rejecting here.
    if ("reason" in preview && pendingWrites === 0)
      return { ok: false, reason: preview.reason, recordedErrorSeq: null };
    // Re-derive at execution time so a queued earlier write cannot be clobbered.
    let deferredReason: string | undefined;
    const outcome = await commitFull(
      () => {
        const fresh = catalogModIntent(
          aggregate(),
          character,
          slotId,
          power,
          powers,
          getSlotRarity(slotId),
          getMaxModsForSlot(slotId),
          { slotLevel: getSlotLevel(slotId), skillForPower: resolveModSkill },
        );
        if ("reason" in fresh) {
          deferredReason = fresh.reason;
          return null;
        }
        return fresh.input;
      },
      presetId,
      generationAtStart,
      {
        action: "add mod",
        rejectionMessage: () =>
          deferredReason
            ? intentRejectionMessage("add mod", deferredReason)
            : undefined,
        onFailureRecorded: recordIfOwned,
      },
    );
    if (outcome.status === "committed")
      return { ok: true, recordedErrorSeq: null };
    if (deferredReason)
      return { ok: false, reason: deferredReason, recordedErrorSeq };
    if (outcome.status === "landed-discarded")
      return { ok: false, reason: "preset-changed", recordedErrorSeq: null };
    if (outcome.status === "discarded")
      return {
        ok: false,
        reason:
          outcome.reason === "reloading" ? "load-failed" : "preset-changed",
        recordedErrorSeq: null,
      };
    return { ok: false, reason: "save-failed", recordedErrorSeq };
  }

  /** When skills or level change, reload available powers for selected slot */
  async function onBuildParamsChanged() {
    if (selectedSlot.value) {
      await loadSlotPowers();
    }
  }

  /** Resolve full item data for all slot items (for keywords, armor type, etc.) */
  async function resolveSlotItemData(
    selectSeqAtStart: number,
    readSeqAtStart: number,
  ) {
    const generationAtStart = generation;
    const presetId = activePreset.value?.id;
    const resolved: Record<string, ItemInfo> = {};
    for (const si of slotItems.value) {
      if (si.item_id === 0) continue;
      try {
        const info = await invoke<ItemInfo | null>("resolve_item", {
          reference: String(si.item_id),
        });
        if (info) {
          resolved[si.equip_slot] = info;
        }
      } catch {
        // Item might not resolve
      }
    }
    if (
      !isCurrent(generationAtStart, presetId) ||
      !isSelectCurrent(selectSeqAtStart, presetId) ||
      readSeqAtStart !== readSeq
    )
      return;
    resolvedSlotItems.value = resolved;
  }

  /** Set or replace the base item for a specific slot */
  async function setSlotItem(
    slotId: string,
    itemId: number,
    itemName: string | null,
    slotLevel?: number,
    slotRarity?: string,
    isCrafted?: boolean,
    isMasterwork?: boolean,
  ) {
    if (!activePreset.value) return;
    if (!writable()) {
      blockedWriteOutcome("set slot item");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    // Slot-specific default rarity (Belt→Uncommon, Racial→Common) wins over the
    // preset target so capped slots don't get saved with an impossible rarity.
    const defaultRarity = EQUIPMENT_SLOTS.find(
      (s) => s.id === slotId,
    )?.defaultRarity;
    await commitFull(
      () => {
        const existingItem = getSlotItem(slotId);
        return setSlotItemIntent(aggregate(), getCharacterId(), {
          equip_slot: slotId,
          item_id: itemId,
          item_name: itemName,
          slot_level:
            slotLevel ??
            existingItem?.slot_level ??
            activePreset.value?.target_level ??
            90,
          slot_rarity:
            slotRarity ??
            existingItem?.slot_rarity ??
            defaultRarity ??
            activePreset.value?.target_rarity ??
            "Epic",
          is_crafted: isCrafted ?? existingItem?.is_crafted ?? false,
          is_masterwork: isMasterwork ?? existingItem?.is_masterwork ?? false,
          slot_skill_primary: existingItem?.slot_skill_primary ?? null,
          slot_skill_secondary: existingItem?.slot_skill_secondary ?? null,
        });
      },
      presetId,
      generationAtStart,
      { action: "set slot item" },
    );
  }

  /** Update slot properties without changing the item */
  async function updateSlotProps(
    slotId: string,
    props: {
      slot_level?: number;
      slot_rarity?: string;
      is_crafted?: boolean;
      is_masterwork?: boolean;
      slot_skill_primary?: string | null;
      slot_skill_secondary?: string | null;
    },
  ) {
    if (!activePreset.value) return;
    if (!writable()) {
      blockedWriteOutcome("update slot properties");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    const outcome = await commitFull(
      () => updateSlotPropsIntent(aggregate(), getCharacterId(), slotId, props),
      presetId,
      generationAtStart,
      { action: "update slot properties" },
    );
    if (outcome.status !== "committed") return;
    // Reload powers if this is the selected slot and skills or level changed
    if (
      slotId === selectedSlot.value &&
      (props.slot_level != null ||
        props.slot_skill_primary !== undefined ||
        props.slot_skill_secondary !== undefined)
    ) {
      await loadSlotPowers();
    }
  }

  /**
   * Fetch the character's equippable items (from their latest items report),
   * grouped by planner slot and ordered best-guess first, for the loadout picker.
   * The report can't flag which item is actually worn, so the user confirms.
   */
  async function fetchEquippedCandidates(): Promise<EquippedCandidatesResult> {
    if (!activePreset.value)
      return { reason: "no-preset", slots: [], remembered: {} };
    const identity = await ensureCharacterIdentity();
    if (!identity) return { reason: "no-character", slots: [], remembered: {} };

    const [slots, rememberedRows] = await Promise.all([
      invoke<EquippedSlotCandidates[]>("get_equipped_gear_candidates", {
        characterName: identity.character_name,
        serverName:
          identity.server_name === "Unknown" ? undefined : identity.server_name,
      }),
      invoke<RememberedGearSlot[]>("get_remembered_build_gear", {
        characterId: identity.character_id,
      }).catch((e) => {
        console.warn("[buildPlanner] Could not load remembered gear:", e);
        return [] as RememberedGearSlot[];
      }),
    ]);
    const remembered: Record<string, RememberedGearChoice> = {};
    for (const row of rememberedRows)
      remembered[row.equip_slot] = {
        item_id: row.item_id,
        fingerprint: row.fingerprint,
      };
    if (slots.length === 0) return { reason: "no-gear", slots, remembered };
    return { reason: null, slots, remembered };
  }

  /**
   * Persist the user's confirmed slot→item choices for `characterId`
   * (captured at apply time, so a character switch during the picker write
   * cannot silently drop the remembering — the backend validates that the
   * character exists). Not gated on writable()/presetLoadError: this write
   * is independent of the preset aggregate.
   */
  async function rememberEquippedGear(
    selections: EquippedSelection[],
    characterId: string,
  ): Promise<void> {
    if (selections.length === 0) return;
    const remember: RememberedGearInput[] = selections.map(
      ({ equip_slot, item }) => ({ equip_slot, item }),
    );
    await invoke("remember_build_gear", {
      characterId,
      selections: remember,
    });
    const refresh = refreshCharacterIdentityBestEffort();
    if (refresh) await refresh;
  }

  /**
   * Apply a user-confirmed loadout from the picker. For each chosen slot this sets
   * the base item (id, name, level, rarity, crafted flag) and replaces that slot's
   * mods with the item's TSys powers plus any imbued augment. Slots the user left
   * unselected are untouched. Returns the applied count separately from a
   * best-effort remember-step failure so a successful import is never lost.
   *
   * `expectedIdentity` binds a UI-held prompt to the preset/character that
   * armed it (L3). Automatic application now lives in the backend command.
   */
  async function applyEquippedGear(
    selections: EquippedSelection[],
    expectedIdentity?: { presetId: number; characterId: string },
  ): Promise<EquippedGearApplyOutcome> {
    if (!activePreset.value || selections.length === 0)
      return equippedGearApplyOutcome(0);
    if (!writable()) {
      blockedWriteOutcome("apply equipment");
      return equippedGearApplyOutcome(0);
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    const settingsStampAtStart = settingsIdentityStamp();
    const characterAtStart = getCharacterId();
    // Both values were captured synchronously above, so the generation guard
    // could never fail here (LOW); only identity can reject this apply.
    if (
      expectedIdentity &&
      (expectedIdentity.presetId !== presetId ||
        !characterIdentityMatches(
          expectedIdentity.characterId,
          characterAtStart,
        ))
    )
      return equippedGearApplyOutcome(0);

    const outcome = await commitFull(
      () => applyEquippedGearIntent(aggregate(), characterAtStart, selections),
      presetId,
      generationAtStart,
      { action: "apply equipment" },
    );
    if (outcome.status !== "committed" && outcome.status !== "landed-discarded")
      return equippedGearApplyOutcome(0);
    const supersededAfterCommit = outcome.status === "landed-discarded";
    // Remembering is best-effort: the aggregate itself was already written
    // (even when a preset switch discarded the UI response). Bound to the
    // captured character, not the current one: a switch during the remember
    // invoke must not silently un-remember a confirmed pick. The failure is
    // returned to the picker so the success message is honest.
    const refreshedCharacterId = getCharacterId();
    const rememberCharacterId =
      refreshedCharacterId &&
      settingsIdentityStamp() === settingsStampAtStart &&
      characterIdentityMatches(characterAtStart, refreshedCharacterId)
        ? refreshedCharacterId
        : characterAtStart;
    try {
      await rememberEquippedGear(selections, rememberCharacterId);
    } catch (e) {
      console.warn("[buildPlanner] Could not save gear choices:", e);
      return equippedGearApplyOutcome(
        selections.length,
        e,
        supersededAfterCommit,
      );
    }
    return equippedGearApplyOutcome(
      selections.length,
      null,
      supersededAfterCommit,
    );
  }

  /** Clear the base item for a specific slot */
  async function clearSlotItem(slotId?: string) {
    if (!activePreset.value) return;
    if (!writable()) {
      blockedWriteOutcome("clear slot item");
      return;
    }
    const slot = slotId ?? selectedSlot.value;
    if (!slot) {
      recordWriteFailure("clear slot item", "no slot is selected");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    await commitFull(
      () => clearSlotItemIntent(aggregate(), getCharacterId(), slot),
      presetId,
      generationAtStart,
      { action: "clear slot item" },
    );
  }

  /** Select an ability bar for editing */
  function selectBar(bar: "primary" | "secondary" | "sidebar") {
    activeBar.value = bar;
    selectedSlot.value = null;
    slotPowers.value = [];
  }

  /** Set an ability at a specific slot position on the active bar.
   *  Replaces whatever was in that slot (if anything). */
  async function setAbilityAtSlot(
    bar: "primary" | "secondary" | "sidebar",
    slotPosition: number,
    abilityId: number,
    abilityName: string | null,
  ) {
    if (!activePreset.value) return;
    if (!writable()) {
      blockedWriteOutcome("set ability");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    await commitFull(
      () =>
        setAbilityIntent(
          aggregate(),
          getCharacterId(),
          bar,
          slotPosition,
          abilityId,
          abilityName,
        ),
      presetId,
      generationAtStart,
      { action: "set ability" },
    );
  }

  /** Clear a specific slot on a bar */
  async function clearAbilitySlot(
    bar: "primary" | "secondary" | "sidebar",
    slotPosition: number,
  ) {
    if (!activePreset.value) return;
    if (!writable()) {
      blockedWriteOutcome("clear ability slot");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    await commitFull(
      () =>
        clearAbilitySlotIntent(
          aggregate(),
          getCharacterId(),
          bar,
          slotPosition,
        ),
      presetId,
      generationAtStart,
      { action: "clear ability slot" },
    );
  }

  /** Clear all abilities from a bar */
  async function clearBar(
    bar: "primary" | "secondary" | "sidebar",
  ): Promise<WriteOutcome> {
    if (!activePreset.value)
      return { status: "discarded", reason: "superseded" };
    if (!writable()) return blockedWriteOutcome("clear ability bar");
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    return await commitFull(
      () => clearBarIntent(aggregate(), getCharacterId(), bar),
      presetId,
      generationAtStart,
      { action: "clear ability bar" },
    );
  }

  /** Remove an ability from a bar */
  async function removeAbility(ability: BuildPresetAbility) {
    if (!activePreset.value) return;
    if (!writable()) {
      blockedWriteOutcome("remove ability");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    await commitFull(
      () => removeAbilityIntent(aggregate(), getCharacterId(), ability),
      presetId,
      generationAtStart,
      {
        action: "remove ability",
        rejectionMessage: () =>
          writeFailureMessage(
            "remove ability",
            "the ability is no longer on that bar",
          ),
      },
    );
  }

  // ── CP Recipe Actions ───────────────────────────────────────────────────

  async function loadAvailableCpRecipes() {
    if (!selectedSlot.value) {
      availableCpRecipes.value = [];
      return;
    }
    loadingCpRecipes.value = true;
    cpRecipeLoads++;
    const generationAtStart = generation;
    const selectSeqAtStart = selectSeq;
    const loadSeqAtStart = ++cpRecipeLoadSeq;
    const presetId = activePreset.value?.id;
    const slotId = selectedSlot.value;
    const stillCurrent = () =>
      loadSeqAtStart === cpRecipeLoadSeq &&
      isCurrent(generationAtStart, presetId) &&
      isSelectCurrent(selectSeqAtStart, presetId) &&
      selectedSlot.value === slotId;
    try {
      const recipes = await invoke<CpRecipeOption[]>(
        "get_cp_recipes_for_slot",
        {
          equipSlot: slotId,
        },
      );
      if (!stillCurrent()) return;
      availableCpRecipes.value = recipes;
    } catch (e) {
      // A failed load must not leave the previous slot's recipes listed (and
      // addable) under the new slot.
      console.error("[buildPlanner] Failed to load CP recipes:", e);
      if (stillCurrent()) availableCpRecipes.value = [];
    } finally {
      // Only the last in-flight load may clear the global flag.
      cpRecipeLoads--;
      if (cpRecipeLoads === 0) loadingCpRecipes.value = false;
    }
  }

  async function addCpRecipe(recipe: CpRecipeOption) {
    if (!activePreset.value) return;
    if (!selectedSlot.value) {
      recordWriteFailure("add CP recipe", "no slot is selected");
      return;
    }
    if (!writable()) {
      blockedWriteOutcome("add CP recipe");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    const equipSlot = selectedSlot.value;
    await commitFull(
      () => addCpRecipeIntent(aggregate(), getCharacterId(), equipSlot, recipe),
      presetId,
      generationAtStart,
      {
        action: "add CP recipe",
        rejectionMessage: () =>
          writeFailureMessage(
            "add CP recipe",
            "the slot has no room or budget for that recipe",
          ),
      },
    );
  }

  async function removeCpRecipe(recipe: BuildPresetCpRecipe) {
    if (!activePreset.value) return;
    if (!writable()) {
      blockedWriteOutcome("remove CP recipe");
      return;
    }
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    await commitFull(
      () => removeCpRecipeIntent(aggregate(), getCharacterId(), recipe),
      presetId,
      generationAtStart,
      {
        action: "remove CP recipe",
        rejectionMessage: () =>
          writeFailureMessage(
            "remove CP recipe",
            "the recipe is no longer on this slot",
          ),
      },
    );
  }

  return {
    // State
    presets,
    activePreset,
    presetMods,
    combatSkills,
    selectedSlot,
    slotPowers,
    loadingPowers,
    modFilter,
    slotItems,
    presetAbilities,
    activeBar,
    resolvedSlotItems,
    slotCpRecipes,
    availableCpRecipes,
    loadingCpRecipes,
    loadingFull,
    presetLoadError,
    writeError,
    sidebarSlotCount,
    pendingGearPrompt,
    gearPromptReport,
    // Computed
    characterId,
    selectedSlotMods,
    selectedSlotCpRecipes,
    slotModCounts,
    slotHasAugment,
    maxModsPerSlot,
    filteredPowers,
    buildSummary,
    barAbilityCounts,
    slotArmorTypes,
    armorTypeCounts,
    // Actions
    loadCombatSkills,
    consumeGearPrompt,
    installGearPromptReport,
    clearGearPromptReport,
    setGearPromptReportPickerUnavailable,
    markGearPromptReportSyntheticSatisfied,
    loadPresets,
    clearForCharacter,
    reloadForCharacter,
    resolveCharacterIdentity,
    createPreset,
    clonePreset,
    exportPreset,
    importPreset,
    selectPreset,
    retryPresetLoad,
    flushWrites,
    clearWriteError,
    updatePreset,
    deletePreset,
    selectSlot,
    loadSlotPowers,
    addMod,
    removeMod,
    addCatalogModToSlot,
    changeModTier,
    onBuildParamsChanged,
    getSlotItem,
    resolveModSkill,
    getSlotLevel,
    getSlotRarity,
    getSlotSkillPrimary,
    getSlotSkillSecondary,
    getMaxModsForSlot,
    setSlotItem,
    updateSlotProps,
    fetchEquippedCandidates,
    applyEquippedGear,
    clearSlotItem,
    getBarAbilities,
    selectBar,
    setAbilityAtSlot,
    clearAbilitySlot,
    clearBar,
    removeAbility,
    getSlotCpUsed,
    loadAvailableCpRecipes,
    addCpRecipe,
    removeCpRecipe,
  };
});

// Enable proper Pinia hot-module replacement: without this, editing a store action
// during `tauri dev` leaves the already-instantiated singleton running the old code.
if (import.meta.hot) {
  import.meta.hot.accept(
    acceptHMRUpdate(useBuildPlannerStore, import.meta.hot),
  );
}
