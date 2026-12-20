/**
 * Pure intent builders for the build planner's single aggregate write.
 *
 * Every user action derives the complete desired state of a preset from the
 * current backend projection; no function here mutates its input or talks to
 * the IPC layer. The store sends the result to `save_preset_full` once and only
 * assigns children from the returned aggregate.
 */
import type {
  BuildPreset,
  BuildPresetAbility,
  BuildPresetAbilityInput,
  BuildPresetCpRecipe,
  BuildPresetCpRecipeInput,
  BuildPresetMod,
  BuildPresetModInput,
  BuildPresetSlotItem,
  EquippedCandidate,
  EquippedGearMod,
  EquippedSelection,
  RememberedGearChoice,
  SavePresetFullInput,
  SaveSlotItemInput,
  SlotTsysPower,
  TsysTierSummary,
} from "../types/buildPlanner.ts";
import {
  AUGMENT_CP_COST,
  EQUIPMENT_SLOTS,
  MAX_MODS_PER_SKILL,
  RARITY_DEFS,
  computeSlotConstraints,
  getSlotCraftingPoints,
  getSlotModCapacity,
  getSlotRecipeCpUsed,
  isGenericModSkill,
  powerFitsSlot,
} from "../types/buildPlanner.ts";

/** The backend projection an action starts from. */
export interface PresetAggregate {
  preset: BuildPreset;
  mods: BuildPresetMod[];
  slot_items: BuildPresetSlotItem[];
  abilities: BuildPresetAbility[];
  cp_recipes: BuildPresetCpRecipe[];
}

/** Outcome of one serialized aggregate write attempt. */
export type WriteOutcome =
  | { status: "committed" }
  /** The backend write landed, but a preset/character switch discarded the
   * response before it could be applied to the active projection. */
  | { status: "landed-discarded" }
  | { status: "failed"; message: string }
  | { status: "discarded"; reason: "superseded" | "reloading" };

/** Store-level record of the most recent write failure for the active build,
 * or a preset-list refresh failure (`presetId: null`) for the active character. */
export interface WriteErrorState {
  message: string;
  presetId: number | null;
  characterId: string;
  seq: number;
}

export interface WriteOutcomeContext {
  outcome: WriteOutcome;
  presetId: number | null;
  characterId: string;
  seq: number;
  activePresetId: number | null;
  activeCharacterId: string;
}

export function describeWriteError(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  return String(error);
}

/** True only when a serialized write landed and updated the active projection. */
export function isCommittedOutcome(outcome: WriteOutcome): boolean {
  return outcome.status === "committed";
}

/** Stale-identity failures become non-error supersessions, not banners. */
export function supersedeFailedOutcome(outcome: WriteOutcome): WriteOutcome {
  return outcome.status === "failed"
    ? { status: "discarded", reason: "superseded" }
    : outcome;
}

/** Apply the identity guard: mismatched preset/generation/character suppresses
 * failure recording and turns a failed write into a non-error supersession. */
export function resolveIdentityOutcome(
  outcome: WriteOutcome,
  identityMatches: boolean,
): WriteOutcome {
  return identityMatches ? outcome : supersedeFailedOutcome(outcome);
}

export function blockedWriteDetail(
  presetLoadError: boolean,
  loadingFull: boolean,
): string {
  if (presetLoadError) return "the build failed to load — retry the load";
  if (loadingFull) return "the build is still loading — try again";
  return "the build is not editable right now";
}

export interface EquippedGearApplyOutcome {
  applied: number;
  /** Remember-step failure detail when the slots applied but were not remembered. */
  rememberError: string | null;
  /** The write landed for its captured preset, but a switch discarded the UI response. */
  supersededAfterCommit: boolean;
}

/** Pure seam for the live-apply result: keep applied count separate from remember errors. */
export function equippedGearApplyOutcome(
  applied: number,
  rememberError: unknown = null,
  supersededAfterCommit = false,
): EquippedGearApplyOutcome {
  return {
    applied,
    rememberError:
      rememberError === null ? null : describeWriteError(rememberError),
    supersededAfterCommit,
  };
}

/** Compare strings by Unicode code point, matching Rust `String::sort`
 * (UTF-8 byte order); JS `Array.sort()` defaults to UTF-16 code units, which
 * orders astral characters before BMP characters above U+DFFF. */
function compareCodePoints(a: string, b: string): number {
  let aIndex = 0;
  let bIndex = 0;
  while (aIndex < a.length && bIndex < b.length) {
    const aCode = a.codePointAt(aIndex)!;
    const bCode = b.codePointAt(bIndex)!;
    if (aCode !== bCode) return aCode < bCode ? -1 : 1;
    aIndex += aCode > 0xffff ? 2 : 1;
    bIndex += bCode > 0xffff ? 2 : 1;
  }
  if (aIndex < a.length) return 1;
  if (bIndex < b.length) return -1;
  return 0;
}

/** Stable identity for an owned gear copy, mirroring backend `gear_fingerprint`:
 * item id + name + rarity + sorted mod signature (Unicode code-point order). */
export function gearFingerprint(item: EquippedCandidate): string {
  const mods = item.mods
    .map(
      (m) =>
        `${m.power_name}:${m.tier === null || m.tier === undefined ? "" : String(m.tier)}:${m.is_augment ? 1 : 0}`,
    )
    .sort(compareCodePoints);
  return `${item.item_id}|${item.item_name ?? ""}|${item.slot_rarity}|${mods.join(",")}`;
}

/** Format the combat skills a candidate's regular mods belong to, e.g.
 *  `Lycanthropy/Unarmed` (dominant skill first, ties in mod order). Augments
 *  are excluded; generic skills only show when no combat skill exists. */
export function candidateSkillPairLabel(
  mods: readonly EquippedGearMod[],
  skillFor: (mod: EquippedGearMod) => string | null | undefined,
): string {
  const combatCounts = new Map<string, number>();
  const combatOrder: string[] = [];
  const genericSkills: string[] = [];
  const seenGeneric = new Set<string>();
  for (const mod of mods) {
    if (mod.is_augment) continue;
    const skill = skillFor(mod)?.trim();
    if (!skill || skill.toLowerCase() === "unknown") continue;
    if (isGenericModSkill(skill)) {
      if (!seenGeneric.has(skill)) {
        seenGeneric.add(skill);
        genericSkills.push(skill);
      }
      continue;
    }
    if (!combatCounts.has(skill)) combatOrder.push(skill);
    combatCounts.set(skill, (combatCounts.get(skill) ?? 0) + 1);
  }
  if (combatCounts.size > 0) {
    return combatOrder
      .slice()
      .sort(
        (a, b) =>
          (combatCounts.get(b) ?? 0) - (combatCounts.get(a) ?? 0) ||
          combatOrder.indexOf(a) - combatOrder.indexOf(b),
      )
      .join("/");
  }
  return genericSkills.join("/");
}

