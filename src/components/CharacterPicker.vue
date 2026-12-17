<template>
  <div class="relative" ref="containerRef">
    <button
      class="bg-transparent border-none text-text-muted text-xs cursor-pointer rounded transition-all hover:text-text-secondary text-left px-0 py-0"
      :disabled="busy"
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
      v-if="pickerWarning"
      class="mt-1 text-[11px] text-amber-400 flex items-center gap-2"
      role="status"
    >
      <span>{{ pickerWarning }}</span>
      <button
        type="button"
        class="underline cursor-pointer rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60 disabled:opacity-40"
        :disabled="busy"
        @click="retryPickerAction"
      >
        {{ pickerRetryLabel }}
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
            :disabled="busy"
            @click="switchTo(char)"
          >
            <span class="font-bold">{{ char.character_name }}</span>
            <span class="text-text-muted ml-1.5">{{ char.server_name }}</span>
          </button>
          <button
            v-if="!isSelected(char)"
            class="opacity-0 group-hover:opacity-100 text-text-muted hover:text-red-400 bg-transparent border-none cursor-pointer text-xs px-1 py-2 mr-2 transition-opacity"
            :disabled="busy"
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
            :disabled="busy"
            @keydown.enter="addCharacter"
          />
          <div class="flex gap-2">
            <input
              v-model="newServer"
              placeholder="Server"
              list="server-suggestions"
              class="input flex-1 text-sm"
              :disabled="busy"
            />
            <datalist id="server-suggestions">
              <option v-for="s in serverList" :key="s" :value="s" />
            </datalist>
            <button
              class="btn btn-primary text-xs px-2 py-1"
              :disabled="busy || !newName.trim() || !newServer.trim()"
              @click="addCharacter"
            >
              Add
            </button>
            <button
              class="btn btn-secondary text-xs px-2 py-1"
              :disabled="busy"
              @click="showAdd = false"
            >
              Cancel
            </button>
          </div>
        </div>
        <button
          v-else
          class="w-full text-left px-3 py-2 text-sm text-text-muted hover:bg-surface-elevated hover:text-text-primary transition-colors"
          :disabled="busy"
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
          :disabled="busy"
          @click="deleteTarget = null"
        >
          Cancel
        </button>
        <button
          class="btn text-xs bg-red-600 hover:bg-red-500 text-white border-none"
          :disabled="busy"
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
import { useStartupStore, type UserCharacter } from "../stores/startupStore";

defineProps<{
  isActive: boolean;
}>();

const settingsStore = useSettingsStore();
const gameStateStore = useGameStateStore();
const startupStore = useStartupStore();

const open = ref(false);
let dropdownOpenGeneration = 0;
const showAdd = ref(false);
const newName = ref("");
const newServer = ref("");
const deleteTarget = ref<UserCharacter | null>(null);
const listWarning = ref("");
const listBusy = ref(false);
const characters = ref<UserCharacter[]>([]);
const serverList = ref<string[]>([]);
const containerRef = ref<HTMLElement | null>(null);

const activeCharacter = computed(
  () => settingsStore.settings.activeCharacterName,
);
const activeServer = computed(() => settingsStore.settings.activeServerName);

const busy = computed(
  () => startupStore.identityTransition.busy || listBusy.value,
);
const transitionWarning = computed(() => {
  const warning = startupStore.identityTransition.warning;
  return warning && warning.operation !== "rename" ? warning : null;
});
const pickerWarning = computed(
  () => transitionWarning.value?.message || listWarning.value || "",
);
const pickerRetryLabel = computed(() =>
  transitionWarning.value ? "Retry" : "Retry refresh",
);

function isSelected(char: UserCharacter): boolean {
  return (
    char.character_name === activeCharacter.value &&
    char.server_name === activeServer.value
  );
}

