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
    <p
      v-if="prefsWarning"
      class="mt-1 text-[11px] text-amber-400"
      role="status"
    >
      {{ prefsWarning }}
    </p>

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
            @keydown.enter="addCharacter"
          />
          <div class="flex gap-2">
            <input
              v-model="newServer"
              placeholder="Server"
              list="server-suggestions"
              class="input flex-1 text-sm"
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
import { ref, computed, onMounted, onUnmounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useSettingsStore } from "../stores/settingsStore";
import { useGameStateStore } from "../stores/gameStateStore";
import { useCharacterStore } from "../stores/characterStore";
import {
  prepareRecipeItemsPrefsSync,
  completeRecipeItemsPrefsSync,
  recipeItemsPrefsKey,
} from "../composables/recipeItemsPrefs";
import type { UserCharacter } from "../stores/startupStore";

defineProps<{
  isActive: boolean;
}>();

// Structured backend prefixes, not a substring match on interpolated names.
const isCommittedFailure = (message: string): boolean =>
  /^(database .* committed|rename was already committed)/i.test(message);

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

async function loadCharacters() {
  try {
    characters.value = await invoke<UserCharacter[]>("get_user_characters");
    serverList.value = await invoke<string[]>("get_server_list");
  } catch (e) {
    console.error("Failed to load characters:", e);
  }
}

async function toggleDropdown() {
  if (open.value) {
    open.value = false;
    return;
  }
  deleteTarget.value = null;
  showAdd.value = false;
  await loadCharacters();
  open.value = true;
}

async function switchTo(char: UserCharacter) {
  if (prefsBusy.value) return;
  if (isSelected(char)) {
    open.value = false;
    return;
  }

  await invoke("set_active_character", {
    characterName: char.character_name,
    serverName: char.server_name,
  });

  settingsStore.settings.activeCharacterName = char.character_name;
  settingsStore.settings.activeServerName = char.server_name;

  // Clear session-scoped state synchronously under the new identity so no
  // stale rows from the previous character render while the reloads run.
  // The async re-seed stays after the awaits below. Both live on the game
  // state store, shared with the character-login listener.
  gameStateStore.clearSessionForCharacter();

  await gameStateStore.loadAll();
  characterStore.initForActiveCharacter();
  await gameStateStore.reloadCombatAndDeathsForCharacter();

  open.value = false;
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
  let prepared = false;
  let succeeded = false;
  let dbCommitted = false;
  let stillActive = false;
  try {
    await prepareRecipeItemsPrefsSync([
      { character: char.character_name, server: char.server_name },
    ]);
    prepared = true;
    await invoke("delete_character", {
      characterName: char.character_name,
      serverName: char.server_name,
    });
    succeeded = true;
    // Clear the deleted identity BEFORE complete: a resumed save must not
    // persist it. Re-check after the await so a login/switch wins.
    stillActive = isSelected(char);
    if (stillActive) {
      settingsStore.settings.activeCharacterName = null;
      settingsStore.settings.activeServerName = null;
    }
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    if (isCommittedFailure(message)) {
      dbCommitted = true;
      stillActive = isSelected(char);
      // Applied after the finally reload, guarded by stillActive.
      prefsWarning.value = `Deleted in the database, but settings cleanup failed: ${message}`;
    } else {
      prefsWarning.value = `Delete failed: ${message}`;
    }
  } finally {
    const warning = prepared
      ? await completeRecipeItemsPrefsSync([
          { character: char.character_name, server: char.server_name },
        ])
      : null;
    if (warning && succeeded) {
      prefsWarning.value = `Deleted, but view preferences could not be refreshed: ${warning} — restart the app to clear hidden-item state.`;
    }
  }
  // The finally reload may have synced a login/switch. Only clear when the
  // active identity is still the deleted character (or already cleared).
  // Recheck the live identity (name + server), not the catch-time snapshot.
  const activeIsDeleted =
    isSelected(char) ||
    (!settingsStore.settings.activeCharacterName &&
      !settingsStore.settings.activeServerName);
  if (dbCommitted && activeIsDeleted) {
    settingsStore.settings.activeCharacterName = null;
    settingsStore.settings.activeServerName = null;
  }
  if (!succeeded && !dbCommitted) {
    prefsBusy.value = false;
    return;
  }

  deleteTarget.value = null;
  // Deleted character's rows are gone from both report tables — clear both
  // cross-character caches so tooltips/search don't show a ghost. Bump
  // generations so an in-flight load started before the delete drops its
  // stale result instead of repopulating the ghost.
  characterStore.allCharacterItems = [];
  characterStore.allCharacterItemsLoaded = false;
  characterStore.allCharacterItemsGeneration++;
  characterStore.allCharacterWorkOrders = [];
  characterStore.allCharacterWorkOrdersLoaded = false;
  characterStore.allCharacterWorkOrdersGeneration++;
  // The deleted character's session state is gone with its rows; the generation
  // bump drops any in-flight loadDeaths for it. The reload cleared the active
  // identity for a deleted active character.
  // A login during completion would have installed a different one; only clear
  // the deleted character's session when no replacement identity appeared.
  if (stillActive && !settingsStore.settings.activeCharacterName) {
    gameStateStore.clearSessionForCharacter();
  }
  // Reopen the picker
  await loadCharacters();
  open.value = true;
  prefsBusy.value = false;
}

