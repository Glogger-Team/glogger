<template>
  <div
    ref="widgetRoot"
    role="group"
    tabindex="-1"
    aria-label="Recipe Items"
    class="flex flex-col gap-3 text-sm rounded focus:outline-none focus:ring-2 focus:ring-accent-gold/60"
  >
    <div
      v-if="saveError"
      class="text-[11px] text-amber-400 flex items-center gap-2"
      role="alert"
    >
      <span>{{ saveError }}</span>
      <button
        ref="retryButton"
        type="button"
        class="underline cursor-pointer rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60 disabled:opacity-40"
        :disabled="saving"
        @click="retryHiddenSave"
      >
        Retry
      </button>
    </div>

    <div
      v-if="vaultLabelError"
      class="text-[10px] text-amber-400 flex items-center gap-2"
      role="alert"
    >
      <span>{{ vaultLabelError }}</span>
      <button
        ref="vaultLabelRetryButton"
        type="button"
        class="underline cursor-pointer rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60 disabled:opacity-40"
        :disabled="vaultLabelLoading"
        @click="loadVaultLabels()"
      >
        Retry
      </button>
    </div>

    <SkeletonLoader v-if="loading" variant="text" :lines="4" />

    <div
      v-else-if="loadError"
      class="text-[11px] text-amber-400 flex items-center gap-2"
      role="alert"
    >
      <span>{{ loadError }}</span>
      <button
        ref="loadRetryButton"
        type="button"
        class="underline cursor-pointer rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
        @click="load(true)"
      >
        Retry
      </button>
    </div>

    <EmptyState
      v-else-if="recipeItems.length === 0"
      variant="compact"
      primary="No recipe items found."
      secondary="Recipe scrolls and skill books will appear here when detected in your inventory."
    />

    <template v-else>
      <!-- Known duplicates (safe to sell/trade), with per-item keep/hide -->
      <div v-if="prefs.showKnown && knownDuplicates.length > 0">
        <h3 class="section-heading mb-1.5">
          Already Known ({{ visibleKnownDuplicates.length }})
        </h3>
        <div class="flex flex-col gap-0.5 overflow-y-auto max-h-40 pr-1">
          <div
            v-for="item in visibleKnownDuplicates"
            :key="item.item_id"
            class="flex items-center gap-2 py-1 px-2 rounded text-xs hover:bg-surface-elevated/50"
          >
            <ItemInline :reference="item.item_name" />
            <span
              v-if="item.locations.length > 0"
              class="text-[10px] text-text-dim truncate min-w-0"
              :title="formatLocations(item)"
            >
              {{ formatLocations(item) }}
            </span>
            <span
              v-if="item.stack_size > 1"
              class="text-text-muted font-mono shrink-0"
            >
              x{{ item.stack_size }}
            </span>
            <button
              type="button"
              class="ml-auto text-text-dim hover:text-text-primary cursor-pointer shrink-0 text-[11px] rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60 disabled:opacity-40"
              :disabled="saving"
              :title="`Hide ${item.item_name} from this list`"
              :aria-label="`Hide ${item.item_name} from Already Known`"
              @click="hideKnownItem(item.item_id)"
            >
              hide
            </button>
            <span class="text-green-400 text-xs shrink-0">safe to sell</span>
          </div>
        </div>
        <button
          v-if="hiddenKnownCount > 0"
          ref="restoreButton"
          type="button"
          class="mt-1 text-[11px] text-text-dim hover:text-accent-blue cursor-pointer rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60 disabled:opacity-40"
          :disabled="saving"
          @click="restoreHiddenKnown"
        >
          {{ hiddenKnownCount }} hidden · Show all
        </button>
      </div>

      <!-- Ready to learn (meets requirements, not yet known) -->
      <div v-if="prefs.showReady && readyToLearn.length > 0">
        <h3 class="section-heading mb-1.5">
          Ready to Learn ({{ readyToLearn.length }})
        </h3>
        <div class="flex flex-col gap-0.5 overflow-y-auto max-h-40 pr-1">
          <div
            v-for="item in readyToLearn"
            :key="item.item_id"
            class="flex items-center gap-2 py-1 px-2 rounded text-xs hover:bg-surface-elevated/50"
          >
            <ItemInline :reference="item.item_name" />
            <span
              v-if="item.locations.length > 0"
              class="text-[10px] text-text-dim truncate min-w-0"
              :title="formatLocations(item)"
            >
              {{ formatLocations(item) }}
            </span>
            <span class="ml-auto text-accent-blue text-xs shrink-0"
              >can learn</span
            >
          </div>
        </div>
      </div>

      <!-- Not yet learnable (missing skill requirements) -->
      <div v-if="prefs.showMissing && notYetLearnable.length > 0">
        <h3 class="section-heading mb-1.5">
          Missing Requirements ({{ notYetLearnable.length }})
        </h3>
        <div class="flex flex-col gap-0.5 overflow-y-auto max-h-40 pr-1">
          <div
            v-for="item in notYetLearnable"
            :key="item.item_id"
            class="flex flex-col gap-0.5 py-1 px-2 rounded text-xs hover:bg-surface-elevated/50"
          >
            <div class="flex items-center gap-2">
              <ItemInline :reference="item.item_name" />
              <span class="ml-auto text-text-muted text-xs shrink-0"
                >needs skills</span
              >
            </div>
            <div
              v-if="item.locations.length > 0"
              class="text-[10px] text-text-dim pl-4 truncate"
              :title="formatLocations(item)"
            >
              {{ formatLocations(item) }}
            </div>
            <div class="text-text-dim pl-4">
              <span v-for="(req, i) in item.unmet_requirements" :key="i">
                {{ req.skill_name }} {{ req.current }}/{{ req.required
                }}<span v-if="i < item.unmet_requirements.length - 1">, </span>
              </span>
            </div>
          </div>
        </div>
      </div>

      <!-- Summary -->
      <div class="text-xs text-text-dim border-t border-border-default pt-2">
        {{ recipeItems.length }} recipe item{{
          recipeItems.length !== 1 ? "s" : ""
        }}
        in inventory &amp; storage
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted, watch, nextTick } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useSettingsStore } from "../../../stores/settingsStore";
import { useGameStateStore } from "../../../stores/gameStateStore";
import { useGameDataStore } from "../../../stores/gameDataStore";
import { useViewPrefs } from "../../../composables/useViewPrefs";
import {
  RECIPE_ITEM_SECTION_DEFAULTS,
  RECIPE_ITEMS_PREFS_KEY,
  type RecipeItemsPrefs,
} from "./recipeItemsPrefs";
import {
  appendPendingOp,
  applyHiddenOp,
  applyPendingOps,
  pendingEntryIdsForKey,
  pendingOpsForKey,
  rebasePendingOps,
  removePendingOps,
  type HiddenIdsOp,
  type PendingHiddenOp,
} from "../../../composables/recipeHiddenOps";
import {
  buildRecipeStorageFingerprint,
  buildRecipeVaultLabels,
  formatRecipeItemLocations,
} from "../../../composables/recipeItemsLocation";
import EmptyState from "../../Shared/EmptyState.vue";
import SkeletonLoader from "../../Shared/SkeletonLoader.vue";
import ItemInline from "../../Shared/Item/ItemInline.vue";

