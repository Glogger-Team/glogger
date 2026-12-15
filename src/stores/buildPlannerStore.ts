import { defineStore, acceptHMRUpdate } from "pinia";
import { ref, computed } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useSettingsStore } from "./settingsStore";
import type {
  BuildPreset,
  BuildPresetMod,
  BuildPresetModInput,
  BuildPresetSlotItem,
  BuildPresetAbility,
  BuildPresetAbilityInput,
  BuildPresetCpRecipe,
  CpRecipeOption,
  BuildPresetFull,
  SlotTsysPower,
  EquippedSlotCandidates,
  EquippedCandidatesResult,
  EquippedSelection,
  RememberedGearInput,
  RememberedGearSlot,
} from "../types/buildPlanner";
import {
  EQUIPMENT_SLOTS,
  ARMOR_SET_SLOTS,
  AUGMENT_CP_COST,
  getRarityDef,
  getArmorTypeFromKeywords,
  computeSlotConstraints,
} from "../types/buildPlanner";
import type { ArmorType } from "../types/buildPlanner";
import type { SkillInfo } from "../types/gameData/skills";
import type { ItemInfo } from "../types/gameData/items";

/** Why a remembered slot could not be auto-filled into a new build. */
export type RememberedGearSkipReason =
  | "no-candidate"
  | "ambiguous-type"
  | "augment-uncertain"
  | "apply-failed"
  | "unknown";

/** Monotonic prompt ids: retiring a prompt must not reset the sequence (L2). */
let gearPromptSeq = 0;
/** Deleted ids are remembered so a create whose apply outlives a delete cannot
 * re-arm a prompt for a preset no build can activate (B10 M1). */
const deletedPresetIds = new Set<number>();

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
  "apply-failed",
]);

/** A create-flow request to review skipped gear, bound to its preset + character. */
export interface RememberedGearPrompt {
  presetId: number;
  characterId: string;
  token: number;
  skipped: RememberedGearSkip[];
}