/** Apply the picker's user-chosen augment by mod index: flips only that row's
 * `is_augment` flag (preserving other rows, including same-power regular +
 * augment pairs) and clears ambiguity/uncertainty once the user confirmed it.
 * Leaves the candidate untouched when the index is absent or out of range. */
export function withAugmentChoice(
  item: EquippedCandidate,
  augmentIndex: number | undefined,
): EquippedCandidate {
  if (
    augmentIndex === undefined ||
    !Number.isInteger(augmentIndex) ||
    augmentIndex < 0 ||
    augmentIndex >= item.mods.length
  ) {
    return item;
  }
  return {
    ...item,
    mods: item.mods.map((mod, index) => ({
      ...mod,
      is_augment: index === augmentIndex,
    })),
    augment_uncertain: false,
    augment_ambiguous: false,
  };
}

/** Picker preselection: match a remembered fingerprint to exactly one candidate.
 * Returns -1 when no usable remembered match exists. */
export function rememberedCandidateIndex(
  candidates: readonly EquippedCandidate[],
  remembered: RememberedGearChoice | undefined,
): number {
  if (!remembered) return -1;
  const matches = candidates.filter(
    (c) => gearFingerprint(c) === remembered.fingerprint,
  );
  return matches.length === 1 ? candidates.indexOf(matches[0]) : -1;
}

/** Whether a slot-items observation should latch the synthetic apply-failed
 * skip. The watcher must re-evaluate on `loadingFull` transitions too: an edit
 * applied by a write that lands during a same-preset reload changes `slotItems`
 * while `loadingFull` is true, and only the post-load completion can latch it. */
export function shouldLatchSyntheticSkip(state: {
  signature: string;
  noticeSignature: string;
  activePresetId: number | null;
  noticePresetId: number | null;
  loadingFull: boolean;
  presetLoadError: boolean;
}): boolean {
  if (state.noticePresetId === null) return false;
  if (state.activePresetId !== state.noticePresetId) return false;
  if (state.loadingFull || state.presetLoadError) return false;
  return state.signature !== state.noticeSignature;
}

/** Outstanding remembered-gear skips for a build: a concrete slot skip clears
 * once the slot has an item; the synthetic apply-failed skip (`slotId: ""`)
 * clears once the build's slot items were edited after the notice was shown. */
export function outstandingRememberedSkips<T extends { slotId: string }>(
  skipped: readonly T[],
  slotItems: readonly { equip_slot: string; item_id: number }[],
  syntheticSatisfied: boolean,
): T[] {
  return skipped.filter((s) => {
    if (s.slotId === "") return !syntheticSatisfied;
    return !slotItems.some(
      (si) => si.equip_slot === s.slotId && si.item_id !== 0,
    );
  });
}

/** A successful picker confirm may clear a notice only when that notice still
 * belongs to the build the confirm captured and that build is still active. */
export function noticeBelongsToConfirmedBuild(
  currentNoticePresetId: number | null,
  noticePresetAtStart: number | null,
  confirmedPresetId: number | undefined,
  activePresetId: number | null,
): boolean {
  return (
    currentNoticePresetId !== null &&
    currentNoticePresetId === noticePresetAtStart &&
    confirmedPresetId !== undefined &&
    currentNoticePresetId === confirmedPresetId &&
    activePresetId === confirmedPresetId
  );
}

/** Whether two frontend-visible planner character ids denote the same
 * character identity. Exact ids match; the deterministic `Name@Unknown` (or
 * blank-server) fallback matches that name's resolved real server while the
 * backend canonicalization is in flight. Different real servers with the same
 * name stay distinct. Never constructs or rewrites an id. */
export function characterIdentityMatches(
  left: string | null | undefined,
  right: string | null | undefined,
): boolean {
  if (!left || !right) return left === right;
  if (left === right) return true;
  const split = (id: string) => {
    const at = id.lastIndexOf("@");
    if (at < 0) return { name: id, server: "", fallback: true };
    const server = id.slice(at + 1).trim();
    return {
      name: id.slice(0, at),
      server,
      fallback: !server || server.toLowerCase() === "unknown",
    };
  };
  const a = split(left);
  const b = split(right);
  if (a.name !== b.name) return false;
  if (a.fallback || b.fallback) return true;
  return a.server === b.server;
}

export function writeFailureMessage(action: string, detail?: string): string {
  const text = detail?.trim();
  return text ? `Could not ${action}: ${text}` : `Could not ${action}.`;
}

/** Human-readable message for a runtime intent rejection reason code. */
export function intentRejectionMessage(
  action: string,
  reason?: string,
): string {
  switch (reason) {
    case "duplicate":
      return writeFailureMessage(action, "it is already applied there");
    case "full":
      return writeFailureMessage(action, "that slot is full");
    case "no-room":
      return writeFailureMessage(
        action,
        "there is no room for that skill or type at this rarity",
      );
    case "not-eligible":
      return writeFailureMessage(
        action,
        "that mod is not eligible for that slot",
      );
    default:
      return writeFailureMessage(
        action,
        reason ?? "the change is not allowed in the current build state",
      );
  }
}

/**
 * Coalescing rule for the store write-error surface: a current-preset failure
 * replaces older errors, a successful current-preset write clears older
 * errors, and stale/superseded/discarded outcomes never overwrite or clear a
 * newer message (preset/character switches clear the record separately).
 */
export function nextWriteError(
  current: WriteErrorState | null,
  context: WriteOutcomeContext,
): WriteErrorState | null {
  if (
    (context.presetId !== null &&
      context.presetId !== context.activePresetId) ||
    context.characterId !== context.activeCharacterId
  )
    return current;
  if (
    context.outcome.status === "discarded" ||
    context.outcome.status === "landed-discarded"
  )
    return current;
  if (current && current.seq > context.seq) return current;
  if (context.outcome.status === "failed") {
    return {
      message: context.outcome.message,
      presetId: context.presetId,
      characterId: context.characterId,
      seq: context.seq,
    };
  }
  return null;
}

/** Preset selection clears a build write failure from the previous view, but
 * preserves a character-scoped preset-list refresh failure (`presetId: null`).
 * A list failure survives selection and clears on a successful list refresh,
 * a newer successful write, character switch, dismiss, or active-preset delete
 * reset. */
export function nextWriteErrorAfterSelection(
  current: WriteErrorState | null,
): WriteErrorState | null {
  return current?.presetId === null ? current : null;
}

/** True when the shared writeError banner holds exactly the failure this call
 * recorded. A non-recording failure, a preserved banner, or a newer unrelated
 * failure (different sequence) leaves inline feedback to the call itself. */
export function writeErrorOwnsCall(
  recordedErrorSeq: number | null,
  writeError: WriteErrorState | null,
): boolean {
  return (
    recordedErrorSeq !== null &&
    writeError !== null &&
    writeError.seq === recordedErrorSeq
  );
}

