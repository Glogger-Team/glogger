<template>
  <div class="relative" ref="containerRef">
    <button
      class="bg-transparent border-none text-text-muted text-xs cursor-pointer rounded transition-all hover:text-text-secondary text-left px-0 py-0"
      :disabled="prefsBusy"
      @click="toggleDropdown"
      title="Switch character"
    >
      <span v-if="activeServer" class="text-text-muted">{{
        activeServer
      }}</span>
      <span v-if="activeServer && activeCharacter" class="text-text-muted">
        —
      </span>
      <span class="text-text-secondary">{{
        activeCharacter ?? "No Character"
      }}</span>
    </button>
    <div
      v-if="prefsWarning"
      class="mt-1 text-[11px] text-amber-400 flex items-center gap-2"
      role="status"
    >
      <span>{{ prefsWarning }}</span>
      <button
        type="button"
        class="underline cursor-pointer rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60"
        @click="retryRefresh"
      >
        Retry refresh
      </button>
    </div>

    <!-- Dropdown -->
    <div
      v-if="open"
      class="absolute left-0 top-full mt-1 w-72 bg-surface-card border border-border-default rounded shadow-lg z-50 overflow-hidden"
    >
      <!-- Character list -->
      <div class="max-h-64 overflow-y-auto">
        <div
          v-for="char in characters"
          :key="`${char.character_name}-${char.server_name}`"
          class="w-full text-left text-sm hover:bg-surface-elevated transition-colors flex items-center justify-between group"
          :class="
            isSelected(char)
              ? 'bg-surface-elevated text-text-primary'
              : 'text-text-secondary'
          "
        >
          <button
            class="flex-1 text-left bg-transparent border-none cursor-pointer text-inherit text-sm px-3 py-2"
            :disabled="prefsBusy"
            @click="switchTo(char)"
          >
            <span class="font-bold">{{ char.character_name }}</span>
            <span class="text-text-muted ml-1.5">{{ char.server_name }}</span>
          </button>
          <button
            v-if="!isSelected(char)"
            class="opacity-0 group-hover:opacity-100 text-text-muted hover:text-red-400 bg-transparent border-none cursor-pointer text-xs px-1 py-2 mr-2 transition-opacity"
            :disabled="prefsBusy"
            title="Delete character"
            @click.stop="confirmDelete(char)"
          >
            ✕
          </button>
        </div>

        <div
          v-if="characters.length === 0"
          class="px-3 py-4 text-text-muted text-sm text-center"
        >
          No characters found
        </div>
      </div>

      <!-- Add character -->
      <div class="border-t border-border-default">
        <div v-if="showAdd" class="p-2 space-y-2">
          <input
            v-model="newName"
            placeholder="Character name"
            class="input w-full text-sm"
            :disabled="prefsBusy"
            @keydown.enter="addCharacter"
          />
          <div class="flex gap-2">
            <input
              v-model="newServer"
              placeholder="Server"
              list="server-suggestions"
              class="input flex-1 text-sm"
              :disabled="prefsBusy"
            />
            <datalist id="server-suggestions">
              <option v-for="s in serverList" :key="s" :value="s" />
            </datalist>
            <button
              class="btn btn-primary text-xs px-2 py-1"
              :disabled="prefsBusy || !newName.trim() || !newServer.trim()"
              @click="addCharacter"
            >
              Add
            </button>
            <button
              class="btn btn-secondary text-xs px-2 py-1"
              :disabled="prefsBusy"
              @click="showAdd = false"
            >
              Cancel
            </button>
          </div>
        </div>
        <button
          v-else
          class="w-full text-left px-3 py-2 text-sm text-text-muted hover:bg-surface-elevated hover:text-text-primary transition-colors"
          :disabled="prefsBusy"
          @click.stop="showAdd = true"
        >
          + Add Character
        </button>
      </div>
    </div>

    <!-- Delete confirmation -->
    <div
      v-if="deleteTarget"
      class="absolute left-0 top-full mt-1 w-72 bg-surface-card border border-border-default rounded shadow-lg z-50 p-4"
    >
      <p class="text-sm text-text-primary mb-3">
        Delete <strong>{{ deleteTarget.character_name }}</strong>
        <span class="text-text-muted">({{ deleteTarget.server_name }})</span>?
      </p>
      <p class="text-xs text-text-muted mb-3">
        All data for this character on this server will be permanently removed.
      </p>
      <div class="flex gap-2 justify-end">
        <button
          class="btn btn-secondary text-xs"
          :disabled="prefsBusy"
          @click="deleteTarget = null"
        >
          Cancel
        </button>
        <button
          class="btn text-xs bg-red-600 hover:bg-red-500 text-white border-none"
          :disabled="prefsBusy"
          @click="doDelete"
        >
          Delete
        </button>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useSettingsStore } from "../stores/settingsStore";
