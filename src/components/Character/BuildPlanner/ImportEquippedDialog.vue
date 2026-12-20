<template>
  <Teleport to="body">
    <Transition name="modal">
      <div
        v-if="show"
        class="fixed inset-0 z-50 flex items-center justify-center"
        @keydown.escape="cancel"
      >
        <!-- Backdrop -->
        <div class="absolute inset-0 bg-black/50" @click="cancel" />

        <!-- Dialog -->
        <div
          ref="dialogRef"
          tabindex="-1"
          role="dialog"
          aria-modal="true"
          aria-labelledby="import-equipped-title"
          class="relative bg-surface-base border border-border-default rounded-lg shadow-xl w-[40rem] max-w-[92vw] flex flex-col max-h-[85vh] outline-none"
        >
          <!-- Header -->
          <div class="px-4 pt-4 pb-2 shrink-0">
            <h3 id="import-equipped-title" class="dialog-title">
              Import Equipped Gear
            </h3>
            <!-- Review warning banner -->
            <div
              class="mt-2 text-xs text-amber-200/90 bg-amber-500/10 border border-amber-500/30 rounded px-3 py-1.5 leading-snug"
            >
              <span class="font-semibold">Review before importing —</span>
              the report can't tell which item is worn when you own several per
              slot; pre-selected rows are best guesses. Items marked
              <span class="text-amber-100">⚠ review augment</span> have an
              ambiguous augment — check the item's AUGMENT section in game and
              adjust the Augment selector. Items marked
              <span class="text-amber-100">⚠ augment unclear</span> start
              unselected.
            </div>
          </div>

          <!-- Slot rows -->
          <div
            class="px-4 py-2 min-h-0 overflow-y-auto overflow-x-hidden flex flex-col gap-2"
          >
            <div
              v-for="slot in EQUIPMENT_SLOTS"
              :key="slot.id"
              class="grid grid-cols-[4.5rem_minmax(0,1fr)] items-start gap-3"
            >
              <span
                class="pt-1.5 text-xs text-text-secondary text-right leading-tight"
                >{{ slot.label }}</span
              >
              <div
                v-if="candidatesBySlot[slot.id]?.length"
                class="min-w-0 flex flex-col gap-1"
              >
                <StyledSelect
                  :model-value="String(selection[slot.id] ?? -1)"
                  :options="optionsForSlot(slot.id)"
                  :color-class="colorClassForSlot(slot.id)"
                  :aria-label="'Item for ' + slot.label"
                  size="sm"
                  full-width
                  @update:model-value="
                    (v) => selectCandidate(slot.id, Number(v))
                  "
                />
                <div
                  v-if="augmentOptionsForSlot(slot.id).length > 1"
                  class="flex items-start gap-2 min-w-0 pl-1"
                >
                  <span
                    class="w-24 shrink-0 pt-1 text-[10px] leading-tight text-text-muted text-right whitespace-nowrap"
                    ><span
                      v-if="
                        effectiveSelectedCandidate(slot.id)?.augment_ambiguous
                      "
                      class="text-amber-300/90"
                      >⚠ Review augment</span
                    ><span v-else>Augment</span></span
                  >
                  <div class="min-w-0 flex-1">
                    <StyledSelect
                      :model-value="currentAugment(slot.id)"
                      :options="augmentOptionsForSlot(slot.id)"
                      :aria-label="'Augment for ' + slot.label"
                      size="sm"
                      full-width
                      @update:model-value="
                        (v) => setAugment(slot.id, String(v))
                      "
                    />
                  </div>
                </div>
                <span v-if="labelError" class="text-[10px] text-amber-300/80"
                  >Power labels unavailable — showing raw power names</span
                >
              </div>
              <span v-else class="mt-0.5 text-xs text-text-dim italic px-2 py-1"
                >nothing equippable in report</span
              >
            </div>
          </div>

          <!-- Footer -->
          <div
            class="flex items-center justify-between gap-2 px-4 py-3 border-t border-border-default shrink-0"
          >
            <span class="text-xs text-text-muted"
              >{{ selectedCount }} of {{ availableSlotCount }} slots
              selected</span
            >
            <div class="flex items-center gap-2">
              <button
                class="px-3 py-1.5 text-xs font-medium rounded cursor-pointer bg-surface-elevated border border-border-default text-text-secondary hover:bg-surface-hover"
                @click="cancel"
              >
                Cancel
              </button>
              <button
                class="px-3 py-1.5 text-xs font-medium rounded cursor-pointer bg-accent-gold/20 border border-accent-gold/40 text-accent-gold hover:bg-accent-gold/30 disabled:opacity-50 disabled:cursor-not-allowed"
                :disabled="selectedCount === 0 || submitted"
                @click="confirm"
              >
                Import {{ selectedCount || "" }}
              </button>
            </div>
          </div>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<script setup lang="ts">