export interface FullIntentOverrides {
  preset?: Partial<
    Pick<
      BuildPreset,
      | "name"
      | "skill_primary"
      | "skill_secondary"
      | "target_level"
      | "target_rarity"
      | "notes"
    >
  >;
  mods?: BuildPresetModInput[];
  slot_items?: SaveSlotItemInput[];
  abilities?: BuildPresetAbilityInput[];
  cp_recipes?: BuildPresetCpRecipeInput[];
}

export const modInput = (m: BuildPresetMod): BuildPresetModInput => ({
  equip_slot: m.equip_slot,
  power_name: m.power_name,
  tier: m.tier,
  is_augment: m.is_augment,
  sort_order: m.sort_order,
});

export const slotItemInput = (s: BuildPresetSlotItem): SaveSlotItemInput => ({
  equip_slot: s.equip_slot,
  item_id: s.item_id,
  item_name: s.item_name,
  slot_level: s.slot_level,
  slot_rarity: s.slot_rarity,
  is_crafted: s.is_crafted,
  is_masterwork: s.is_masterwork,
  slot_skill_primary: s.slot_skill_primary,
  slot_skill_secondary: s.slot_skill_secondary,
});

export const abilityInput = (
  a: BuildPresetAbility,
): BuildPresetAbilityInput => ({
  bar: a.bar,
  slot_position: a.slot_position,
  ability_id: a.ability_id,
  ability_name: a.ability_name,
});

export const cpRecipeInput = (
  r: BuildPresetCpRecipe,
): BuildPresetCpRecipeInput => ({
  equip_slot: r.equip_slot,
  recipe_id: r.recipe_id,
  recipe_name: r.recipe_name,
  cp_cost: r.cp_cost,
  effect_type: r.effect_type,
  effect_key: r.effect_key,
  sort_order: r.sort_order,
});

/** Assemble the one payload sent to `save_preset_full`. */
export function fullIntent(
  state: PresetAggregate,
  characterId: string,
  overrides: FullIntentOverrides = {},
): SavePresetFullInput {
  const p = { ...state.preset, ...overrides.preset };
  return {
    character_id: characterId,
    name: p.name,
    skill_primary: p.skill_primary,
    skill_secondary: p.skill_secondary,
    target_level: p.target_level,
    target_rarity: p.target_rarity,
    notes: p.notes,
    mods: overrides.mods ?? state.mods.map(modInput),
    slot_items: overrides.slot_items ?? state.slot_items.map(slotItemInput),
    abilities: overrides.abilities ?? state.abilities.map(abilityInput),
    cp_recipes: overrides.cp_recipes ?? state.cp_recipes.map(cpRecipeInput),
  };
}

export type PowerSkillLookup = (powerName: string) => string | null | undefined;

export type PresetValidationSeverity = "reject" | "warn";

export interface PresetValidationIssue {
  severity: PresetValidationSeverity;
  code: string;
  message: string;
  slot?: string;
  subject?: string;
  amount?: number;
}

export type PowerSlotsLookup = (
  powerName: string,
) => readonly string[] | null | undefined;

export interface PresetValidationContext {
  skillForPower?: PowerSkillLookup;
  slotsForPower?: PowerSlotsLookup;
  powers?: SlotTsysPower[];
}

const PLANNER_SLOT_IDS = new Set(EQUIPMENT_SLOTS.map((s) => s.id));
const RARITY_IDS = new Set(RARITY_DEFS.map((r) => r.id));

function resolveSkillForValidation(
  powerName: string,
  context: PresetValidationContext,
): string | null | undefined {
  if (context.skillForPower) {
    const resolved = context.skillForPower(powerName);
    if (resolved !== undefined) return resolved;
  }
  if (context.powers) {
    const power = context.powers.find(
      (p) => (p.internal_name ?? p.key) === powerName,
    );
    if (power) return power.skill;
  }
  return undefined;
}

function resolveSlotsForValidation(
  powerName: string,
  context: PresetValidationContext,
): readonly string[] | undefined {
  if (context.slotsForPower) {
    const resolved = context.slotsForPower(powerName);
    if (resolved !== undefined) return resolved ?? undefined;
  }
  if (context.powers) {
    const power = context.powers.find(
      (p) => (p.internal_name ?? p.key) === powerName,
    );
    if (power) return power.slots;
  }
  return undefined;
}

function resolveSkillForConstraint(
  powerName: string,
  powers: SlotTsysPower[],
  lookup?: PowerSkillLookup,
): string | null {
  if (lookup) {
    const resolved = lookup(powerName);
    if (resolved !== undefined) return resolved;
  }
  const power = powers.find((p) => (p.internal_name ?? p.key) === powerName);
  return power ? power.skill : null;
}

function slotSkillUsage(
  regular: BuildPresetMod[],
  powers: SlotTsysPower[],
  lookup?: PowerSkillLookup,
): { skillCounts: Map<string, number>; genericCount: number } {
  const skillCounts = new Map<string, number>();
  let genericCount = 0;
  for (const mod of regular) {
    const skill = resolveSkillForConstraint(mod.power_name, powers, lookup);
    if (isGenericModSkill(skill)) genericCount++;
    else skillCounts.set(skill!, (skillCounts.get(skill!) ?? 0) + 1);
  }
  return { skillCounts, genericCount };
}

function skillAllowedByConstraints(
  skill: string | null | undefined,
  rarity: string,
  skillCounts: Map<string, number>,
  genericCount: number,
  slotId?: string,
): boolean {
  const constraints = computeSlotConstraints(
    rarity,
    skillCounts,
    genericCount,
    slotId,
  );
  if (isGenericModSkill(skill)) return constraints.canAddGeneric;
  if (skillCounts.has(skill!)) return constraints.growableSkills.has(skill!);
  return constraints.canAddNewSkill;
}

function slotCpBudget(state: PresetAggregate, slotId: string): number {
  return getSlotCraftingPoints(
    state.slot_items.find((s) => s.equip_slot === slotId),
  );
}

function slotCpUsed(
  state: PresetAggregate,
  slotId: string,
  mods: BuildPresetMod[] = state.mods,
  recipes: BuildPresetCpRecipe[] = state.cp_recipes,
): number {
  const used = getSlotRecipeCpUsed(recipes, slotId);
  return (
    used +
    (mods.some((m) => m.equip_slot === slotId && m.is_augment)
      ? AUGMENT_CP_COST
      : 0)
  );
}

/**
 * Pick the default TSys tier for a slot level, mirroring the backend
 * `select_default_tier_key`: highest `min_level` at or below the target
 * (tie-break by tier id, descending), else the lowest tier.
 */
export function defaultTierIdForLevel(
  tiers: TsysTierSummary[],
  targetLevel: number,
): string | null {
  if (tiers.length === 0) return null;
  const atOrBelow = tiers
    .filter((t) => t.min_level <= targetLevel)
    .sort(
      (a, b) =>
        b.min_level - a.min_level ||
        (a.tier_id < b.tier_id ? 1 : a.tier_id > b.tier_id ? -1 : 0),
    );
  if (atOrBelow.length > 0) return atOrBelow[0].tier_id;
  const lowest = [...tiers].sort(
    (a, b) =>
      a.min_level - b.min_level ||
      (a.tier_id < b.tier_id ? -1 : a.tier_id > b.tier_id ? 1 : 0),
  );
  return lowest[0]?.tier_id ?? null;
}