export const useBuildPlannerStore = defineStore("buildPlanner", () => {
  // ── State ─────────────────────────────────────────────────────────────────

  const presets = ref<BuildPreset[]>([]);
  const activePreset = ref<BuildPreset | null>(null);
  const presetMods = ref<BuildPresetMod[]>([]);
  const combatSkills = ref<SkillInfo[]>([]);
  const selectedSlot = ref<string | null>(null);
  const slotPowers = ref<SlotTsysPower[]>([]);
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
  /** Configurable sidebar slot count (default 6, max 12) */
  const sidebarSlotCount = ref(6);
  /** Queued create-flow reports: a second create must not drop the first (M1). */
  const gearPromptQueue = ref<RememberedGearPrompt[]>([]);
  /** First queued report actionable for the active character/build: a retained
   * prompt for another identity must never head-block a later one (B11 M2). */
  const pendingGearPrompt = computed<RememberedGearPrompt | null>(() => {
    const character = getCharacterId();
    const presetId = activePreset.value?.id;
    return (
      gearPromptQueue.value.find(
        (p) =>
          p.characterId === character &&
          (presetId === undefined || p.presetId === presetId),
      ) ?? null
    );
  });

  function consumeGearPrompt(token: number) {
    gearPromptQueue.value = gearPromptQueue.value.filter(
      (p) => p.token !== token,
    );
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

  function isCurrent(generationAtStart: number, presetId?: number): boolean {
    return (
      generationAtStart === generation &&
      (presetId === undefined || activePreset.value?.id === presetId)
    );
  }

  function isSelectCurrent(seq: number, presetId?: number): boolean {
    return (
      seq === selectSeq &&
      (presetId === undefined || activePreset.value?.id === presetId)
    );
  }

  /** Replace-all writes are unsafe while a failed read left children empty. */
  function writable(): boolean {
    if (!presetLoadError.value) return true;
    console.warn("[buildPlanner] Edits blocked until the build is reloaded.");
    return false;
  }

  // ── Computed ──────────────────────────────────────────────────────────────

  function getCharacterId(): string {
    const settings = useSettingsStore();
    return `${settings.settings.activeCharacterName ?? "Unknown"}@${settings.settings.activeServerName ?? "Unknown"}`;
  }

  /** Reactive character identity, so UI prompts can be validated against it. */
  const characterId = computed(() => getCharacterId());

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
    let used = 0;
    if (slotHasAugment.value[slotId]) used += AUGMENT_CP_COST;
    used += slotCpRecipes.value
      .filter((r) => r.equip_slot === slotId)
      .reduce((sum, r) => sum + r.cp_cost, 0);
    return used;
  }

  /** Max mods for a specific slot based on its rarity (per-slot) */
  function getMaxModsForSlot(slotId: string): number {
    // Fixed-effect slots (Racial) never take mods, whatever rarity is stored.
    if (EQUIPMENT_SLOTS.find((s) => s.id === slotId)?.noMods) return 0;
    const item = getSlotItem(slotId);
    const rarity =
      item?.slot_rarity ?? activePreset.value?.target_rarity ?? "Epic";
    return getRarityDef(rarity).totalMods;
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
   * deletes remove only the deleted preset's entries.
   */
  function clearActivePresetState() {
    // Invalidate every in-flight load so a deleted preset's mods/items/powers
    // cannot resurrect themselves after this clear (L1 sweep: loadSlotPowers,
    // resolveSlotItemData, loadAvailableCpRecipes, selectPreset).
    generation++;
    selectSeq++;
    activePreset.value = null;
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

  /** Drop all per-character state synchronously on a character switch. */
  function clearForCharacter() {
    presets.value = [];
    clearActivePresetState();
  }

  async function loadCombatSkills() {
    if (combatSkills.value.length > 0) return;
    combatSkills.value = await invoke<SkillInfo[]>("get_combat_skills");
  }

  async function loadPresets() {
    const generationAtStart = generation;
    const presetsSeqAtStart = ++presetsSeq;
    const characterId = getCharacterId();
    let result: BuildPreset[];
    try {
      result = await invoke<BuildPreset[]>("get_build_presets", {
        characterId,
      });
    } catch (e) {
      // A failed reload must not discard the last good list, even when it is
      // the newest request (LOW).
      console.warn("[buildPlanner] Failed to refresh preset list:", e);
      return;
    }
    if (
      generationAtStart !== generation ||
      presetsSeqAtStart !== presetsSeq ||
      characterId !== getCharacterId()
    )
      return;
    presets.value = result;
  }

  async function createPreset(
    name: string,
    skillPrimary?: string,
    skillSecondary?: string,
  ) {
    const generationAtStart = generation;
    const selectSeqAtStart = selectSeq;
    const characterId = getCharacterId();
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
    // Refresh the list regardless of a concurrent switch, then recheck before
    // selecting so a manual choice is never yanked back (S-M2). No early return
    // here: the remembered-gear apply below must still run for the new preset
    // even if the user switched away during create/load (M2).
    await loadPresets();
    if (
      isCurrent(generationAtStart) &&
      characterId === getCharacterId() &&
      selectSeqAtStart === selectSeq &&
      activePreset.value?.id === activeAtStart
    ) {
      const preset = presets.value.find((p) => p.id === id);
      if (preset) await selectPreset(preset);
    }
    // The backend resolves and writes the remembered loadout in one
    // transaction; the frontend only consumes its report (CHANGE 2). A rejected
    // invoke is still surfaced as a report instead of an uncaught rejection.
    let gear: RememberedGearApplyResult;
    try {
      gear = await invoke<RememberedGearApplyResult>("apply_remembered_gear", {
        presetId: id,
        character: characterId,
      });
    } catch (e) {
      console.warn("[buildPlanner] Remembered gear apply failed:", e);
      gear = { applied: 0, skipped: [{ slot: "", reason: "apply-failed" }] };
    }
    // The backend wrote gear into the created preset; refresh the displayed
    // aggregate so the newly created build is not shown empty (H1).
    if (
      activePreset.value?.id === id &&
      isCurrent(generationAtStart, id) &&
      selectSeqAtStart === selectSeq &&
      characterId === getCharacterId()
    ) {
      const refreshed = presets.value.find((p) => p.id === id);
      if (refreshed) await selectPreset(refreshed);
    }
    // Reports are queued, never replaced, and bound to the creating character
    // rather than the volatile presets list: a switch during apply/select must
    // not drop the report (M2). A delete that completed during the awaits is
    // the one exception: recheck liveness at push time so no dead head is
    // queued (M1). It stays queued until that build is active.
    if (gear.skipped.length > 0 && !deletedPresetIds.has(id)) {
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
    const selectSeqAtStart = selectSeq;
    const characterId = getCharacterId();
    const activeAtStart = activePreset.value?.id ?? null;
    const id = await invoke<number>("import_build_preset", {
      characterId,
      encoded,
    });
    // Refresh even if the character changed during the invoke (S-M2/B10 LOW):
    // the list must not stay stale just because this import is no longer ours.
    await loadPresets();
    if (
      !isCurrent(generationAtStart) ||
      selectSeqAtStart !== selectSeq ||
      characterId !== getCharacterId() ||
      activePreset.value?.id !== activeAtStart
    )
      return id;
    const preset = presets.value.find((p) => p.id === id);
    if (preset) await selectPreset(preset);
    return id;
  }

  async function clonePreset(sourceId: number, newName: string) {
    const generationAtStart = generation;
    const selectSeqAtStart = selectSeq;
    const characterId = getCharacterId();
    const activeAtStart = activePreset.value?.id ?? null;
    const id = await invoke<number>("clone_build_preset", {
      presetId: sourceId,
      newName,
    });
    await loadPresets();
    if (
      !isCurrent(generationAtStart) ||
      selectSeqAtStart !== selectSeq ||
      characterId !== getCharacterId() ||
      activePreset.value?.id !== activeAtStart
    )
      return id;
    const preset = presets.value.find((p) => p.id === id);
    if (preset) await selectPreset(preset);
    return id;
  }

  async function selectPreset(preset: BuildPreset) {
    const generationAtStart = generation;
    // Every selection advances the sequence: an earlier A load must not be
    // able to commit over a newer A load after an A→B→A interlude (M1).
    const selectSeqAtStart = ++selectSeq;
    const readSeqAtStart = readSeq;
    presetLoadError.value = false;
    activePreset.value = preset;
    selectedSlot.value = null;
    activeBar.value = null;
    slotPowers.value = [];
    loadingPowers.value = false;
    availableCpRecipes.value = [];
    loadingCpRecipes.value = false;
    // Never render the previous build's children under the new header (M4).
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
    )
      return;
    if (!full) {
      // A transient read failure is not a deletion: keep the header and
      // refresh the selector instead of blanking the tab (LOW).
      activePreset.value = readFailed ? preset : null;
      void loadPresets();
      return;
    }
    presetLoadError.value = false;
    activePreset.value = full.preset;
    presetMods.value = full.mods;
    slotItems.value = full.slot_items;
    presetAbilities.value = full.abilities.map((a) => ({
      ...a,
      bar: a.bar as BuildPresetAbility["bar"],
    }));
    slotCpRecipes.value = full.cp_recipes;
    // Resolve full item data (icons, keywords, etc.) in background
    void resolveSlotItemData(selectSeqAtStart, readSeqAtStart);
  }

  /** Retry the failed aggregate read; a successful read re-enables writes. */
  function retryPresetLoad() {
    if (activePreset.value) void selectPreset(activePreset.value);
  }

  async function updatePreset(updates: Partial<BuildPreset>) {
    if (!activePreset.value || !writable()) return;
    const generationAtStart = generation;
    const selectSeqAtStart = selectSeq;
    const presetId = activePreset.value.id;
    const input = {
      id: activePreset.value.id,
      name: updates.name ?? activePreset.value.name,
      // Skills are nullable: use the `in` check so an explicit null (clearing the
      // default skill via the "None" option) is honored rather than coalesced back.
      skill_primary:
        "skill_primary" in updates
          ? (updates.skill_primary ?? null)
          : activePreset.value.skill_primary,
      skill_secondary:
        "skill_secondary" in updates
          ? (updates.skill_secondary ?? null)
          : activePreset.value.skill_secondary,
      target_level: updates.target_level ?? activePreset.value.target_level,
      target_rarity: updates.target_rarity ?? activePreset.value.target_rarity,
      notes: updates.notes ?? activePreset.value.notes,
    };
    await invoke("update_build_preset", { input });
    // isSelectCurrent with presetId already proves activePreset is this build.
    if (
      !isCurrent(generationAtStart, presetId) ||
      !isSelectCurrent(selectSeqAtStart, presetId)
    )
      return;
    // Update local state
    Object.assign(activePreset.value, updates);
    await loadPresets();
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
    // Drop only reports for the deleted build, including non-head queued ones,
    // before any guard can early-return: a stale head would block the FIFO
    // forever (M3). Other builds' order survives.
    gearPromptQueue.value = gearPromptQueue.value.filter(
      (p) => p.presetId !== id,
    );
    if (!isCurrent(generationAtStart) || characterAtStart !== getCharacterId())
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
      characterAtStart !== getCharacterId()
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
    const presetId = activePreset.value.id;
    const slotId = selectedSlot.value;
    const stillCurrent = () =>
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
    if (!activePreset.value || !selectedSlot.value) return;

    // Check if this power is already assigned to this slot
    const existing = presetMods.value.find(
      (m) =>
        m.equip_slot === selectedSlot.value &&
        m.power_name === (power.internal_name ?? power.key),
    );
    if (existing) return; // no duplicates on same slot

    // Check slot capacity
    const slotMods = presetMods.value.filter(
      (m) => m.equip_slot === selectedSlot.value && !m.is_augment,
    );
    if (!isAugment && slotMods.length >= maxModsPerSlot.value) return;

    // Check augment limit (1 per slot)
    if (isAugment && slotHasAugment.value[selectedSlot.value]) return;

    const nextOrder =
      Math.max(
        0,
        ...presetMods.value
          .filter((m) => m.equip_slot === selectedSlot.value)
          .map((m) => m.sort_order),
      ) + 1;

    const effectiveTierId = tierId ?? power.tier_id;

    // Add to local state immediately
    presetMods.value.push({
      id: -Date.now(), // temp id
      preset_id: activePreset.value.id,
      equip_slot: selectedSlot.value,
      power_name: power.internal_name ?? power.key,
      tier: effectiveTierId
        ? parseInt(effectiveTierId.replace("id_", ""))
        : null,
      is_augment: isAugment,
      sort_order: nextOrder,
    });

    await saveMods();
  }

  /** Change the tier of an existing mod */
  async function changeModTier(mod: BuildPresetMod, tierId: string) {
    const target = presetMods.value.find((m) => m === mod);
    if (!target) return;
    target.tier = parseInt(tierId.replace("id_", ""));
    await saveMods();
  }

  /** Remove a mod from the build */
  async function removeMod(mod: BuildPresetMod) {
    presetMods.value = presetMods.value.filter((m) => m !== mod);
    await saveMods();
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
  ): Promise<{ ok: boolean; reason?: string }> {
    if (!activePreset.value) return { ok: false, reason: "no-preset" };
    if (!writable()) return { ok: false, reason: "load-failed" };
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
      return { ok: false, reason: "load-failed" };
    }
    // A switch mid-fetch must not commit this slot's mod to the new build (M3).
    if (
      !isSelectCurrent(selectSeqAtStart, presetId) ||
      !isCurrent(generationAtStart, presetId)
    )
      return { ok: false, reason: "preset-changed" };

    const power = powers.find(
      (p) => (p.internal_name ?? p.key) === internalName,
    );
    if (!power) return { ok: false, reason: "not-eligible" };

    const powerName = power.internal_name ?? power.key;
    if (
      presetMods.value.some(
        (m) => m.equip_slot === slotId && m.power_name === powerName,
      )
    ) {
      return { ok: false, reason: "duplicate" };
    }

    const regularMods = presetMods.value.filter(
      (m) => m.equip_slot === slotId && !m.is_augment,
    );
    if (regularMods.length >= getMaxModsForSlot(slotId))
      return { ok: false, reason: "full" };

    // Skill/rarity constraint check (mirrors the slot mod browser).
    const skillCounts = new Map<string, number>();
    let genCount = 0;
    for (const m of regularMods) {
      const p = powers.find(
        (sp) => (sp.internal_name ?? sp.key) === m.power_name,
      );
      const s = p?.skill;
      if (!s || s === "AnySkill" || s === "Endurance") genCount++;
      else skillCounts.set(s, (skillCounts.get(s) ?? 0) + 1);
    }
    const isGeneric =
      !power.skill || power.skill === "AnySkill" || power.skill === "Endurance";
    const constraints = computeSlotConstraints(
      getSlotRarity(slotId),
      skillCounts,
      genCount,
    );
    if (isGeneric) {
      if (!constraints.canAddGeneric) return { ok: false, reason: "no-room" };
    } else if (skillCounts.has(power.skill!)) {
      if (!constraints.canAddSkillMod) return { ok: false, reason: "no-room" };
    } else if (!constraints.canAddNewSkill) {
      return { ok: false, reason: "no-room" };
    }

    const nextOrder =
      Math.max(
        0,
        ...presetMods.value
          .filter((m) => m.equip_slot === slotId)
          .map((m) => m.sort_order),
      ) + 1;

    presetMods.value.push({
      id: -Date.now(),
      preset_id: presetId,
      equip_slot: slotId,
      power_name: powerName,
      tier: power.tier_id ? parseInt(power.tier_id.replace("id_", "")) : null,
      is_augment: false,
      sort_order: nextOrder,
    });
    await saveMods(presetId);
    return { ok: true };
  }

  /** Persist all mods to the database */
  async function saveMods(presetIdOverride?: number) {
    if (!writable()) return;
    const presetId = presetIdOverride ?? activePreset.value?.id;
    if (presetId === undefined) return;
    const generationAtStart = generation;
    const selectSeqAtStart = selectSeq;
    const modsInput: BuildPresetModInput[] = presetMods.value.map((m) => ({
      equip_slot: m.equip_slot,
      power_name: m.power_name,
      tier: m.tier,
      is_augment: m.is_augment,
      sort_order: m.sort_order,
    }));
    await invoke("set_build_preset_mods", {
      presetId,
      mods: modsInput,
    });
    // Reload to get server-assigned IDs
    const mods = await invoke<BuildPresetMod[]>("get_build_preset_mods", {
      presetId,
    });
    if (
      !isCurrent(generationAtStart, presetId) ||
      !isSelectCurrent(selectSeqAtStart, presetId)
    )
      return;
    presetMods.value = mods;
  }

  /** When skills or level change, reload available powers for selected slot */
  async function onBuildParamsChanged() {
    if (selectedSlot.value) {
      await loadSlotPowers();
    }
  }

  /** Load all slot items for the active preset */
  async function loadSlotItems() {
    if (!activePreset.value) {
      slotItems.value = [];
      resolvedSlotItems.value = {};
      return;
    }
    const generationAtStart = generation;
    // A read refresh advances readSeq, not selectSeq: writers that captured
    // selectSeq (applyEquippedGear/saveMods) stay valid across this reload (H1).
    // Both axes are captured so a same-character A→B→A switch or a competing
    // reload on either axis invalidates this read (M1).
    const selectSeqAtStart = selectSeq;
    const readSeqAtStart = ++readSeq;
    const presetId = activePreset.value.id;
    const items = await invoke<BuildPresetSlotItem[]>(
      "get_build_preset_slot_items",
      {
        presetId,
      },
    );
    if (
      !isCurrent(generationAtStart, presetId) ||
      !isSelectCurrent(selectSeqAtStart, presetId) ||
      readSeqAtStart !== readSeq
    )
      return;
    slotItems.value = items;
    await resolveSlotItemData(selectSeqAtStart, readSeqAtStart);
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
    if (!activePreset.value || !writable()) return;
    const existingItem = getSlotItem(slotId);
    // Slot-specific default rarity (Belt→Uncommon, Racial→Common) wins over the
    // preset target so capped slots don't get saved with an impossible rarity.
    const defaultRarity = EQUIPMENT_SLOTS.find(
      (s) => s.id === slotId,
    )?.defaultRarity;
    await invoke("set_build_preset_slot_item", {
      input: {
        preset_id: activePreset.value.id,
        equip_slot: slotId,
        item_id: itemId,
        item_name: itemName,
        slot_level:
          slotLevel ??
          existingItem?.slot_level ??
          activePreset.value.target_level ??
          90,
        slot_rarity:
          slotRarity ??
          existingItem?.slot_rarity ??
          defaultRarity ??
          activePreset.value.target_rarity ??
          "Epic",
        is_crafted: isCrafted ?? existingItem?.is_crafted ?? false,
        is_masterwork: isMasterwork ?? existingItem?.is_masterwork ?? false,
      },
    });
    await loadSlotItems();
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
    if (!activePreset.value || !writable()) return;
    // Capture the target identity before the awaits so an A→B→A interlude
    // cannot write the placeholder under the new preset id (M2).
    const presetId = activePreset.value.id;
    const targetLevel = activePreset.value.target_level ?? 90;
    const existing = getSlotItem(slotId);
    if (!existing) {
      // If no item set yet, we need to create a placeholder entry
      // Use item_id 0 as "no item" placeholder
      await invoke("set_build_preset_slot_item", {
        input: {
          preset_id: presetId,
          equip_slot: slotId,
          item_id: 0,
          item_name: null,
          slot_level: props.slot_level ?? targetLevel,
          slot_rarity: props.slot_rarity ?? getSlotRarity(slotId),
          is_crafted: props.is_crafted ?? false,
          is_masterwork: props.is_masterwork ?? false,
        },
      });
      // If skills were provided, update them separately
      if (
        props.slot_skill_primary !== undefined ||
        props.slot_skill_secondary !== undefined
      ) {
        await invoke("update_build_preset_slot_props", {
          presetId,
          equipSlot: slotId,
          slotLevel: null,
          slotRarity: null,
          isCrafted: null,
          isMasterwork: null,
          slotSkillPrimary: props.slot_skill_primary ?? null,
          slotSkillSecondary: props.slot_skill_secondary ?? null,
        });
      }
    } else {
      await invoke("update_build_preset_slot_props", {
        presetId,
        equipSlot: slotId,
        slotLevel: props.slot_level ?? null,
        slotRarity: props.slot_rarity ?? null,
        isCrafted: props.is_crafted ?? null,
        isMasterwork: props.is_masterwork ?? null,
        slotSkillPrimary: props.slot_skill_primary ?? null,
        slotSkillSecondary: props.slot_skill_secondary ?? null,
      });
    }
    await loadSlotItems();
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
    const settings = useSettingsStore();
    const characterName = settings.settings.activeCharacterName;
    const serverName = settings.settings.activeServerName;
    if (!characterName)
      return { reason: "no-character", slots: [], remembered: {} };

    const [slots, rememberedRows] = await Promise.all([
      invoke<EquippedSlotCandidates[]>("get_equipped_gear_candidates", {
        characterName,
        serverName: serverName || undefined,
      }),
      invoke<RememberedGearSlot[]>("get_remembered_build_gear", {
        characterId: getCharacterId(),
      }).catch((e) => {
        console.warn("[buildPlanner] Could not load remembered gear:", e);
        return [] as RememberedGearSlot[];
      }),
    ]);
    const remembered: Record<string, number> = {};
    for (const row of rememberedRows) remembered[row.equip_slot] = row.item_id;
    if (slots.length === 0) return { reason: "no-gear", slots, remembered };
    return { reason: null, slots, remembered };
  }

  /** Persist the user's confirmed slot→item choices for this character. */
  async function rememberEquippedGear(
    selections: EquippedSelection[],
  ): Promise<void> {
    if (selections.length === 0 || !writable()) return;
    const remember: RememberedGearInput[] = selections.map(
      ({ equip_slot, item }) => ({ equip_slot, item }),
    );
    await invoke("remember_build_gear", {
      characterId: getCharacterId(),
      selections: remember,
    });
  }

  /**
   * Apply a user-confirmed loadout from the picker. For each chosen slot this sets
   * the base item (id, name, level, rarity, crafted flag) and replaces that slot's
   * mods with the item's TSys powers plus any imbued augment. Slots the user left
   * unselected are untouched. Returns the number of slots applied.
   *
   * `expectedIdentity` binds a UI-held prompt to the preset/character that
   * armed it (L3). Automatic application now lives in the backend command.
   */
  async function applyEquippedGear(
    selections: EquippedSelection[],
    expectedIdentity?: { presetId: number; characterId: string },
  ): Promise<number> {
    if (!activePreset.value || selections.length === 0 || !writable()) return 0;
    const presetId = activePreset.value.id;
    const generationAtStart = generation;
    const selectSeqAtStart = selectSeq;
    const characterAtStart = getCharacterId();
    // Both values were captured synchronously above, so the generation guard
    // could never fail here (LOW); only identity can reject this apply.
    if (
      expectedIdentity &&
      (expectedIdentity.presetId !== presetId ||
        expectedIdentity.characterId !== characterAtStart)
    )
      return 0;
    const targetSlots = new Set(selections.map((s) => s.equip_slot));
    // Snapshot before the awaits: a preset switch mid-apply must not read the
    // new preset's masterwork flags for writes targeting the captured preset.
    const priorItems = new Map(slotItems.value.map((s) => [s.equip_slot, s]));

    // Rebuild the full mod list: keep mods on untouched slots, replace the
    // chosen slots' mods with the selected item's powers.
    const newMods: BuildPresetModInput[] = presetMods.value
      .filter((m) => !targetSlots.has(m.equip_slot))
      .map((m) => ({
        equip_slot: m.equip_slot,
        power_name: m.power_name,
        tier: m.tier,
        is_augment: m.is_augment,
        sort_order: m.sort_order,
      }));
    for (const { equip_slot, item } of selections) {
      item.mods.forEach((mod, i) => {
        newMods.push({
          equip_slot,
          power_name: mod.power_name,
          tier: mod.tier,
          is_augment: mod.is_augment,
          sort_order: i,
        });
      });
    }

    // Writes target the captured preset in their own committed transactions; a
    // switch mid-apply must not abort between them. Emptiness is checked before
    // apply starts; mid-write edits stay in the accepted concurrent-edit backlog.
    // Set the base item for each chosen slot.
    for (const { equip_slot, item } of selections) {
      await invoke("set_build_preset_slot_item", {
        input: {
          preset_id: presetId,
          equip_slot,
          item_id: item.item_id,
          item_name: item.item_name,
          slot_level: item.slot_level,
          slot_rarity: item.slot_rarity,
          is_crafted: item.is_crafted,
          is_masterwork:
            priorItems.get(equip_slot)?.item_id === item.item_id &&
            item.slot_rarity === "Legendary"
              ? (priorItems.get(equip_slot)?.is_masterwork ?? false)
              : false,
        },
      });
    }

    await invoke("set_build_preset_mods", { presetId, mods: newMods });
    // Remembering is best-effort: the preset itself was already written.
    if (
      generation === generationAtStart &&
      getCharacterId() === characterAtStart
    ) {
      try {
        await rememberEquippedGear(selections);
      } catch (e) {
        console.warn("[buildPlanner] Could not save gear choices:", e);
      }
    }

    if (
      isCurrent(generationAtStart, presetId) &&
      isSelectCurrent(selectSeqAtStart, presetId)
    ) {
      await loadSlotItems();
      const mods = await invoke<BuildPresetMod[]>("get_build_preset_mods", {
        presetId,
      });
      if (
        isCurrent(generationAtStart, presetId) &&
        isSelectCurrent(selectSeqAtStart, presetId)
      )
        presetMods.value = mods;
    }

    return selections.length;
  }

  /** Clear the base item for a specific slot */
  async function clearSlotItem(slotId?: string) {
    if (!activePreset.value || !writable()) return;
    const slot = slotId ?? selectedSlot.value;
    if (!slot) return;
    await invoke("clear_build_preset_slot_item", {
      presetId: activePreset.value.id,
      equipSlot: slot,
    });
    await loadSlotItems();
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

    // Remove any existing ability at this slot position
    presetAbilities.value = presetAbilities.value.filter(
      (a) => !(a.bar === bar && a.slot_position === slotPosition),
    );

    // Also remove this exact ability if it's elsewhere on the same bar (no duplicates)
    presetAbilities.value = presetAbilities.value.filter(
      (a) => !(a.bar === bar && a.ability_id === abilityId),
    );

    presetAbilities.value.push({
      id: -Date.now(),
      preset_id: activePreset.value.id,
      bar,
      slot_position: slotPosition,
      ability_id: abilityId,
      ability_name: abilityName,
    });

    await saveBarAbilities(bar);
  }

  /** Clear a specific slot on a bar */
  async function clearAbilitySlot(
    bar: "primary" | "secondary" | "sidebar",
    slotPosition: number,
  ) {
    if (!activePreset.value) return;
    presetAbilities.value = presetAbilities.value.filter(
      (a) => !(a.bar === bar && a.slot_position === slotPosition),
    );
    await saveBarAbilities(bar);
  }

  /** Clear all abilities from a bar */
  async function clearBar(bar: "primary" | "secondary" | "sidebar") {
    if (!activePreset.value) return;
    presetAbilities.value = presetAbilities.value.filter((a) => a.bar !== bar);
    await saveBarAbilities(bar);
  }

  /** Remove an ability from a bar */
  async function removeAbility(ability: BuildPresetAbility) {
    presetAbilities.value = presetAbilities.value.filter((a) => a !== ability);
    await saveBarAbilities(ability.bar);
  }

  /** Persist abilities for a specific bar (preserves slot_position values) */
  async function saveBarAbilities(bar: string) {
    if (!activePreset.value || !writable()) return;
    const generationAtStart = generation;
    const selectSeqAtStart = selectSeq;
    const presetId = activePreset.value.id;
    const barAbilities = presetAbilities.value
      .filter((a) => a.bar === bar)
      .sort((a, b) => a.slot_position - b.slot_position);

    const input: BuildPresetAbilityInput[] = barAbilities.map((a) => ({
      bar: a.bar,
      slot_position: a.slot_position,
      ability_id: a.ability_id,
      ability_name: a.ability_name,
    }));

    await invoke("set_build_preset_abilities", {
      presetId,
      bar,
      abilities: input,
    });

    // Reload to get server-assigned IDs
    const abilities = await invoke<BuildPresetAbility[]>(
      "get_build_preset_abilities",
      {
        presetId,
      },
    );
    if (
      !isCurrent(generationAtStart, presetId) ||
      !isSelectCurrent(selectSeqAtStart, presetId)
    )
      return;
    presetAbilities.value = abilities;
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
    const presetId = activePreset.value?.id;
    const slotId = selectedSlot.value;
    const stillCurrent = () =>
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
    } finally {
      // Only the last in-flight load may clear the global flag.
      cpRecipeLoads--;
      if (cpRecipeLoads === 0) loadingCpRecipes.value = false;
    }
  }

  async function addCpRecipe(recipe: CpRecipeOption) {
    if (!activePreset.value || !selectedSlot.value) return;

    slotCpRecipes.value.push({
      id: 0, // placeholder, server assigns
      preset_id: activePreset.value.id,
      equip_slot: selectedSlot.value,
      recipe_id: recipe.recipe_id,
      recipe_name: recipe.recipe_name,
      cp_cost: recipe.cp_cost,
      effect_type: recipe.effect_type,
      effect_key: recipe.effect_key,
      sort_order: selectedSlotCpRecipes.value.length,
    });
    await saveCpRecipes();
  }

  async function removeCpRecipe(recipe: BuildPresetCpRecipe) {
    slotCpRecipes.value = slotCpRecipes.value.filter((r) => r !== recipe);
    await saveCpRecipes();
  }

  async function saveCpRecipes() {
    if (!activePreset.value || !selectedSlot.value || !writable()) return;
    const generationAtStart = generation;
    const selectSeqAtStart = selectSeq;
    const presetId = activePreset.value.id;
    const slotRecipes = slotCpRecipes.value
      .filter((r) => r.equip_slot === selectedSlot.value)
      .map((r, i) => ({
        equip_slot: r.equip_slot,
        recipe_id: r.recipe_id,
        recipe_name: r.recipe_name,
        cp_cost: r.cp_cost,
        effect_type: r.effect_type,
        effect_key: r.effect_key,
        sort_order: i,
      }));

    await invoke("set_build_preset_cp_recipes", {
      presetId,
      equipSlot: selectedSlot.value,
      recipes: slotRecipes,
    });

    // Reload to get server-assigned IDs
    const recipes = await invoke<BuildPresetCpRecipe[]>(
      "get_build_preset_cp_recipes",
      {
        presetId,
      },
    );
    if (
      !isCurrent(generationAtStart, presetId) ||
      !isSelectCurrent(selectSeqAtStart, presetId)
    )
      return;
    slotCpRecipes.value = recipes;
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
    presetLoadError,
    sidebarSlotCount,
    pendingGearPrompt,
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
    loadPresets,
    clearForCharacter,
    createPreset,
    clonePreset,
    exportPreset,
    importPreset,
    selectPreset,
    retryPresetLoad,
    updatePreset,
    deletePreset,
    selectSlot,
    loadSlotPowers,
    addMod,
    removeMod,
    addCatalogModToSlot,
    changeModTier,
    saveMods,
    onBuildParamsChanged,
    getSlotItem,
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