import { useGameStateStore } from "../stores/gameStateStore";
import { useCharacterStore } from "../stores/characterStore";
import type { UserCharacter } from "../stores/startupStore";

defineProps<{
  isActive: boolean;
}>();

// Backend marks a DB op that committed but whose settings follow-up failed.
const isSettingsFollowFailure = (message: string): boolean =>
  message.includes("[settings-follow]");

const settingsStore = useSettingsStore();
const gameStateStore = useGameStateStore();
const characterStore = useCharacterStore();

const open = ref(false);
const showAdd = ref(false);
const newName = ref("");
const newServer = ref("");
const deleteTarget = ref<UserCharacter | null>(null);
const prefsWarning = ref("");
const prefsBusy = ref(false);
const characters = ref<UserCharacter[]>([]);
const serverList = ref<string[]>([]);
const containerRef = ref<HTMLElement | null>(null);

const activeCharacter = computed(
  () => settingsStore.settings.activeCharacterName,
);
const activeServer = computed(() => settingsStore.settings.activeServerName);
function isSelected(char: UserCharacter): boolean {
  return (
    char.character_name === activeCharacter.value &&
    char.server_name === activeServer.value
  );
}

// A login/header switch installs a new identity outside this picker; a stale
// warning about the previous operation must not linger under the new name.
watch([activeCharacter, activeServer], () => {
  prefsWarning.value = "";
});

/** Returns false on failure so post-commit callers can surface a warning. */
async function loadCharacters(): Promise<boolean> {
  try {
    characters.value = await invoke<UserCharacter[]>("get_user_characters");
    serverList.value = await invoke<string[]>("get_server_list");
    return true;
  } catch (e) {
    console.error("Failed to load characters:", e);
    return false;
  }
}

/** Re-seed the session under the current identity; throws on silent loadAll failure. */
async function refreshActiveSession() {
  const loaded = await gameStateStore.loadAll();
  if (!loaded) throw new Error("game state reload did not complete");
  characterStore.initForActiveCharacter();
  await gameStateStore.reloadCombatAndDeathsForCharacter();
}

async function retryRefresh() {
  if (prefsBusy.value) return;
  prefsBusy.value = true;
  prefsWarning.value = "";
  try {
    await refreshActiveSession();
  } catch (e) {
    prefsWarning.value = `Refresh failed: ${e instanceof Error ? e.message : String(e)}`;
  } finally {
    prefsBusy.value = false;
  }
}

async function toggleDropdown() {
  if (open.value) {
    open.value = false;
    return;
  }
  deleteTarget.value = null;
  showAdd.value = false;
  prefsWarning.value = "";
  if (!(await loadCharacters())) {
    prefsWarning.value = "Could not refresh the character list.";
  }
  open.value = true;
}

async function switchTo(char: UserCharacter) {
  if (prefsBusy.value) return;
  if (isSelected(char)) {
    open.value = false;
    // Re-clicking the selected character is the retry path for a failed
    // refresh — closing alone left stale rows under the new identity.
    if (prefsWarning.value) void retryRefresh();
    return;
  }
  prefsBusy.value = true;
  prefsWarning.value = "";
  let backendDone = false;
  try {
    // Flush -> suspend -> commit -> reload identity -> resume. The store now
    // mirrors whatever the backend committed, including a third identity
    // installed mid-await; we never assign our own intent here.
    await settingsStore.runLifecycleInvoke(() =>
      invoke("set_active_character", {
        characterName: char.character_name,
        serverName: char.server_name,
      }),
    );
    backendDone = true;

    gameStateStore.clearSessionForCharacter();
    await refreshActiveSession();

    open.value = false;
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    prefsWarning.value =
      backendDone || isSettingsFollowFailure(message)
        ? `Switched in the database, but follow-up failed: ${message}`
        : `Switch failed: ${message}`;
  } finally {
    prefsBusy.value = false;
  }
}