/**
 * Aggregate mirror of the backend write-boundary validator. Rejects provably
 * invalid writes and warns on game-legit/legacy oddities (over-capacity
 * shapes, unresolved legacy powers, non-Waist Belt mods beyond legacy
 * tolerance).
 */
export function validatePresetInput(
  input: SavePresetFullInput,
  context: PresetValidationContext = {},
): PresetValidationIssue[] {
  const issues: PresetValidationIssue[] = [];
  const reject = (
    code: string,
    message: string,
    extra: Partial<PresetValidationIssue> = {},
  ) => {
    issues.push({ ...extra, severity: "reject", code, message });
  };
  const warn = (
    code: string,
    message: string,
    extra: Partial<PresetValidationIssue> = {},
  ) => {
    issues.push({ ...extra, severity: "warn", code, message });
  };

  if (!RARITY_IDS.has(input.target_rarity)) {
    reject("unknown-rarity", `unknown target rarity '${input.target_rarity}'`, {
      subject: input.target_rarity,
    });
  }

  const slotItemsBySlot = new Map<string, SaveSlotItemInput>();
  const slotItemCounts = new Map<string, number>();
  for (const item of input.slot_items) {
    const slotDef = EQUIPMENT_SLOTS.find((s) => s.id === item.equip_slot);
    if (!slotDef) {
      reject("unknown-slot", `unknown equipment slot '${item.equip_slot}'`, {
        slot: item.equip_slot,
      });
      continue;
    }
    slotItemCounts.set(
      item.equip_slot,
      (slotItemCounts.get(item.equip_slot) ?? 0) + 1,
    );
    // First row wins, mirroring the backend validator's `or_insert`. Legacy
    // tolerated duplicate rows can differ in crafted/rarity fields.
    if (!slotItemsBySlot.has(item.equip_slot)) {
      slotItemsBySlot.set(item.equip_slot, item);
    }
    if (!RARITY_IDS.has(item.slot_rarity)) {
      reject(
        "unknown-rarity",
        `unknown rarity '${item.slot_rarity}' for slot ${item.equip_slot}`,
        { slot: item.equip_slot, subject: item.slot_rarity },
      );
    } else if (slotDef.maxRarityIndex != null) {
      const index = RARITY_DEFS.findIndex((r) => r.id === item.slot_rarity);
      if (index > slotDef.maxRarityIndex) {
        warn(
          "slot-rarity-capped",
          `slot ${item.equip_slot} rarity '${item.slot_rarity}' exceeds the planner cap`,
          { slot: item.equip_slot, subject: item.slot_rarity },
        );
      }
    }
  }
  for (const [slot, count] of slotItemCounts) {
    if (count > 1) {
      reject(
        "duplicate-slot-item",
        `duplicate slot item row for slot ${slot} (${count} rows)`,
        { slot, subject: slot, amount: count },
      );
    }
  }

  const modGroupCounts = new Map<
    string,
    { slot: string; power: string; isAugment: boolean; count: number }
  >();
  const slotMods = new Map<string, BuildPresetModInput[]>();
  const unknownSkillWarned = new Set<string>();

  for (const mod of input.mods) {
    const slotDef = EQUIPMENT_SLOTS.find((s) => s.id === mod.equip_slot);
    if (!slotDef) {
      reject(
        "unknown-slot",
        `unknown equipment slot '${mod.equip_slot}' on mod ${mod.power_name}`,
        { slot: mod.equip_slot },
      );
      continue;
    }
    if (slotDef.noMods) {
      reject(
        "no-mods-slot",
        `slot ${mod.equip_slot} is fixed-effect and takes no mods`,
        { slot: mod.equip_slot, subject: mod.power_name },
      );
      continue;
    }
    const key = `${mod.equip_slot}\u0000${mod.power_name}\u0000${mod.is_augment ? 1 : 0}`;
    const group = modGroupCounts.get(key);
    if (group) group.count++;
    else
      modGroupCounts.set(key, {
        slot: mod.equip_slot,
        power: mod.power_name,
        isAugment: mod.is_augment,
        count: 1,
      });
    const rows = slotMods.get(mod.equip_slot);
    if (rows) rows.push(mod);
    else slotMods.set(mod.equip_slot, [mod]);
  }

  for (const group of modGroupCounts.values()) {
    if (group.count > 1) {
      reject(
        "duplicate-mod",
        `duplicate ${group.isAugment ? "augment" : "mod"} '${group.power}' in slot ${group.slot} (${group.count} rows)`,
        {
          slot: group.slot,
          subject: `${group.power}:${group.isAugment ? 1 : 0}`,
          amount: group.count,
        },
      );
    }
  }

  for (const [slot, rows] of slotMods) {
    const slotDef = EQUIPMENT_SLOTS.find((s) => s.id === slot)!;
    const item = slotItemsBySlot.get(slot);
    const rarity =
      item?.slot_rarity ??
      slotDef.defaultRarity ??
      input.target_rarity ??
      "Epic";

    const augmentCount = rows.filter((m) => m.is_augment).length;
    if (augmentCount > 1) {
      reject(
        "multiple-augments",
        `slot ${slot} has ${augmentCount} augments (max 1)`,
        { slot, amount: augmentCount },
      );
    }
    if (slot === "Belt" && augmentCount > 0) {
      reject("augment-on-belt", "belts cannot carry an augment", { slot });
    }

    const byPower = new Map<string, { regular: boolean; augment: boolean }>();
    for (const mod of rows) {
      const entry = byPower.get(mod.power_name) ?? {
        regular: false,
        augment: false,
      };
      if (mod.is_augment) entry.augment = true;
      else entry.regular = true;
      byPower.set(mod.power_name, entry);
    }
    for (const [power, flags] of byPower) {
      if (flags.regular && flags.augment) {
        warn(
          "same-power-augment",
          `slot ${slot} has '${power}' as both a regular mod and an augment`,
          { slot, subject: power },
        );
      }
    }

    const regular = rows.filter((m) => !m.is_augment);
    if (RARITY_DEFS.some((r) => r.id === rarity)) {
      const totalMods = getSlotModCapacity(slot, rarity);
      if (regular.length > totalMods) {
        warn(
          "mod-capacity-exceeded",
          `slot ${slot} has ${regular.length} regular mods for ${rarity} (capacity ${totalMods})`,
          { slot, amount: regular.length },
        );
      }
    }

    const skillCounts = new Map<string, number>();
    for (const mod of regular) {
      if (slot === "Belt") {
        const slots = resolveSlotsForValidation(mod.power_name, context);
        if (slots !== undefined && !powerFitsSlot("Belt", slots)) {
          reject(
            "belt-non-waist-mod",
            `belt cannot carry non-Waist mod '${mod.power_name}'`,
            { slot, subject: mod.power_name },
          );
        }
      }
      const skill = resolveSkillForValidation(mod.power_name, context);
      if (skill === undefined) {
        const warnKey = `${slot}\u0000${mod.power_name}`;
        if (!unknownSkillWarned.has(warnKey)) {
          unknownSkillWarned.add(warnKey);
          warn(
            "unknown-power-skill",
            `slot ${slot} mod '${mod.power_name}' is not in the CDN power catalog`,
            { slot, subject: mod.power_name },
          );
        }
        continue;
      }
      if (isGenericModSkill(skill)) continue;
      skillCounts.set(skill!, (skillCounts.get(skill!) ?? 0) + 1);
    }
    if (skillCounts.size > 2) {
      reject(
        "too-many-skills",
        `slot ${slot} has mods from ${skillCounts.size} combat skills (max 2)`,
        { slot, amount: skillCounts.size },
      );
    }
    for (const [skill, count] of skillCounts) {
      if (count > MAX_MODS_PER_SKILL) {
        reject(
          "skill-cap-exceeded",
          `slot ${slot} has ${count} '${skill}' mods (max ${MAX_MODS_PER_SKILL})`,
          { slot, subject: skill, amount: count },
        );
      }
    }

    if (context.powers) {
      for (const mod of rows) {
        if (mod.tier == null) continue;
        const power = context.powers.find(
          (p) => (p.internal_name ?? p.key) === mod.power_name,
        );
        if (
          power &&
          power.available_tiers.length > 0 &&
          !power.available_tiers.some((t) => t.tier_id === `id_${mod.tier}`)
        ) {
          warn(
            "unknown-tier",
            `slot ${slot} mod '${mod.power_name}' references unknown tier ${mod.tier}`,
            { slot, subject: `${mod.power_name}:${mod.tier}` },
          );
        }
      }
    }
  }

  const cpGroupCounts = new Map<
    string,
    { slot: string; recipeId: number; sortOrder: number; count: number }
  >();
  const cpUsedBySlot = new Map<string, number>();
  const infusionsBySlot = new Map<string, number>();
  for (const recipe of input.cp_recipes) {
    if (!PLANNER_SLOT_IDS.has(recipe.equip_slot)) {
      reject(
        "unknown-slot",
        `unknown equipment slot '${recipe.equip_slot}' on CP recipe`,
        { slot: recipe.equip_slot },
      );
      continue;
    }
    if (recipe.equip_slot === "Belt") {
      reject(
        "cp-recipe-on-belt",
        `belt cannot carry CP recipe ${recipe.recipe_id}`,
        {
          slot: recipe.equip_slot,
          subject: `${recipe.recipe_id}:${recipe.sort_order}`,
        },
      );
      continue;
    }
    if (recipe.cp_cost < 0) {
      reject(
        "negative-cp-cost",
        `CP recipe ${recipe.recipe_id} on slot ${recipe.equip_slot} has negative cost ${recipe.cp_cost}`,
        {
          slot: recipe.equip_slot,
          subject: `${recipe.recipe_id}:${recipe.sort_order}`,
          amount: -recipe.cp_cost,
        },
      );
    }
    const key = `${recipe.equip_slot}\u0000${recipe.recipe_id}\u0000${recipe.sort_order}`;
    const group = cpGroupCounts.get(key);
    if (group) group.count++;
    else
      cpGroupCounts.set(key, {
        slot: recipe.equip_slot,
        recipeId: recipe.recipe_id,
        sortOrder: recipe.sort_order,
        count: 1,
      });
    if (recipe.cp_cost > 0) {
      cpUsedBySlot.set(
        recipe.equip_slot,
        (cpUsedBySlot.get(recipe.equip_slot) ?? 0) + recipe.cp_cost,
      );
    }
    if (recipe.effect_type === "shamanic_infusion") {
      infusionsBySlot.set(
        recipe.equip_slot,
        (infusionsBySlot.get(recipe.equip_slot) ?? 0) + 1,
      );
    }
  }
  for (const group of cpGroupCounts.values()) {
    if (group.count > 1) {
      reject(
        "duplicate-cp-recipe",
        `duplicate CP recipe ${group.recipeId} at sort order ${group.sortOrder} in slot ${group.slot} (${group.count} rows)`,
        {
          slot: group.slot,
          subject: `${group.recipeId}:${group.sortOrder}`,
          amount: group.count,
        },
      );
    }
  }
  for (const [slot, count] of infusionsBySlot) {
    if (count > 1) {
      reject(
        "multiple-infusions",
        `slot ${slot} has ${count} shamanic infusions (max 1)`,
        { slot, subject: "shamanic_infusion", amount: count },
      );
    }
  }

  const slotsWithAugment = new Set<string>();
  for (const mod of input.mods) {
    if (mod.is_augment && PLANNER_SLOT_IDS.has(mod.equip_slot))
      slotsWithAugment.add(mod.equip_slot);
  }
  const slotsToBudget = new Set([...cpUsedBySlot.keys(), ...slotsWithAugment]);
  for (const slot of slotsToBudget) {
    const used =
      (cpUsedBySlot.get(slot) ?? 0) +
      (slotsWithAugment.has(slot) ? AUGMENT_CP_COST : 0);
    const budget = getSlotCraftingPoints(slotItemsBySlot.get(slot));
    if (used > budget) {
      reject(
        "cp-over-budget",
        `slot ${slot} uses ${used} CP over its ${budget} CP budget`,
        { slot, amount: used - budget },
      );
    }
  }

  const abilityGroups = new Map<string, number>();
  const abilityPositions = new Map<string, number>();
  const abilityIds = new Map<string, number>();
  for (const ability of input.abilities) {
    if (!["primary", "secondary", "sidebar"].includes(ability.bar)) {
      reject("unknown-bar", `unknown ability bar '${ability.bar}'`, {
        subject: ability.bar,
      });
      continue;
    }
    const maxPosition = ability.bar === "sidebar" ? 12 : 6;
    const exactKey = `${ability.bar}\u0000${ability.slot_position}\u0000${ability.ability_id}`;
    if (ability.slot_position < 0 || ability.slot_position >= maxPosition) {
      reject(
        "ability-slot-range",
        `ability ${ability.ability_id} position ${ability.slot_position} is out of range on bar '${ability.bar}'`,
        { subject: exactKey },
      );
    }
    abilityGroups.set(exactKey, (abilityGroups.get(exactKey) ?? 0) + 1);
    const posKey = `${ability.bar}\u0000${ability.slot_position}`;
    abilityPositions.set(posKey, (abilityPositions.get(posKey) ?? 0) + 1);
    const idKey = `${ability.bar}\u0000${ability.ability_id}`;
    abilityIds.set(idKey, (abilityIds.get(idKey) ?? 0) + 1);
  }
  for (const [key, count] of abilityGroups) {
    if (count > 1) {
      const [bar, pos, id] = key.split("\u0000");
      reject(
        "duplicate-ability",
        `duplicate ability ${id} at position ${pos} on bar '${bar}' (${count} rows)`,
        { subject: key, amount: count },
      );
    }
  }
  for (const [key, count] of abilityPositions) {
    if (count > 1) {
      const [bar, pos] = key.split("\u0000");
      reject(
        "duplicate-ability-slot",
        `bar '${bar}' position ${pos} has ${count} abilities`,
        { subject: key, amount: count },
      );
    }
  }
  for (const [key, count] of abilityIds) {
    if (count > 1) {
      const [bar, id] = key.split("\u0000");
      reject(
        "duplicate-ability-id",
        `ability ${id} appears ${count} times on bar '${bar}'`,
        { subject: key, amount: count },
      );
    }
  }

  return issues;
}

