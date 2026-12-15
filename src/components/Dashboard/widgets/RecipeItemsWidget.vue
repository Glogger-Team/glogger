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

const LEGACY_PREFIX = "dashboard.recipe-items-known.hidden:";

function identityKey(id: Identity): string {
  return `${id.character}@${id.server}`;
}

/** Mirrors Rust's `escape_identity_part`: escape '%' first, then '@'. */
function escapeIdentityPart(value: string): string {
  return value.replace(/%/g, "%25").replace(/@/g, "%40");
}

/**
 * Both on-disk key shapes this feature ever wrote for ONE identity: the original
 * raw key and the later escaped key. Never match other identities' keys.
 */
function legacyKeysFor(id: Identity): string[] {
  const escaped = `${LEGACY_PREFIX}${escapeIdentityPart(id.character)}@${escapeIdentityPart(id.server)}`;
  const raw = `${LEGACY_PREFIX}${id.character}@${id.server}`;
  return escaped === raw ? [escaped] : [escaped, raw];
}

function normalizeHiddenIds(value: unknown): number[] {
  if (!Array.isArray(value)) return [];
  return value.filter(
    (v): v is number => typeof v === "number" && Number.isFinite(v),
  );
}

const settings = useSettingsStore();
const gameState = useGameStateStore();
const recipeItems = ref<RecipeItemMatch[]>([]);
const hiddenItemIds = ref<number[]>([]);
const loading = ref(false);
const loadedIdentity = ref<Identity | null>(null);
let loadSeq = 0;
// Per-identity: migrating Bob must not consume Alice's still-legacy keys.
const migratedLegacyIdentities = new Set<string>();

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

async function persistHiddenIds(identity: Identity, ids: number[]) {
  if (!identity || loadedIdentity.value !== identity) return;
  try {
    await invoke("set_hidden_recipe_item_ids", {
      characterName: identity.character,
      serverName: identity.server,
      itemIds: ids,
    });
    hiddenItemIds.value = ids;
  } catch (e) {
    console.error("[RecipeItemsWidget] Failed to save hidden items:", e);
  }
}

function hideKnownItem(itemId: number) {
  const identity = loadedIdentity.value;
  if (!identity) return;
  const ids = hiddenItemIds.value;
  if (ids.includes(itemId)) return;
  void persistHiddenIds(identity, [...ids, itemId]);
  void nextTick(() => restoreButton.value?.focus());
}

function restoreHiddenKnown() {
  const identity = loadedIdentity.value;
  if (identity) void persistHiddenIds(identity, []);
  void nextTick(() => headingButton.value?.focus());
}

/**
 * Move THIS identity's legacy settings.json hidden keys into the SQLite table.
 * Idempotent per identity; other identities' keys survive for their own load.
 */
async function migrateLegacyHidden(identity: Identity) {
  const migratedKey = identityKey(identity);
  if (migratedLegacyIdentities.has(migratedKey)) return;
  migratedLegacyIdentities.add(migratedKey);
  const prefs = settings.settings.viewPreferences ?? {};
  const keys = legacyKeysFor(identity).filter((key) => key in prefs);
  if (keys.length === 0) return;
  const ids = keys.flatMap((key) =>
    normalizeHiddenIds(
      (prefs[key] as { hiddenItemIds?: unknown })?.hiddenItemIds,
    ),
  );
  try {
    await invoke("migrate_legacy_hidden_recipe_items", {
      characterName: identity.character,
      serverName: identity.server,
      itemIds: ids,
    });
    // Re-read after the await so a concurrent settings change isn't clobbered.
    // Delete only the keys selected above — never another identity's keys.
    const remaining = { ...(settings.settings.viewPreferences ?? {}) };
    for (const key of keys) delete remaining[key];
    await settings.updateSettings({ viewPreferences: remaining });
  } catch (e) {
    console.error("[RecipeItemsWidget] Legacy hidden-id migration failed:", e);
  }
}

async function load(showLoading = true) {
  const characterName = settings.settings.activeCharacterName;
  const serverName = settings.settings.activeServerName;
  if (!characterName || !serverName) {
    ++loadSeq;
    recipeItems.value = [];
    hiddenItemIds.value = [];
    loadedIdentity.value = null;
    loading.value = false;
    return;
  }

  if (
    loadedIdentity.value &&
    identityKey(loadedIdentity.value) !== `${characterName}@${serverName}`
  ) {
    recipeItems.value = [];
    hiddenItemIds.value = [];
    loadedIdentity.value = null;
  }
  const seq = ++loadSeq;

  if (showLoading) loading.value = true;
  try {
    const identity: Identity = { character: characterName, server: serverName };
    await migrateLegacyHidden(identity);
    const [rows, ids] = await Promise.all([
      invoke<RecipeItemMatch[]>("find_recipe_items_in_inventory", {
        characterName,
        serverName,
      }),
      invoke<number[]>("get_hidden_recipe_item_ids", {
        characterName,
        serverName,
      }),
    ]);
    // The character may have switched while the commands were in flight.
    if (
      seq !== loadSeq ||
      settings.settings.activeCharacterName !== characterName ||
      settings.settings.activeServerName !== serverName
    ) {
      return;
    }
    loadedIdentity.value = identity;
    hiddenItemIds.value = normalizeHiddenIds(ids);
    recipeItems.value = rows;
  } catch (e) {
    console.error("[RecipeItemsWidget] Failed to load:", e);
  } finally {
    if (seq === loadSeq) loading.value = false;
  }
}

onMounted(load);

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
    hiddenItemIds.value = [];
    loadedIdentity.value = null;
    loading.value = false;
    scheduleReload();
  },
);

onUnmounted(() => clearTimeout(reloadTimer));
</script>
