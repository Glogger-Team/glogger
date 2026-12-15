<template>
  <div class="flex flex-col gap-3 text-sm">
    <SkeletonLoader v-if="loading" variant="text" :lines="4" />

    <EmptyState
      v-else-if="recipeItems.length === 0"
      variant="compact"
      primary="No recipe items found."
      secondary="Recipe scrolls and skill books will appear here when detected in your inventory."
    />

    <template v-else>
      <!-- Known duplicates (safe to sell/trade) — collapsible, with per-item keep/hide -->
      <div v-if="knownDuplicates.length > 0">
        <h3 class="section-heading mb-1.5">
          <button
            ref="headingButton"
            type="button"
            class="w-full flex items-center gap-1 text-left cursor-pointer select-none hover:text-text-primary"
            :aria-expanded="!knownCollapsed"
            aria-controls="known-items-list"
            @click="toggleKnownCollapsed"
          >
            <span
              class="text-[10px] text-text-dim w-3 inline-block"
              aria-hidden="true"
              >{{ knownCollapsed ? "▶" : "▼" }}</span
            >
            Already Known ({{ visibleKnownDuplicates.length }})
          </button>
        </h3>
        <div v-show="!knownCollapsed">
          <div
            id="known-items-list"
            class="flex flex-col gap-0.5 overflow-y-auto max-h-40 pr-1"
          >
            <div
              v-for="item in visibleKnownDuplicates"
              :key="item.item_id"
              class="flex items-center gap-2 py-1 px-2 rounded text-xs hover:bg-surface-elevated/50"
            >
              <ItemInline :reference="item.item_name" />
              <span
                v-if="item.stack_size > 1"
                class="text-text-muted font-mono shrink-0"
              >
                x{{ item.stack_size }}
              </span>
              <button
                type="button"
                class="ml-auto text-text-dim hover:text-text-primary cursor-pointer shrink-0 text-[11px]"
                :title="`Hide ${item.item_name} from this list`"
                :aria-label="`Hide ${item.item_name} from Already Known`"
                @click="hideKnownItem(item.item_id)"
              >
                hide
              </button>
              <span class="text-green-400 text-xs shrink-0">safe to sell</span>
            </div>
          </div>
        </div>
        <button
          v-if="hiddenKnownCount > 0"
          ref="restoreButton"
          type="button"
          class="mt-1 text-[11px] text-text-dim hover:text-accent-blue cursor-pointer"
          aria-label="Show all hidden Already Known items"
          @click="restoreHiddenKnown"
        >
          {{ hiddenKnownCount }} hidden · Show all
        </button>
      </div>

      <!-- Ready to learn (meets requirements, not yet known) -->
      <div v-if="readyToLearn.length > 0">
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
            <span class="ml-auto text-accent-blue text-xs shrink-0"
              >can learn</span
            >
          </div>
        </div>
      </div>

      <!-- Not yet learnable (missing skill requirements) -->
      <div v-if="notYetLearnable.length > 0">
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
        in inventory
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted, watch, nextTick } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useSettingsStore } from "../../../stores/settingsStore";
import { useGameStateStore } from "../../../stores/gameStateStore";
import { useViewPrefs } from "../../../composables/useViewPrefs";
import {
  getRecipeHiddenPrefs,
  onRecipeHiddenPrefsEvicted,
  recipeItemsPrefsKey,
} from "../../../composables/recipeItemsPrefs";
import EmptyState from "../../Shared/EmptyState.vue";
import SkeletonLoader from "../../Shared/SkeletonLoader.vue";
import ItemInline from "../../Shared/Item/ItemInline.vue";

interface UnmetRequirement {
  skill_name: string;
  required: number;
  current: number;
}

interface RecipeItemMatch {
  item_id: number;
  item_name: string;
  icon_id: number | null;
  stack_size: number;
  bestow_recipe_keys: string[];
  bestow_recipe_names: string[];
  all_known: boolean;
  meets_requirements: boolean;
  unmet_requirements: UnmetRequirement[];
}

interface KnownSectionPrefs {
  [key: string]: unknown;
  collapsed: boolean;
}

interface Identity {
  character: string;
  server: string;
}

// useViewPrefs merges stored JSON without validating it, so a hand-edited or
// corrupted settings file can put a non-array / non-number value here. Clamp it
// to number[] before it reaches `new Set(...)` during render (same shape as the
// useTurnInPlannerPrefs validation).
function normalizeHiddenIds(value: unknown): number[] {
  if (!Array.isArray(value)) return [];
  return value.filter(
    (v): v is number => typeof v === "number" && Number.isFinite(v),
  );
}

const settings = useSettingsStore();
const gameState = useGameStateStore();
const recipeItems = ref<RecipeItemMatch[]>([]);
const loading = ref(false);
// Identity that produced the rows currently in `recipeItems`. Hides are bound to
// THIS identity, never the live settings identity, so a click during a character
// switch cannot write a row's item_id under the new character.
const loadedIdentity = ref<Identity | null>(null);
let loadSeq = 0;

// Collapsed state of the "Already Known" section, persisted app-wide.
const { prefs: sectionPrefs, update: updateSectionPrefs } =
  useViewPrefs<KnownSectionPrefs>("dashboard.recipe-items-known", {
    collapsed: false,
  });