import { ref, computed, watch, nextTick } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useOverlayEscape } from "../../../composables/useOverlayEscape";
import { useClosingLatch } from "../../../composables/useClosingLatch";
import { PowerLabelFailureState } from "../../../composables/powerLabelFailures";
import {
  candidateSkillPairLabel,
  rememberedCandidateIndex,
  withAugmentChoice,
} from "../../../composables/buildPlannerIntents";
import {
  EQUIPMENT_SLOTS,
  getRarityTextColor,
} from "../../../types/buildPlanner";
import type {
  EquippedGearMod,
  EquippedSlotCandidates,
  EquippedCandidate,
  EquippedSelection,
  RememberedGearChoice,
} from "../../../types/buildPlanner";
import StyledSelect from "../../Shared/StyledSelect.vue";

interface ImportPowerInfo {
  skill: string | null;
  prefix: string | null;
  suffix: string | null;
  tier_effects: string[];
}

const props = defineProps<{
  show: boolean;
  slots: EquippedSlotCandidates[];
  remembered?: Record<string, RememberedGearChoice>;
}>();

const emit = defineEmits<{
  "update:show": [value: boolean];
  confirm: [selections: EquippedSelection[]];
}>();

/** slot id → chosen candidate index (-1 = skip) */
const selection = ref<Record<string, number>>({});
/** slot id → chosen augment mod index (initialized from the selected candidate) */
const augmentChoice = ref<Record<string, number>>({});
/** slot id → whether the user explicitly adjusted its Augment selector */
const augmentTouched = ref<Record<string, boolean>>({});
const powerInfo = ref<Record<string, ImportPowerInfo>>({});
const labelErrors = new PowerLabelFailureState();
const labelError = ref(false);
// Latched on confirm, cancel, or any close until the next open: the 150ms
// leave transition keeps buttons clickable — a second confirm emit would
// repeat the apply+remember (losing prompt-session identity on the
// duplicate), and a confirm after Cancel/switch-close would apply the
// just-dismissed selections. Self-heals after 300ms (mirroring
// ModalDialog) so a sync close→reopen that collapses the show watcher
// cannot brick the dialog permanently; the heal also re-seeds the
// selection the collapsed watcher never reset.
const {
  latched: submitted,
  latch: latchSubmitted,
  reset: resetSubmitted,
} = useClosingLatch(300, () => {
  if (props.show) seedSelection();
});

const candidatesBySlot = computed<Record<string, EquippedCandidate[]>>(() => {
  const map: Record<string, EquippedCandidate[]> = {};
  for (const s of props.slots) map[s.equip_slot] = s.candidates;
  return map;
});

let previouslyFocused: HTMLElement | null = null;
const dialogRef = ref<HTMLElement | null>(null);

// Prefer the last confirmed item per slot, matched by fingerprint; fall back
// to the best guess (index 0, ordered worn/attuned/level-first by the backend).
// Also re-run by the latch heal so a collapsed open-watcher cannot leave stale
// indices.
function seedSelection() {
  labelErrors.reset();
  labelError.value = false;
  const next: Record<string, number> = {};
  const nextAugment: Record<string, number> = {};
  const nextTouched: Record<string, boolean> = {};
  for (const s of props.slots) {
    const rememberedIndex = rememberedCandidateIndex(
      s.candidates,
      props.remembered?.[s.equip_slot],
    );
    const index =
      rememberedIndex >= 0 ? rememberedIndex : s.candidates.length > 0 ? 0 : -1;
    next[s.equip_slot] =
      index >= 0 && s.candidates[index]?.augment_uncertain ? -1 : index;
    const chosen = index >= 0 ? s.candidates[index] : undefined;
    const augment = candidateAugmentIndex(chosen);
    if (augment !== undefined) nextAugment[s.equip_slot] = augment;
  }
  selection.value = next;
  augmentChoice.value = nextAugment;
  augmentTouched.value = nextTouched;
  void ensurePowerLabels(props.slots.map((s) => s.equip_slot));
}

watch(
  () => props.show,
  (open) => {
    if (open) {
      resetSubmitted();
      previouslyFocused =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      nextTick(() => dialogRef.value?.focus());
      seedSelection();
    } else {
      // Latch on ANY close (incl. parent-initiated preset/character switches
      // via setPickerOpen): the leave transition keeps buttons clickable,
      // and a confirm landing there would apply to the newly active
      // preset/character with no session identity bound.
      latchSubmitted();
      previouslyFocused?.focus();
      previouslyFocused = null;
    }
  },
  { immediate: true },
);