interface UnmetRequirement {
  skill_name: string;
  required: number;
  current: number;
}

interface RecipeItemLocation {
  location: string;
  count: number;
}

interface RecipeItemMatch {
  item_id: number;
  item_name: string;
  icon_id: number | null;
  stack_size: number;
  locations: RecipeItemLocation[];
  bestow_recipe_keys: string[];
  bestow_recipe_names: string[];
  all_known: boolean;
  meets_requirements: boolean;
  unmet_requirements: UnmetRequirement[];
}

interface RecipeItemsPayload {
  items: RecipeItemMatch[];
  hidden_item_ids: number[];
}

interface Identity {
  character: string;
  server: string;
}

/** Value key for identity comparison; escaping avoids '@'/% delimiter collisions. */
function identityKey(id: Identity): string {
  const escape = (value: string) =>
    value.replace(/%/g, "%25").replace(/@/g, "%40");
  return `${escape(id.character)}@${escape(id.server)}`;
}

function normalizeHiddenIds(value: unknown): number[] {
  if (!Array.isArray(value)) return [];
  return value.filter(
    (v): v is number => typeof v === "number" && Number.isInteger(v),
  );
}

function formatLocations(item: RecipeItemMatch): string {
  return formatRecipeItemLocations(item.locations, vaultLabels.value);
}