// A login/header switch installs a new identity outside this picker; clear a
// stale list-refresh warning. The store clears transition warnings on the same
// identity change.
watch([activeCharacter, activeServer], () => {
  listWarning.value = "";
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

async function retryRefresh() {
  if (busy.value) return;
  listBusy.value = true;
  listWarning.value = "";
  try {
    // Clear stale rows before the awaits: a failed reload must not leave them
    // displayed, matching switch/add/delete.
    gameStateStore.clearSessionForCharacter();
    await settingsStore.reloadFromBackend();
    if (!(await loadCharacters())) {
      throw new Error("character list reload did not complete");
    }
    await startupStore.refreshActiveSession();
  } catch (e) {
    listWarning.value = `Refresh failed: ${e instanceof Error ? e.message : String(e)}`;
  } finally {
    listBusy.value = false;
  }
}

async function retryPickerAction() {
  if (busy.value) return;
  if (listWarning.value && !transitionWarning.value) {
    await retryRefresh();
    return;
  }
  const operation = transitionWarning.value?.operation ?? null;
  listBusy.value = true;
  listWarning.value = "";
  let listRefreshOk = true;
  try {
    const result = await startupStore.retryIdentityTransition();
    if (!result) return;
    if (result.tailStarted && operation === "add") {
      newName.value = "";
      newServer.value = "";
      showAdd.value = false;
    }
    if (result.committed) {
      listRefreshOk = await loadCharacters();
      if (!listRefreshOk) {
        listWarning.value = "Could not refresh the character list.";
      }
    }
    if (operation === "delete" && result.committed) {
      deleteTarget.value = null;
      if (result.tailCompleted) open.value = listRefreshOk;
    } else if (result.tailCompleted) {
      open.value = false;
    }
  } finally {
    listBusy.value = false;
  }
}

async function toggleDropdown() {
  if (open.value) {
    open.value = false;
    return;
  }
  if (busy.value) return;
  deleteTarget.value = null;
  showAdd.value = false;
  const gen = ++dropdownOpenGeneration;
  listBusy.value = true;
  listWarning.value = "";
  try {
    if (!(await loadCharacters())) {
      listWarning.value = "Could not refresh the character list.";
    }
    if (gen === dropdownOpenGeneration) open.value = true;
  } finally {
    listBusy.value = false;
  }
}

async function switchTo(char: UserCharacter) {
  if (busy.value) return;
  if (isSelected(char)) {
    open.value = false;
    // Re-clicking the selected character only retries the non-mutating list
    // refresh. A transition warning retries its original mutation from the
    // explicit Retry button, never from selecting the active row.
    if (listWarning.value && !transitionWarning.value) {
      void retryRefresh();
    }
    return;
  }
  listWarning.value = "";
  const result = await startupStore.switchCharacter(
    char.character_name,
    char.server_name,
  );
  if (result.tailCompleted) open.value = false;
}

function confirmDelete(char: UserCharacter) {
  open.value = false;
  deleteTarget.value = char;
}

async function doDelete() {
  if (!deleteTarget.value || busy.value) return;
  const char = deleteTarget.value;
  listBusy.value = true;
  listWarning.value = "";
  try {
    const result = await startupStore.deleteCharacter(
      char.character_name,
      char.server_name,
    );
    if (!result.committed) return;
    deleteTarget.value = null;
    const listed = await loadCharacters();
    if (!listed && !startupStore.identityTransition.warning) {
      listWarning.value =
        "Deleted in the database, but follow-up failed: character list reload did not complete";
    }
    if (result.tailCompleted) open.value = listed;
  } finally {
    listBusy.value = false;
  }
}

async function addCharacter() {
  const name = newName.value.trim();
  const server = newServer.value.trim();
  if (!name || !server || busy.value) return;
  listBusy.value = true;
  listWarning.value = "";
  try {
    const result = await startupStore.addCharacter(name, server);
    if (result.tailStarted) {
      newName.value = "";
      newServer.value = "";
      showAdd.value = false;
    }
    if (result.committed && !(await loadCharacters())) {
      listWarning.value = "Could not refresh the character list.";
    }
    if (result.tailCompleted) open.value = false;
  } finally {
    listBusy.value = false;
  }
}

// Close dropdown on outside click
function handleClickOutside(event: MouseEvent) {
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
    // Invalidate any pending dropdown open even while busy: the in-flight
    // toggle must not resurrect the dropdown over this click.
    dropdownOpenGeneration++;
    if (busy.value) return;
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