function consumePreexisting(
  current: PresetValidationIssue,
  remaining: PresetValidationIssue[],
): boolean {
  const matchesIdentity = (prior: PresetValidationIssue) =>
    prior.severity === "reject" &&
    prior.code === current.code &&
    prior.slot === current.slot &&
    prior.subject === current.subject;

  if (current.amount === undefined) {
    const index = remaining.findIndex(
      (prior) => matchesIdentity(prior) && prior.amount === undefined,
    );
    if (index < 0) return false;
    remaining.splice(index, 1);
    return true;
  }

  let bestIndex = -1;
  let bestAmount = Infinity;
  for (let index = 0; index < remaining.length; index++) {
    const prior = remaining[index];
    if (!matchesIdentity(prior)) continue;
    if (prior.amount === undefined || prior.amount < current.amount) continue;
    if (prior.amount < bestAmount) {
      bestAmount = prior.amount;
      bestIndex = index;
    }
  }
  if (bestIndex < 0) return false;
  remaining.splice(bestIndex, 1);
  return true;
}

/** Reject-level issues in `current` not already present (or worsening) in `previous`. */
export function newValidationErrors(
  previous: PresetValidationIssue[],
  current: PresetValidationIssue[],
): PresetValidationIssue[] {
  const remaining = previous.filter((issue) => issue.severity === "reject");
  const errors: PresetValidationIssue[] = [];
  for (const issue of current) {
    if (issue.severity !== "reject") continue;
    if (!consumePreexisting(issue, remaining)) errors.push(issue);
  }
  return errors;
}