const settings = useSettingsStore();
const gameState = useGameStateStore();
const gameData = useGameDataStore();
const vaultLabels = ref(new Map<string, string>());
const vaultLabelError = ref("");
const vaultLabelLoading = ref(false);
const vaultLabelRetryButton = ref<HTMLButtonElement | null>(null);
const recipeItems = ref<RecipeItemMatch[]>([]);
const hiddenItemIds = ref<number[]>([]);
const loading = ref(false);
const loadError = ref("");
const loadedIdentity = ref<Identity | null>(null);
let loadSeq = 0;
let hiddenWriteChain: Promise<void> = Promise.resolve();
let hiddenWriteSeq = 0;
let hiddenCommitSeq = 0;
const saveError = ref("");
const saving = ref(false);
type PendingFocus = "retry" | "restore" | "switch";
let pendingFocus: PendingFocus | null = null;

function focusInWidgetFallback() {
  // widgetRoot has tabindex="-1"; focus it directly so restore/switch fallback
  // never lands on a destructive per-row Hide button that is first in DOM order.
  focusControl(widgetRoot.value);
}

function flushPendingFocus(kinds: readonly PendingFocus[]) {
  const target = pendingFocus;
  if (!target || !kinds.includes(target)) return;
  pendingFocus = null;
  void nextTick(() => {
    if (target === "retry") {
      if (retryButton.value) focusControl(retryButton.value);
      else focusInWidgetFallback();
    } else if (target === "restore") {
      if (restoreButton.value) focusControl(restoreButton.value);
      else focusInWidgetFallback();
    } else {
      focusInWidgetFallback();
    }
  });
}

// Focus only after the busy flag clears: the target button is disabled while
// saving, and Chromium drops focus to body if we focus a disabled element.
watch(saving, (busy) => {
  if (!busy) flushPendingFocus(["retry", "restore"]);
});
// After a switch/skeleton transition, settle focus inside the widget once the
// skeleton is gone (outside-widget focus is guarded in focusControl).
watch(loading, (busy) => {
  if (!busy) flushPendingFocus(["switch"]);
});
// Ordered hide/restore ops not yet confirmed persisted. Entries span in-flight
// and failed writes: a failure keeps them queued, every later write folds them
// in, and a successful write removes only the entry ids it persisted. Identity
// reset clears the queue so intents never leak across characters.
let pendingHiddenOps: PendingHiddenOp<string>[] = [];

function clearHiddenState() {
  ++loadSeq;
  ++hiddenWriteSeq; // invalidate queued writes from the previous identity
  ++hiddenCommitSeq;
  recipeItems.value = [];
  hiddenItemIds.value = [];
  loadedIdentity.value = null;
  saveError.value = "";
  loadError.value = "";
  pendingHiddenOps = [];
  pendingFocus = null;
  // A switch invalidates the queued write; its seq-guarded finally will not
  // clear the busy flag, so release it here before the next character loads.
  saving.value = false;
  loading.value = false;
}

// Category visibility, persisted app-wide and shared with the config popover.
const { prefs } = useViewPrefs<RecipeItemsPrefs>(
  RECIPE_ITEMS_PREFS_KEY,
  RECIPE_ITEM_SECTION_DEFAULTS,
);

const knownDuplicates = computed(() =>
  recipeItems.value.filter((i) => i.all_known),
);
const hiddenKnownIdSet = computed(() => new Set(hiddenItemIds.value));
const visibleKnownDuplicates = computed(() =>
  knownDuplicates.value.filter((i) => !hiddenKnownIdSet.value.has(i.item_id)),
);
const hiddenKnownCount = computed(
  () => knownDuplicates.value.length - visibleKnownDuplicates.value.length,
);
const readyToLearn = computed(() =>
  recipeItems.value.filter((i) => !i.all_known && i.meets_requirements),
);
const notYetLearnable = computed(() =>
  recipeItems.value.filter((i) => !i.all_known && !i.meets_requirements),
);

