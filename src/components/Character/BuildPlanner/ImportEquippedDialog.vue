<template>
  <Teleport to="body">
    <Transition name="modal">
      <div
        v-if="show"
        ref="dialogRef"
        tabindex="-1"
        class="fixed inset-0 z-50 flex items-center justify-center outline-none"
        @keydown.escape="cancel"
      >
        <!-- Backdrop -->
        <div class="absolute inset-0 bg-black/50" @click="cancel" />

        <!-- Dialog -->
        <div
          class="relative bg-surface-base border border-border-default rounded-lg shadow-xl w-[40rem] max-w-[92vw] flex flex-col max-h-[85vh]"
        >
          <!-- Header -->
          <div class="px-4 pt-4 pb-2 shrink-0">
            <h3 class="dialog-title">Import Equipped Gear</h3>
            <!-- Work-in-progress warning banner -->
            <div
              class="mt-2 text-xs text-amber-300/90 bg-amber-500/10 border border-amber-500/30 rounded px-3 py-2 leading-snug"
            >
              <span class="font-semibold">⚠ Work in progress —</span>
              gear import isn't fully automatic yet. The game's report can't
              tell which item is worn when you own several per slot. A confirmed
              item type is pre-selected only when it is still in the report,
              unambiguous, and unflagged; flagged picks start unselected.
              Unflagged slots without a usable remembered match show a best
              guess (worn/attuned first, then level). Review each slot before
              importing.
            </div>
          </div>

          <!-- Slot rows -->
          <div class="px-4 py-2 overflow-y-auto flex flex-col gap-1.5">
            <div
              v-for="slot in EQUIPMENT_SLOTS"
              :key="slot.id"
              class="grid grid-cols-[5rem_1fr] items-center gap-3"
            >
              <label class="text-xs text-text-secondary text-right">{{
                slot.label
              }}</label>
              <StyledSelect
                v-if="candidatesBySlot[slot.id]?.length"
                :model-value="String(selection[slot.id] ?? -1)"
                :options="optionsForSlot(slot.id)"
                :color-class="colorClassForSlot(slot.id)"
                size="sm"
                full-width
                @update:model-value="(v) => (selection[slot.id] = Number(v))"
              />
              <span v-else class="text-xs text-text-dim italic px-2 py-1"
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
import { useOverlayEscape } from "../../../composables/useOverlayEscape";
import { useClosingLatch } from "../../../composables/useClosingLatch";
import { rememberedCandidateIndex } from "../../../composables/buildPlannerIntents";
import {
  EQUIPMENT_SLOTS,
  getRarityTextColor,
} from "../../../types/buildPlanner";
import type {
  EquippedSlotCandidates,
  EquippedCandidate,
  EquippedSelection,
  RememberedGearChoice,
} from "../../../types/buildPlanner";
import StyledSelect from "../../Shared/StyledSelect.vue";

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

// Prefer the last confirmed item per slot, matched by fingerprint (legacy
// empty-fingerprint rows fall back to an unambiguous item_id match); fall back
// to the best guess (index 0, ordered worn/attuned/level-first by the backend).
// Also re-run by the latch heal so a collapsed open-watcher cannot leave stale
// indices.
function seedSelection() {
  const next: Record<string, number> = {};
  for (const s of props.slots) {
    const rememberedIndex = rememberedCandidateIndex(
      s.candidates,
      props.remembered?.[s.equip_slot],
    );
    const index =
      rememberedIndex >= 0 ? rememberedIndex : s.candidates.length > 0 ? 0 : -1;
    next[s.equip_slot] =
      index >= 0 && s.candidates[index]?.augment_uncertain ? -1 : index;
  }
  selection.value = next;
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

function candidateLabel(c: EquippedCandidate): string {
  const base = `${c.item_name ?? "Unknown"} — L${c.slot_level} ${c.slot_rarity} · ${modCountText(c)}${suffixFor(c)}`;
  return c.augment_uncertain ? `⚠ augment unclear · ${base}` : base;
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
  return [
    { value: "-1", label: "(skip — leave slot unchanged)" },
    ...cands.map((c, i) => ({ value: String(i), label: candidateLabel(c) })),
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
    if (cand) selections.push({ equip_slot: slotId, item: cand });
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