function nextOrder(mods: BuildPresetMod[], slotId: string): number {
  return (
    Math.max(
      0,
      ...mods.filter((m) => m.equip_slot === slotId).map((m) => m.sort_order),
    ) + 1
  );
}

/**
 * Add a mod to one slot; `null` means the run-time rules rejected it (no
 * write is attempted). All checks re-derive from `state` at execution time
 * (the store queues writes, so entry-time gates in the slot browser see a
 * pre-write projection): duplicate, capacity, and — for regular mods —
 * skill/generic rarity constraints mirroring catalogModIntent. An augment
 * add REPLACES any existing augment in the slot (last click wins, matching
 * the slot-browser replace flow) instead of being dropped.
 *
 * `rarity`/`powers` are the slot's at run time (powers captured at entry
 * from the slot browser's loaded list — predecessor clicks came from the
 * same list, so their skills resolve).
 */
export interface ModIntentOptions {
  skillForPower?: PowerSkillLookup;
  slotLevel?: number;
}

export function addModIntent(
  state: PresetAggregate,
  characterId: string,
  slotId: string,
  power: SlotTsysPower,
  isAugment: boolean,
  tierId: string | undefined,
  maxMods: number,
  rarity: string = "Epic",
  powers: SlotTsysPower[] = [],
  options: ModIntentOptions = {},
): SavePresetFullInput | null {
  const slotDef = EQUIPMENT_SLOTS.find((s) => s.id === slotId);
  if (slotDef?.noMods) return null;
  const powerName = power.internal_name ?? power.key;
  if (
    state.mods.some(
      (m) => m.equip_slot === slotId && m.power_name === powerName,
    )
  )
    return null;
  if (slotId === "Belt" && isAugment) return null;
  if (!powerFitsSlot(slotId, power.slots)) return null;
  const regular = state.mods.filter(
    (m) => m.equip_slot === slotId && !m.is_augment,
  );
  const capacity = Math.min(maxMods, getSlotModCapacity(slotId, rarity));
  if (!isAugment && regular.length >= capacity) return null;
  if (!isAugment) {
    const { skillCounts, genericCount } = slotSkillUsage(
      regular,
      powers,
      options.skillForPower,
    );
    if (
      !skillAllowedByConstraints(
        power.skill,
        rarity,
        skillCounts,
        genericCount,
        slotId,
      )
    )
      return null;
  }
  if (isAugment) {
    const used =
      AUGMENT_CP_COST + getSlotRecipeCpUsed(state.cp_recipes, slotId);
    if (used > slotCpBudget(state, slotId)) return null;
  }
  // Augment replace: drop any existing augment in this slot at run time.
  const baseMods = isAugment
    ? state.mods.filter((m) => !(m.equip_slot === slotId && m.is_augment))
    : state.mods;
  const effectiveTierId =
    options.slotLevel !== undefined &&
    power.available_tiers.length > 0 &&
    (!tierId || tierId === power.tier_id)
      ? (defaultTierIdForLevel(power.available_tiers, options.slotLevel) ??
        tierId)
      : tierId;
  const mods: BuildPresetMod[] = [
    ...baseMods,
    {
      id: -Date.now(),
      preset_id: state.preset.id,
      equip_slot: slotId,
      power_name: powerName,
      tier: effectiveTierId
        ? parseInt(effectiveTierId.replace("id_", ""), 10)
        : null,
      is_augment: isAugment,
      sort_order: nextOrder(baseMods, slotId),
    },
  ];
  return fullIntent(state, characterId, { mods: mods.map(modInput) });
}

/** Catalog-search add: all duplicate/capacity/skill-rarity checks are pure so
 * the store only fetches eligible powers and commits the returned intent. */
export interface CatalogModIntentOptions {
  slotLevel?: number;
  skillForPower?: PowerSkillLookup;
}