const knownCollapsed = computed({
  get: () =>
    typeof sectionPrefs.value.collapsed === "boolean"
      ? sectionPrefs.value.collapsed
      : false,
  set: (collapsed: boolean) => updateSectionPrefs({ collapsed }),
});
function toggleKnownCollapsed() {
  knownCollapsed.value = !knownCollapsed.value;
}

// Hidden ("kept on purpose") items are persisted per character. The shared
// module owns the ref cache so rename/delete can evict it; this generation makes
// the computed re-resolve even when the evicted identity is loaded again.
const prefsGeneration = ref(0);
const stopEvictionListener = onRecipeHiddenPrefsEvicted(() => {
  prefsGeneration.value++;
});
const hiddenPrefs = computed(() => {
  prefsGeneration.value;
  const id = loadedIdentity.value;
  return id ? getRecipeHiddenPrefs(id.character, id.server) : null;
});
const hiddenItemIds = computed((): number[] => {
  const entry = hiddenPrefs.value;
  return entry ? normalizeHiddenIds(entry.prefs.value.hiddenItemIds) : [];
});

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
const headingButton = ref<HTMLButtonElement | null>(null);

// Writes take the identity explicitly. The guard is belt-and-braces: every
// caller passes `loadedIdentity.value`, and the watcher/seq checks already keep
// visible rows aligned with that identity, but a future caller cannot silently
// write another identity's key.
function writeHiddenIds(identity: Identity | null, ids: number[]) {
  if (!identity || loadedIdentity.value !== identity) return;
  getRecipeHiddenPrefs(identity.character, identity.server).update({
    hiddenItemIds: ids,
  });
}
function hideKnownItem(itemId: number) {
  const identity = loadedIdentity.value;
  if (!identity) return;
  const ids = hiddenItemIds.value;
  if (ids.includes(itemId)) return;
  writeHiddenIds(identity, [...ids, itemId]);
  // The row is about to disappear; keep keyboard focus on the restore action.
  void nextTick(() => restoreButton.value?.focus());
}
function restoreHiddenKnown() {
  writeHiddenIds(loadedIdentity.value, []);
  // The restore button unmounts; hand focus back to the section heading.
  void nextTick(() => headingButton.value?.focus());
}

async function load(showLoading = true) {
  const characterName = settings.settings.activeCharacterName;
  const serverName = settings.settings.activeServerName;
  if (!characterName || !serverName) {
    ++loadSeq;
    recipeItems.value = [];
    loadedIdentity.value = null;
    loading.value = false;
    return;
  }

  // Drop rows left over from a different identity before doing any work, and
  // give this load a sequence so an in-flight response can be discarded.
  if (
    loadedIdentity.value &&
    recipeItemsPrefsKey(
      loadedIdentity.value.character,
      loadedIdentity.value.server,
    ) !== recipeItemsPrefsKey(characterName, serverName)
  ) {
    recipeItems.value = [];
    loadedIdentity.value = null;
  }
  const seq = ++loadSeq;

  if (showLoading) loading.value = true;
  try {
    const rows = await invoke<RecipeItemMatch[]>(
      "find_recipe_items_in_inventory",
      {
        characterName,
        serverName,
      },
    );
    // The character may have switched while the command was in flight. Never
    // commit rows or binds for an identity that is no longer active (and never
    // let a superseded load resolve after a newer one).
    if (
      seq !== loadSeq ||
      settings.settings.activeCharacterName !== characterName ||
      settings.settings.activeServerName !== serverName
    ) {
      return;
    }
    const identity: Identity = { character: characterName, server: serverName };
    const entry = getRecipeHiddenPrefs(identity.character, identity.server);
    const stored = entry.prefs.value.hiddenItemIds;
    const normalized = normalizeHiddenIds(stored);
    // An empty successful row set is not proof that an item is gone — it can be
    // a partially loaded inventory. Never persist a wipe on that signal.
    if (rows.length > 0) {
      const presentIds = new Set(rows.map((row) => row.item_id));
      const pruned = normalized.filter((id) => presentIds.has(id));
      if (!Array.isArray(stored) || pruned.length !== normalized.length) {
        entry.update({ hiddenItemIds: pruned });
      }
    } else if (!Array.isArray(stored)) {
      entry.update({ hiddenItemIds: [] });
    }
    loadedIdentity.value = identity;
    recipeItems.value = rows;
  } catch (e) {
    console.error("[RecipeItemsWidget] Failed to load:", e);
  } finally {
    if (seq === loadSeq) loading.value = false;
  }
}

onMounted(load);

// Debounced reload when inventory contents change — avoids flashing on every
// single item event.  The fingerprint includes stack counts so a stack-only
// change also refreshes the list; no deep watch of the whole arrays.
const inventoryFingerprint = computed(() =>
  Object.entries(gameState.inventoryItemCounts)
    .map(([name, count]) => `${name}:${count}`)
    .sort()
    .join("\0"),
);
const storageFingerprint = computed(() =>
  gameState.storage
    .map((s) => `${s.item_name}:${s.stack_size}`)
    .sort()
    .join("\0"),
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
// response immediately so no stale row can be displayed or clicked meanwhile.
watch(
  [
    () => settings.settings.activeCharacterName,
    () => settings.settings.activeServerName,
  ],
  () => {
    ++loadSeq;
    recipeItems.value = [];
    loadedIdentity.value = null;
    loading.value = false;
    scheduleReload();
  },
);

onUnmounted(() => {
  clearTimeout(reloadTimer);
  stopEvictionListener();
});
</script>