const restoreButton = ref<HTMLButtonElement | null>(null);
const retryButton = ref<HTMLButtonElement | null>(null);
const loadRetryButton = ref<HTMLButtonElement | null>(null);

// A load failure lands focus on its Retry control (same outside-widget
// guard as the save-settle focus path).
watch(loadError, (err) => {
  if (!err) return;
  pendingFocus = null;
  void nextTick(() => focusControl(loadRetryButton.value));
});
const widgetRoot = ref<HTMLDivElement | null>(null);

/** Don't steal focus from a control outside this widget when settling a write. */
function focusControl(el: HTMLElement | null) {
  const active = document.activeElement as HTMLElement | null;
  if (
    active &&
    active !== document.body &&
    !widgetRoot.value?.contains(active)
  ) {
    return;
  }
  el?.focus();
}

function isCurrentIdentity(identity: Identity): boolean {
  // Value comparison only: loadSeq measures load freshness, not write validity.
  // A reload starting mid-write must not neuter revert/error handling.
  return (
    loadedIdentity.value !== null &&
    identityKey(loadedIdentity.value) === identityKey(identity) &&
    settings.settings.activeCharacterName === identity.character &&
    settings.settings.activeServerName === identity.server
  );
}

async function persistHiddenIds(
  identity: Identity,
  ids: number[],
  writeSeq: number,
  previousIds: number[],
  persistedOpIds: readonly number[],
) {
  if (!isCurrentIdentity(identity)) return;
  try {
    await invoke("set_hidden_recipe_item_ids", {
      characterName: identity.character,
      serverName: identity.server,
      itemIds: ids,
    });
  } catch (e) {
    console.error("[RecipeItemsWidget] Failed to save hidden items:", e);
    // Only the current write may surface/revert — an older failure must not
    // roll back a newer optimistic click.
    const stillCurrent = () =>
      writeSeq === hiddenWriteSeq && isCurrentIdentity(identity);
    if (stillCurrent()) {
      // Revert to DB truth, not the pre-click snapshot, which can itself hold
      // optimistic ids from an earlier write that never persisted. The failed
      // ops stay in pendingHiddenOps in order; Retry (or the next write)
      // rebases them on these reverted live ids.
      try {
        const persisted = await invoke<number[]>("get_hidden_recipe_item_ids", {
          characterName: identity.character,
          serverName: identity.server,
        });
        if (stillCurrent()) hiddenItemIds.value = normalizeHiddenIds(persisted);
      } catch {
        if (stillCurrent()) hiddenItemIds.value = previousIds;
      }
      // The revert fetch can span a character switch — recheck before leaving
      // a stale Retry that would apply old ops to the new character's ids.
      if (stillCurrent()) {
        saveError.value = `Could not save hidden items: ${e instanceof Error ? e.message : String(e)}`;
        // The Show-all button may have just unmounted on the revert; queue
        // focus for the retry control once `saving` clears (it is disabled now).
        if (stillCurrent()) pendingFocus = "retry";
      }
    }
    return;
  }
  // A switch/reload or a newer click during the stalled write must not have
  // its ids replaced by this older response.
  if (writeSeq !== hiddenWriteSeq || !isCurrentIdentity(identity)) return;
  ++hiddenCommitSeq; // a snapshot read before this commit must not land after it
  hiddenItemIds.value = ids;
  // Remove exactly the queued entries this write's ids included; entries from
  // a newer click cannot exist here (that click bumps hiddenWriteSeq and makes
  // this write stale above), so anything left is unpersisted intent.
  pendingHiddenOps = removePendingOps(pendingHiddenOps, persistedOpIds);
  if (pendingOpsForKey(pendingHiddenOps, identityKey(identity)).length === 0) {
    saveError.value = "";
    pendingFocus = "restore";
  } else {
    pendingFocus = "retry";
  }
}