export function catalogModIntent(
  state: PresetAggregate,
  characterId: string,
  slotId: string,
  power: SlotTsysPower,
  powers: SlotTsysPower[],
  rarity: string,
  maxMods: number,
  options: CatalogModIntentOptions = {},
): { input: SavePresetFullInput } | { reason: string } {
  const slotDef = EQUIPMENT_SLOTS.find((s) => s.id === slotId);
  if (slotDef?.noMods) return { reason: "no-room" };
  const powerName = power.internal_name ?? power.key;
  if (
    state.mods.some(
      (m) => m.equip_slot === slotId && m.power_name === powerName,
    )
  )
    return { reason: "duplicate" };
  if (!powerFitsSlot(slotId, power.slots)) {
    return { reason: "not-eligible" };
  }
  const regular = state.mods.filter(
    (m) => m.equip_slot === slotId && !m.is_augment,
  );
  const capacity = Math.min(maxMods, getSlotModCapacity(slotId, rarity));
  if (regular.length >= capacity) return { reason: "full" };

  const { skillCounts, genericCount } = slotSkillUsage(
    regular,
    powers,
    options.skillForPower,
  );
  if (
    !skillAllowedByConstraints(
      power.skill,
      rarity,
      skillCounts,
      genericCount,
      slotId,
    )
  )
    return { reason: "no-room" };

  const effectiveTierId =
    options.slotLevel !== undefined && power.available_tiers.length > 0
      ? (defaultTierIdForLevel(power.available_tiers, options.slotLevel) ??
        power.tier_id)
      : power.tier_id;
  const mods: BuildPresetMod[] = [
    ...state.mods,
    {
      id: -Date.now(),
      preset_id: state.preset.id,
      equip_slot: slotId,
      power_name: powerName,
      tier: effectiveTierId
        ? parseInt(effectiveTierId.replace("id_", ""), 10)
        : null,
      is_augment: false,
      sort_order: nextOrder(state.mods, slotId),
    },
  ];
  return {
    input: fullIntent(state, characterId, { mods: mods.map(modInput) }),
  };
}

/**
 * Locate a mod by reference first, then by natural key (slot + power +
 * augment flag): a queued write runs after a predecessor save replaced
 * every child object with fresh backend rows, so reference identity alone
 * would drop it. Two passes matter: picker/import producers can store a
 * regular and an augment row with the same power in one slot, and the
 * caller's exact row must win over an earlier key sibling.
 */
function findMod(
  mods: BuildPresetMod[],
  mod: BuildPresetMod,
): BuildPresetMod | undefined {
  return (
    mods.find((m) => m === mod) ??
    mods.find(
      (m) =>
        m.equip_slot === mod.equip_slot &&
        m.power_name === mod.power_name &&
        m.is_augment === mod.is_augment,
    )
  );
}

export function removeModIntent(
  state: PresetAggregate,
  characterId: string,
  mod: BuildPresetMod,
): SavePresetFullInput | null {
  // An absent target must not commit an unchanged aggregate with an updated_at bump.
  const target = findMod(state.mods, mod);
  if (!target) return null;
  const mods = state.mods.filter((m) => m !== target);
  return fullIntent(state, characterId, { mods: mods.map(modInput) });
}

export function changeModTierIntent(
  state: PresetAggregate,
  characterId: string,
  mod: BuildPresetMod,
  tierId: string,
): SavePresetFullInput | null {
  // An absent target must not commit an unchanged aggregate with an updated_at bump.
  const target = findMod(state.mods, mod);
  if (!target) return null;
  const tier = parseInt(tierId.replace("id_", ""), 10);
  const mods = state.mods.map((m) => (m === target ? { ...m, tier } : m));
  return fullIntent(state, characterId, { mods: mods.map(modInput) });
}

export function setSlotItemIntent(
  state: PresetAggregate,
  characterId: string,
  slot: SaveSlotItemInput,
): SavePresetFullInput {
  const items = state.slot_items.filter(
    (s) => s.equip_slot !== slot.equip_slot,
  );
  const updated: BuildPresetSlotItem = {
    preset_id: state.preset.id,
    equip_slot: slot.equip_slot,
    item_id: slot.item_id,
    item_name: slot.item_name,
    slot_level: slot.slot_level,
    slot_rarity: slot.slot_rarity,
    is_crafted: slot.is_crafted,
    is_masterwork: slot.is_masterwork,
    slot_skill_primary: slot.slot_skill_primary,
    slot_skill_secondary: slot.slot_skill_secondary,
  };
  return fullIntent(state, characterId, {
    slot_items: [...items, updated].map(slotItemInput),
  });
}

/** Clear a slot's base item plus its budget-dependent rows: the slot's
 *  augment and CP recipes drop with it while regular mods (and every other
 *  slot's rows) are preserved. */
export function clearSlotItemIntent(
  state: PresetAggregate,
  characterId: string,
  equipSlot: string,
): SavePresetFullInput {
  const items = state.slot_items.filter((s) => s.equip_slot !== equipSlot);
  const mods = state.mods.filter(
    (m) => !(m.equip_slot === equipSlot && m.is_augment),
  );
  const cpRecipes = state.cp_recipes.filter((r) => r.equip_slot !== equipSlot);
  return fullIntent(state, characterId, {
    slot_items: items.map(slotItemInput),
    mods: mods.map(modInput),
    cp_recipes: cpRecipes.map(cpRecipeInput),
  });
}

export interface SlotPropsIntent {
  slot_level?: number;
  slot_rarity?: string;
  is_crafted?: boolean;
  is_masterwork?: boolean;
  slot_skill_primary?: string | null;
  slot_skill_secondary?: string | null;
}

function defaultRarity(state: PresetAggregate, slotId: string): string {
  return (
    EQUIPMENT_SLOTS.find((s) => s.id === slotId)?.defaultRarity ??
    state.preset.target_rarity ??
    "Epic"
  );
}

/** Update a slot's properties, creating the same `item_id = 0` placeholder the
 * old per-slot command created when no base item was set yet. */
export function updateSlotPropsIntent(
  state: PresetAggregate,
  characterId: string,
  slotId: string,
  props: SlotPropsIntent,
): SavePresetFullInput {
  const existing = state.slot_items.find((s) => s.equip_slot === slotId);
  const base: SaveSlotItemInput = existing
    ? slotItemInput(existing)
    : {
        equip_slot: slotId,
        item_id: 0,
        item_name: null,
        slot_level: state.preset.target_level ?? 90,
        slot_rarity: defaultRarity(state, slotId),
        is_crafted: false,
        is_masterwork: false,
        slot_skill_primary: null,
        slot_skill_secondary: null,
      };
  const updated: SaveSlotItemInput = {
    ...base,
    slot_level: props.slot_level ?? base.slot_level,
    slot_rarity: props.slot_rarity ?? base.slot_rarity,
    is_crafted: props.is_crafted ?? base.is_crafted,
    is_masterwork: props.is_masterwork ?? base.is_masterwork,
    slot_skill_primary:
      props.slot_skill_primary !== undefined
        ? props.slot_skill_primary
        : base.slot_skill_primary,
    slot_skill_secondary:
      props.slot_skill_secondary !== undefined
        ? props.slot_skill_secondary
        : base.slot_skill_secondary,
  };
  const items = state.slot_items.filter((s) => s.equip_slot !== slotId);
  const rebuilt: BuildPresetSlotItem = {
    preset_id: state.preset.id,
    equip_slot: updated.equip_slot,
    item_id: updated.item_id,
    item_name: updated.item_name,
    slot_level: updated.slot_level,
    slot_rarity: updated.slot_rarity,
    is_crafted: updated.is_crafted,
    is_masterwork: updated.is_masterwork,
    slot_skill_primary: updated.slot_skill_primary,
    slot_skill_secondary: updated.slot_skill_secondary,
  };
  return fullIntent(state, characterId, {
    slot_items: [...items, rebuilt].map(slotItemInput),
  });
}