async function addCharacter() {
  const name = newName.value.trim();
  const server = newServer.value.trim();
  if (!name || !server || prefsBusy.value) return;
  prefsBusy.value = true;

  const previous = {
    character: settingsStore.settings.activeCharacterName,
    server: settingsStore.settings.activeServerName,
  };
  prefsWarning.value = "";
  let prepared = false;
  let succeeded = false;
  let dbCommitted = false;
  let prefsFailed = false;
  try {
    await prepareRecipeItemsPrefsSync([{ character: name, server }]);
    prepared = true;
    await invoke("save_user_character", {
      characterName: name,
      serverName: server,
      source: "manual",
    });
    // Backend switch happens inside the gated window; complete's reload then
    // syncs the frontend identity.
    await invoke("set_active_character", {
      characterName: name,
      serverName: server,
    });
    succeeded = true;
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    if (isCommittedFailure(message)) {
      dbCommitted = true;
      // Compensation is applied after the finally reload, which would
      // otherwise restore the stale backend identity.
      prefsWarning.value = `Added in the database, but settings could not be updated: ${message}`;
    } else {
      prefsWarning.value = `Add failed: ${message}`;
    }
  } finally {
    const warning = prepared
      ? await completeRecipeItemsPrefsSync(
          [{ character: name, server }],
          succeeded || dbCommitted
            ? recipeItemsPrefsKey(name, server)
            : undefined,
        )
      : null;
    if (warning && succeeded) {
      prefsFailed = true;
      prefsWarning.value = `Added, but view preferences could not be refreshed: ${warning} — restart the app to clear hidden-item state.`;
    }
  }
  // A failed reload did not sync the backend identity; compensate under both
  // the committed-failure and succeeded-but-reload-failed paths.
  // Old-or-new exact pairs (plus a cleared identity), mirroring rename/delete.
  // A normal alt-add starts with a pre-existing active character, which must
  // also be eligible for compensation when the reload failed.
  const activeIsAdded =
    (settingsStore.settings.activeCharacterName === null &&
      settingsStore.settings.activeServerName === null) ||
    (settingsStore.settings.activeCharacterName === name &&
      settingsStore.settings.activeServerName === server) ||
    ((previous.character !== null || previous.server !== null) &&
      settingsStore.settings.activeCharacterName === previous.character &&
      settingsStore.settings.activeServerName === previous.server);
  if ((dbCommitted || (succeeded && prefsFailed)) && activeIsAdded) {
    settingsStore.settings.activeCharacterName = name;
    settingsStore.settings.activeServerName = server;
  }
  if (!succeeded && !dbCommitted) {
    prefsBusy.value = false;
    return;
  }

  // The reload above already synced the backend's active identity — no
  // post-completion mutation that could replay a pre-op identity.
  newName.value = "";
  newServer.value = "";
  showAdd.value = false;

  // Same split as switchTo: clear synchronously under the new identity, then
  // re-seed after the awaits.
  gameStateStore.clearSessionForCharacter();

  await gameStateStore.loadAll();
  characterStore.initForActiveCharacter();
  await gameStateStore.reloadCombatAndDeathsForCharacter();

  open.value = false;
  prefsBusy.value = false;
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