/** Optimistic update + serialized writes: the Rust setter replaces all ids. */
function queueHiddenIdsUpdate(
  identity: Identity,
  nextIds: number[],
  persistedOpIds: readonly number[],
) {
  const writeSeq = ++hiddenWriteSeq;
  const previousIds = hiddenItemIds.value;
  hiddenItemIds.value = nextIds;
  saving.value = true;
  // An unresolved failure stays visible until a write actually succeeds.
  // The tail link owns the busy flag: a superseded write must not clear a
  // newer write's busy state, but the last queued write always releases it
  // (identity invalidation included), and a rejected link must never poison
  // the chain for later writes.
  // Compare against the catch-wrapped tail actually stored in the chain:
  // link.catch() returns a new promise, so comparing against the raw link
  // would never match and the busy flag would strand.
  let tail: Promise<void>;
  const link = hiddenWriteChain.then(async () => {
    try {
      if (writeSeq !== hiddenWriteSeq) return; // superseded by a later click
      await persistHiddenIds(
        identity,
        nextIds,
        writeSeq,
        previousIds,
        persistedOpIds,
      );
    } finally {
      if (hiddenWriteChain === tail || !loadedIdentity.value) {
        saving.value = false;
      }
    }
  });
  tail = link.catch((e) => {
    console.error(
      "[RecipeItemsWidget] hidden-id write failed unexpectedly:",
      e,
    );
    if (writeSeq === hiddenWriteSeq) {
      saveError.value = `Could not save hidden items: ${
        e instanceof Error ? e.message : String(e)
      }`;
    }
  });
  hiddenWriteChain = tail;
}

/**
 * Fold pending intents onto live ids in order before applying a new user op,
 * so a write after a revert still carries earlier failed ops. Ops are
 * idempotent, so reapplying them when live ids already include them is safe.
 */
function queueUserHiddenOp(identity: Identity, op: HiddenIdsOp) {
  const key = identityKey(identity);
  const baseIds = applyPendingOps(hiddenItemIds.value, pendingHiddenOps, key);
  const nextIds = applyHiddenOp(baseIds, op);
  pendingHiddenOps = appendPendingOp(pendingHiddenOps, key, op);
  queueHiddenIdsUpdate(
    identity,
    nextIds,
    pendingEntryIdsForKey(pendingHiddenOps, key),
  );
}

/**
 * Rebase every pending op for the current identity onto the live ids, never a
 * stale snapshot, and queue one write persisting the combined result. Pending
 * entries stay queued until that write succeeds; a failure leaves them in
 * order for the next retry (or the next user write, which folds them in).
 */
function retryHiddenSave() {
  const identity = loadedIdentity.value;
  if (!identity) return;
  const key = identityKey(identity);
  if (pendingOpsForKey(pendingHiddenOps, key).length === 0) return;
  const plan = rebasePendingOps(pendingHiddenOps, key, hiddenItemIds.value);
  saveError.value = "";
  queueHiddenIdsUpdate(identity, plan.ids, plan.entryIds);
}

function hideKnownItem(itemId: number) {
  const identity = loadedIdentity.value;
  if (!identity || hiddenItemIds.value.includes(itemId)) return;
  queueUserHiddenOp(identity, { kind: "hide", itemId });
  // Focus waits for the write: on failure the optimistic row is reverted and
  // the Show-all button unmounts, so focusing it here would lose focus.
}

function restoreHiddenKnown() {
  const identity = loadedIdentity.value;
  if (!identity) return;
  queueUserHiddenOp(identity, { kind: "restore" });
  pendingFocus = "restore";
}