function effectiveCandidate(
  c: EquippedCandidate,
  augmentIndex?: number,
): EquippedCandidate {
  return augmentIndex === undefined ? c : withAugmentChoice(c, augmentIndex);
}

function candidateLabel(c: EquippedCandidate, augmentIndex?: number): string {
  const effective = effectiveCandidate(c, augmentIndex);
  const skillPair = candidateSkillPairLabel(
    effective.mods,
    (m) => powerInfo.value[modPowerKey(m)]?.skill,
  );
  const details = [
    skillPair,
    `L${effective.slot_level} ${effective.slot_rarity}`,
    modCountText(effective),
  ]
    .filter(Boolean)
    .join(" · ");
  const base = `${effective.item_name ?? "Unknown"} — ${details}${suffixFor(effective)}`;
  if (effective.augment_uncertain) return `⚠ augment unclear · ${base}`;
  if (effective.augment_ambiguous) return `⚠ review augment · ${base}`;
  return base;
}

function modPowerKey(m: EquippedGearMod): string {
  return `${m.power_name}:${m.tier ?? 0}`;
}

function reachablePowerKeys(): Set<string> {
  const keys = new Set<string>();
  for (const s of props.slots) {
    for (const cand of s.candidates) {
      for (const m of cand.mods) keys.add(modPowerKey(m));
    }
  }
  return keys;
}

async function ensurePowerLabels(slotIds: string[]) {
  const epochAtStart = labelErrors.epoch();
  const needed = new Map<string, [string, number]>();
  for (const slotId of slotIds) {
    for (const cand of candidatesBySlot.value[slotId] ?? []) {
      for (const m of cand.mods) {
        const key = modPowerKey(m);
        if (!powerInfo.value[key]) needed.set(key, [m.power_name, m.tier ?? 0]);
      }
    }
  }
  if (needed.size === 0) {
    const reachable = reachablePowerKeys();
    const cached = new Set(Object.keys(powerInfo.value));
    labelError.value = labelErrors.prune(reachable, cached);
    return;
  }
  try {
    const result = await invoke<Record<string, ImportPowerInfo>>(
      "get_tsys_power_info_batch",
      { powers: [...needed.values()] },
    );
    if (labelErrors.epoch() !== epochAtStart) return;
    powerInfo.value = { ...powerInfo.value, ...result };
    const reachable = reachablePowerKeys();
    const cached = new Set(Object.keys(powerInfo.value));
    const next = labelErrors.completeSuccess(epochAtStart, cached, reachable);
    if (next !== null) labelError.value = next;
  } catch {
    if (labelErrors.epoch() !== epochAtStart) return;
    const reachable = reachablePowerKeys();
    const cached = new Set(Object.keys(powerInfo.value));
    const next = labelErrors.completeFailure(
      epochAtStart,
      needed.keys(),
      reachable,
      cached,
    );
    if (next !== null) labelError.value = next;
  }
}

function powerOptionLabel(m: EquippedGearMod): string {
  const info = powerInfo.value[modPowerKey(m)];
  const effect =
    info?.tier_effects?.[0] ?? info?.prefix ?? info?.suffix ?? m.power_name;
  const skill = info?.skill ? `${info.skill} · ` : "";
  return `${skill}${effect}${m.tier != null ? ` (T${m.tier})` : ""}`;
}

function selectedCandidate(slotId: string): EquippedCandidate | null {
  const idx = selection.value[slotId] ?? -1;
  if (idx < 0) return null;
  return candidatesBySlot.value[slotId]?.[idx] ?? null;
}

function effectiveSelectedCandidate(slotId: string): EquippedCandidate | null {
  const cand = selectedCandidate(slotId);
  if (!cand || !augmentTouched.value[slotId]) return cand;
  return withAugmentChoice(cand, augmentChoice.value[slotId]);
}

function candidateAugmentIndex(
  cand: EquippedCandidate | null | undefined,
): number | undefined {
  if (!cand) return undefined;
  const marked = cand.mods.findIndex((m) => m.is_augment);
  if (marked >= 0) return marked;
  return cand.augment_ambiguous && cand.mods.length > 0 ? 0 : undefined;
}

function augmentOptionsForSlot(slotId: string) {
  const cand = selectedCandidate(slotId);
  if (
    !cand ||
    (!cand.mods.some((m) => m.is_augment) && !cand.augment_ambiguous)
  ) {
    return [];
  }
  return cand.mods.map((m, index) => ({
    value: String(index),
    label: powerOptionLabel(m),
  }));
}