export type AbilityBar = "primary" | "secondary" | "sidebar";

export function setAbilityIntent(
  state: PresetAggregate,
  characterId: string,
  bar: AbilityBar,
  slotPosition: number,
  abilityId: number,
  abilityName: string | null,
): SavePresetFullInput {
  const abilities = state.abilities
    .filter(
      (a) =>
        !(a.bar === bar && a.slot_position === slotPosition) &&
        !(a.bar === bar && a.ability_id === abilityId),
    )
    .concat([
      {
        id: -Date.now(),
        preset_id: state.preset.id,
        bar,
        slot_position: slotPosition,
        ability_id: abilityId,
        ability_name: abilityName,
      },
    ]);
  return fullIntent(state, characterId, {
    abilities: abilities.map(abilityInput),
  });
}

export function clearAbilitySlotIntent(
  state: PresetAggregate,
  characterId: string,
  bar: AbilityBar,
  slotPosition: number,
): SavePresetFullInput {
  const abilities = state.abilities.filter(
    (a) => !(a.bar === bar && a.slot_position === slotPosition),
  );
  return fullIntent(state, characterId, {
    abilities: abilities.map(abilityInput),
  });
}

export function clearBarIntent(
  state: PresetAggregate,
  characterId: string,
  bar: AbilityBar,
): SavePresetFullInput {
  const abilities = state.abilities.filter((a) => a.bar !== bar);
  return fullIntent(state, characterId, {
    abilities: abilities.map(abilityInput),
  });
}

export function removeAbilityIntent(
  state: PresetAggregate,
  characterId: string,
  ability: BuildPresetAbility,
): SavePresetFullInput | null {
  // Match by reference first, then natural key (bar + position +
  // ability id): a queued write runs after a predecessor save replaced
  // the row objects. An absent target must not commit an unchanged aggregate.
  const target =
    state.abilities.find((a) => a === ability) ??
    state.abilities.find(
      (a) =>
        a.bar === ability.bar &&
        a.slot_position === ability.slot_position &&
        a.ability_id === ability.ability_id,
    );
  if (!target) return null;
  const abilities = state.abilities.filter((a) => a !== target);
  return fullIntent(state, characterId, {
    abilities: abilities.map(abilityInput),
  });
}

export function addCpRecipeIntent(
  state: PresetAggregate,
  characterId: string,
  equipSlot: string,
  recipe: {
    recipe_id: number;
    recipe_name: string;
    cp_cost: number;
    effect_type: string;
    effect_key: string;
  },
): SavePresetFullInput | null {
  const slotDef = EQUIPMENT_SLOTS.find((s) => s.id === equipSlot);
  if (slotDef?.noMods || equipSlot === "Belt") return null;
  if (recipe.cp_cost < 0) return null;
  const slotRecipes = state.cp_recipes.filter(
    (r) => r.equip_slot === equipSlot,
  );
  if (
    recipe.effect_type === "shamanic_infusion" &&
    slotRecipes.some((r) => r.effect_type === "shamanic_infusion")
  )
    return null;
  if (
    slotCpUsed(state, equipSlot) + recipe.cp_cost >
    slotCpBudget(state, equipSlot)
  )
    return null;
  const recipes: BuildPresetCpRecipe[] = [
    ...state.cp_recipes,
    {
      id: 0,
      preset_id: state.preset.id,
      equip_slot: equipSlot,
      recipe_id: recipe.recipe_id,
      recipe_name: recipe.recipe_name,
      cp_cost: recipe.cp_cost,
      effect_type: recipe.effect_type,
      effect_key: recipe.effect_key,
      // max+1 over the slot's current recipes (not slot count). Note a queued
      // remove-max-then-add reuses the removed order — natural-key matching
      // includes sort_order, so exact-duplicate recipes would collide there.
      sort_order: Math.max(0, ...slotRecipes.map((r) => r.sort_order)) + 1,
    },
  ];
  return fullIntent(state, characterId, {
    cp_recipes: recipes.map(cpRecipeInput),
  });
}

export function removeCpRecipeIntent(
  state: PresetAggregate,
  characterId: string,
  recipe: BuildPresetCpRecipe,
): SavePresetFullInput | null {
  // Match by reference or natural key (slot + recipe + sort order, which
  // survives the row-object replacement of a predecessor save). An absent
  // target must not commit an unchanged aggregate with an updated_at bump.
  const target =
    state.cp_recipes.find((r) => r === recipe) ??
    state.cp_recipes.find(
      (r) =>
        r.equip_slot === recipe.equip_slot &&
        r.recipe_id === recipe.recipe_id &&
        r.sort_order === recipe.sort_order,
    );
  if (!target) return null;
  const recipes = state.cp_recipes.filter((r) => r !== target);
  return fullIntent(state, characterId, {
    cp_recipes: recipes.map(cpRecipeInput),
  });
}

/** Rebuild chosen slots' items and mods from the picker, leaving untouched
 * slots exactly as stored (including their masterwork flag). */
export function applyEquippedGearIntent(
  state: PresetAggregate,
  characterId: string,
  selections: EquippedSelection[],
): SavePresetFullInput {
  const targetSlots = new Set(selections.map((s) => s.equip_slot));
  const prior = new Map(
    state.slot_items.map((s) => [s.equip_slot, s] as const),
  );
  const keptItems = state.slot_items
    .filter((s) => !targetSlots.has(s.equip_slot))
    .map(slotItemInput);
  const newItems = selections.map(
    ({ equip_slot, item }): SaveSlotItemInput => ({
      equip_slot,
      item_id: item.item_id,
      item_name: item.item_name,
      slot_level: item.slot_level,
      slot_rarity: item.slot_rarity,
      is_crafted: item.is_crafted,
      is_masterwork:
        prior.get(equip_slot)?.item_id === item.item_id &&
        item.slot_rarity === "Legendary"
          ? (prior.get(equip_slot)?.is_masterwork ?? false)
          : false,
      slot_skill_primary: prior.get(equip_slot)?.slot_skill_primary ?? null,
      slot_skill_secondary: prior.get(equip_slot)?.slot_skill_secondary ?? null,
    }),
  );
  const keptMods = state.mods
    .filter((m) => !targetSlots.has(m.equip_slot))
    .map(modInput);
  const newMods: BuildPresetModInput[] = [];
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
  return fullIntent(state, characterId, {
    slot_items: [...keptItems, ...newItems],
    mods: [...keptMods, ...newMods],
    cp_recipes: state.cp_recipes
      .filter((r) => !targetSlots.has(r.equip_slot))
      .map(cpRecipeInput),
  });
}

export function updatePresetFieldsIntent(
  state: PresetAggregate,
  characterId: string,
  updates: Partial<
    Pick<
      BuildPreset,
      | "name"
      | "skill_primary"
      | "skill_secondary"
      | "target_level"
      | "target_rarity"
      | "notes"
    >
  >,
): SavePresetFullInput {
  return fullIntent(state, characterId, { preset: updates });
}