function confirmDelete(char: UserCharacter) {
  open.value = false;
  deleteTarget.value = char;
}

async function doDelete() {
  if (!deleteTarget.value || prefsBusy.value) return;
  prefsBusy.value = true;

  const char = deleteTarget.value;
  prefsWarning.value = "";
  let backendDone = false;
  // One try/finally spans both phases: an early backend failure must not
  // bypass the only finally that clears prefsBusy.
  try {
    await settingsStore.runLifecycleInvoke(() =>
      invoke("delete_character", {
        characterName: char.character_name,
        serverName: char.server_name,
      }),
    );
    backendDone = true;

    // Clear the deleted identity only if it is still active — a login/switch
    // during the await may have installed a replacement.
    const deletedWasActive = isSelected(char);
    if (deletedWasActive) {
      settingsStore.settings.activeCharacterName = null;
      settingsStore.settings.activeServerName = null;
    }
    deleteTarget.value = null;
    // Rows are gone from both report tables — clear cross-character caches so
    // tooltips/search don't show a ghost, and bump generations so an in-flight
    // load started before the delete drops its stale result.
    characterStore.allCharacterItems = [];
    characterStore.allCharacterItemsLoaded = false;
    characterStore.allCharacterItemsGeneration++;
    characterStore.allCharacterWorkOrders = [];
    characterStore.allCharacterWorkOrdersLoaded = false;
    characterStore.allCharacterWorkOrdersGeneration++;
    if (deletedWasActive) {
      gameStateStore.clearSessionForCharacter();
    }
    if (!(await loadCharacters())) {
      throw new Error("character list reload did not complete");
    }
    open.value = true;
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    prefsWarning.value =
      backendDone || isSettingsFollowFailure(message)
        ? `Deleted in the database, but follow-up failed: ${message}`
        : `Delete failed: ${message}`;
  } finally {
    prefsBusy.value = false;
  }
}

async function addCharacter() {
  const name = newName.value.trim();
  const server = newServer.value.trim();
  if (!name || !server || prefsBusy.value) return;
  prefsBusy.value = true;

  prefsWarning.value = "";
  let backendDone = false;
  // One try/finally spans both phases so a first-phase failure cannot skip
  // the busy-flag clear.
  try {
    await settingsStore.runLifecycleInvoke(async () => {
      await invoke("save_user_character", {
        characterName: name,
        serverName: server,
        source: "manual",
      });
      await invoke("set_active_character", {
        characterName: name,
        serverName: server,
      });
    });
    backendDone = true;

    // The gate reloaded the backend identity; a third identity installed
    // mid-await is already reflected in the store, so no local assignment.
    newName.value = "";
    newServer.value = "";
    showAdd.value = false;

    gameStateStore.clearSessionForCharacter();
    await refreshActiveSession();

    open.value = false;
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    prefsWarning.value =
      backendDone || isSettingsFollowFailure(message)
        ? `Added in the database, but follow-up failed: ${message}`
        : `Add failed: ${message}`;
  } finally {
    prefsBusy.value = false;
  }
}

// Close dropdown on outside click
function handleClickOutside(event: MouseEvent) {
  if (prefsBusy.value) return;
  const container = containerRef.value;
  if (!container) return;
  const target = event.target as Node | null;
  // Detached or non-node targets (post-swap re-dispatch, forwarded events)
  // fail open: never close the picker on them.
  if (!target || !(target instanceof Node) || !document.contains(target))
    return;
  const path =
    typeof event.composedPath === "function" ? event.composedPath() : [];
  // composedPath is a dispatch-time snapshot: immune to the v-else form/button
  // swap removing event.target from the DOM after this event fires.
  const inside =
    path.length > 0 ? path.includes(container) : container.contains(target);
  if (!inside) {
    open.value = false;
    deleteTarget.value = null;
    showAdd.value = false;
  }
}

onMounted(() => {
  document.addEventListener("click", handleClickOutside);
});

onUnmounted(() => {
  document.removeEventListener("click", handleClickOutside);
});
</script>