async function load(showLoading = true) {
  const characterName = settings.settings.activeCharacterName;
  const serverName = settings.settings.activeServerName;
  if (!characterName || !serverName) {
    clearHiddenState();
    return;
  }

  let identityChanged = false;
  if (
    loadedIdentity.value &&
    identityKey(loadedIdentity.value) !==
      identityKey({ character: characterName, server: serverName })
  ) {
    const ownedFocus = !!widgetRoot.value?.contains(document.activeElement);
    clearHiddenState();
    identityChanged = true;
    if (ownedFocus) pendingFocus = "switch";
  }
  const seq = ++loadSeq;
  const writeSeqAtLoad = hiddenWriteSeq;
  const commitSeqAtLoad = hiddenCommitSeq;

  // An identity switch must never show the previous character's rows or
  // briefly fall through to the empty state: clearHiddenState() cleared the
  // rows, so force the skeleton even for a debounced (showLoading=false) load.
  if (showLoading || identityChanged) {
    loading.value = true;
    // Clear a prior failure so an identical-message failure re-fires the
    // loadError watch (focus) instead of a no-op same-string assignment.
    loadError.value = "";
  }
  try {
    const identity: Identity = { character: characterName, server: serverName };
    // One snapshot: items and hidden ids are read together in the backend.
    const payload = await invoke<RecipeItemsPayload>(
      "find_recipe_items_in_inventory",
      { characterName, serverName },
    );
    // The character may have switched while the command was in flight.
    if (
      seq !== loadSeq ||
      settings.settings.activeCharacterName !== characterName ||
      settings.settings.activeServerName !== serverName
    ) {
      return;
    }
    loadedIdentity.value = identity;
    // A hide/restore clicked during the reload already owns the ids; the
    // snapshot fetched before that click must not overwrite it.
    if (
      writeSeqAtLoad === hiddenWriteSeq &&
      commitSeqAtLoad === hiddenCommitSeq
    ) {
      hiddenItemIds.value = normalizeHiddenIds(payload.hidden_item_ids);
    }
    recipeItems.value = payload.items;
    loadError.value = "";
  } catch (e) {
    if (seq === loadSeq) {
      loadError.value = `Could not load recipe items: ${e instanceof Error ? e.message : String(e)}`;
      console.error("[RecipeItemsWidget] Failed to load:", e);
    }
  } finally {
    if (seq === loadSeq) loading.value = false;
  }
}

async function loadVaultLabels() {
  vaultLabelLoading.value = true;
  try {
    const zones = await gameData.getStorageVaultZones();
    vaultLabels.value = buildRecipeVaultLabels(zones);
    vaultLabelError.value = "";
  } catch (e) {
    vaultLabelError.value = `Could not load storage vault names; showing raw vault keys: ${e instanceof Error ? e.message : String(e)}`;
    console.warn("[RecipeItemsWidget] Failed to load vault names:", e);
  } finally {
    vaultLabelLoading.value = false;
  }
  if (vaultLabelError.value) {
    await nextTick();
    focusControl(vaultLabelRetryButton.value);
  }
}

onMounted(() => {
  void load(true);
  void loadVaultLabels();
});

// Debounced reload when inventory contents change — avoids flashing on every
// single item event. The fingerprint includes stack counts so a stack-only
// change also refreshes the list; no deep watch of the whole arrays.
const inventoryFingerprint = computed(() =>
  Object.entries(gameState.inventoryItemCounts)
    .map(([name, count]) => `${name}:${count}`)
    .sort()
    .join("\0"),
);
const storageFingerprint = computed(() =>
  buildRecipeStorageFingerprint(gameState.storage),
);

let reloadTimer: ReturnType<typeof setTimeout> | undefined;
function scheduleReload() {
  clearTimeout(reloadTimer);
  reloadTimer = setTimeout(() => load(false), 500);
}

watch(inventoryFingerprint, scheduleReload);
watch(storageFingerprint, scheduleReload);

// A character/server switch is synchronous; the inventory fingerprint reload is
// debounced. Drop the previous character's rows and invalidate any in-flight
// response immediately, then start the new identity's load right away so the
// widget renders its skeleton instead of flashing the empty state while the
// debounce (or the new session's inventory reload) is pending.
watch(
  [
    () => settings.settings.activeCharacterName,
    () => settings.settings.activeServerName,
  ],
  () => {
    const ownedFocus = !!widgetRoot.value?.contains(document.activeElement);
    clearHiddenState();
    clearTimeout(reloadTimer);
    const character = settings.settings.activeCharacterName;
    const server = settings.settings.activeServerName;
    if (character && server && ownedFocus) pendingFocus = "switch";
    void load(true);
  },
);

onUnmounted(() => clearTimeout(reloadTimer));
</script>