function currentAugment(slotId: string): string {
  const cand = selectedCandidate(slotId);
  const chosen = augmentChoice.value[slotId];
  if (
    chosen !== undefined &&
    chosen >= 0 &&
    chosen < (cand?.mods.length ?? 0)
  ) {
    return String(chosen);
  }
  const inferred = candidateAugmentIndex(cand);
  return inferred === undefined ? "" : String(inferred);
}

function selectCandidate(slotId: string, idx: number) {
  selection.value = { ...selection.value, [slotId]: idx };
  const touched = { ...augmentTouched.value };
  delete touched[slotId];
  augmentTouched.value = touched;
  const cand = selectedCandidate(slotId);
  const augment = candidateAugmentIndex(cand);
  if (augment !== undefined) {
    augmentChoice.value = {
      ...augmentChoice.value,
      [slotId]: augment,
    };
  } else {
    const next = { ...augmentChoice.value };
    delete next[slotId];
    augmentChoice.value = next;
  }
  void ensurePowerLabels([slotId]);
}

function setAugment(slotId: string, value: string) {
  const index = Number(value);
  const cand = selectedCandidate(slotId);
  if (
    !cand ||
    !Number.isInteger(index) ||
    index < 0 ||
    index >= cand.mods.length
  ) {
    return;
  }
  augmentChoice.value = { ...augmentChoice.value, [slotId]: index };
  augmentTouched.value = { ...augmentTouched.value, [slotId]: true };
  void ensurePowerLabels([slotId]);
}

function modCountText(c: EquippedCandidate): string {
  const modCount = c.mods.filter((m) => !m.is_augment).length;
  const aug = c.mods.some((m) => m.is_augment) ? "+aug" : "";
  return modCount > 0 ? `${modCount}${aug} mods` : aug ? aug : "no mods";
}

function suffixFor(c: EquippedCandidate): string {
  const tags: string[] = [];
  if (c.is_worn) tags.push("worn");
  if (c.is_attuned) tags.push("attuned");
  return tags.length ? ` · ${tags.join("/")}` : "";
}

function optionsForSlot(slotId: string) {
  const cands = candidatesBySlot.value[slotId] ?? [];
  const selected = selection.value[slotId] ?? -1;
  return [
    { value: "-1", label: "(skip — leave slot unchanged)" },
    ...cands.map((c, i) => ({
      value: String(i),
      label: candidateLabel(
        c,
        i === selected && augmentTouched.value[slotId]
          ? augmentChoice.value[slotId]
          : undefined,
      ),
    })),
  ];
}

function colorClassForSlot(slotId: string): string {
  const idx = selection.value[slotId] ?? -1;
  const cand = candidatesBySlot.value[slotId]?.[idx];
  return cand ? getRarityTextColor(cand.slot_rarity) : "text-text-dim";
}

const availableSlotCount = computed(
  () => props.slots.filter((s) => s.candidates.length > 0).length,
);

const selectedCount = computed(
  () =>
    Object.entries(selection.value).filter(
      ([slotId, idx]) =>
        idx >= 0 && (candidatesBySlot.value[slotId]?.length ?? 0) > 0,
    ).length,
);

function confirm() {
  if (submitted.value) return;
  latchSubmitted();
  const selections: EquippedSelection[] = [];
  for (const [slotId, idx] of Object.entries(selection.value)) {
    if (idx < 0) continue;
    const cand = candidatesBySlot.value[slotId]?.[idx];
    if (cand)
      selections.push({
        equip_slot: slotId,
        item: withAugmentChoice(cand, augmentChoice.value[slotId]),
      });
  }
  emit("confirm", selections);
  emit("update:show", false);
}

function cancel() {
  // Same latch as confirm: a click on Import during the leave transition
  // after Cancel must not apply the just-cancelled selections.
  if (submitted.value) return;
  latchSubmitted();
  emit("update:show", false);
}

// Esc scoping: registers on the shared overlay Esc stack while open, so one
// Esc with stacked overlays closes only the topmost. The stack owns the
// capture-phase window listener (focus sits inside per-slot StyledSelects).
// An open StyledSelect registers its own `close` above the dialog, so the
// dropdown closes first; the dialog closes on the next Esc.
useOverlayEscape(() => props.show, cancel);
</script>

<style scoped>
.modal-enter-active,
.modal-leave-active {
  transition: opacity 0.15s ease;
}
.modal-enter-from,
.modal-leave-to {
  opacity: 0;
}
</style>
