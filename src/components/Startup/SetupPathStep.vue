<template>
  <div class="card p-6">
    <h2 class="screen-title mb-2">Locate Project Gorgon</h2>
    <p class="text-text-muted text-sm mb-6">
      Select the folder where Project Gorgon stores its data (ChatLogs, Reports,
      Books). On Windows: <code>AppData\LocalLow\Elder Game\Project Gorgon</code
      ><br />
      On macOS:
      <code>~/Library/Application Support/unity.Elder Game.Project Gorgon</code>
    </p>

    <div class="flex gap-2 mb-4">
      <input
        v-model="localPath"
        :disabled="busy"
        @blur="onPathChange"
        @keyup.enter="onPathChange"
        placeholder="Path to Project Gorgon data folder..."
        class="input flex-1"
      />
      <button
        @click="browse"
        :disabled="busy"
        class="btn btn-secondary whitespace-nowrap"
      >
        Browse
      </button>
    </div>

    <div v-if="error" class="mb-4 text-[11px] text-amber-400" role="alert">
      {{ error }}
    </div>

    <!-- Validation checkmarks -->
    <div v-if="validation" class="space-y-2 mb-6">
      <ValidationRow :ok="validation.path_exists" label="Folder exists" />
      <ValidationRow
        :ok="validation.player_log_found"
        label="Player.log found"
      />
      <ValidationRow
        :ok="validation.chat_logs_found"
        label="ChatLogs folder found"
      />
      <ValidationRow
        :ok="validation.reports_found"
        label="Reports folder found"
      />
    </div>

    <div class="flex justify-end">
      <button
        @click="next"
        :disabled="!canProceed || busy"
        class="btn btn-primary"
      >
        {{ busy ? "Saving…" : "Next" }}
      </button>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { useStartupStore } from "../../stores/startupStore";
import { useSettingsStore } from "../../stores/settingsStore";
import ValidationRow from "./ValidationRow.vue";

const startupStore = useStartupStore();
const settingsStore = useSettingsStore();

const localPath = ref(settingsStore.settings.gameDataPath);
const validation = computed(() => startupStore.pathValidation);
const canProceed = computed(() => validation.value?.path_exists === true);
const error = ref("");
const busy = ref(false);

onMounted(() => {
  if (localPath.value) void validate();
});

async function validate() {
  error.value = "";
  try {
    await startupStore.validatePath(localPath.value);
  } catch (e) {
    // A failed validation must not leave the previous path's checkmarks
    // (or an enabled Next) behind for the path now in the box.
    startupStore.pathValidation = null;
    error.value = `Could not validate the folder: ${e instanceof Error ? e.message : String(e)}`;
  }
}

async function onPathChange() {
  if (localPath.value) {
    await validate();
  }
}

async function browse() {
  try {
    const selected = await open({
      directory: true,
      multiple: false,
      defaultPath: localPath.value || undefined,
    });
    if (selected) {
      localPath.value = selected;
      await validate();
    }
  } catch (e) {
    error.value = `Could not open the folder picker: ${e instanceof Error ? e.message : String(e)}`;
  }
}

async function next() {
  if (busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    await settingsStore.updateGameDataPath(localPath.value);
  } catch (e) {
    // updateGameDataPath throws on failure (unlike updateSettings): surface
    // it here and stay on this step instead of advancing unsaved.
    error.value = `Could not save the game folder: ${e instanceof Error ? e.message : String(e)}`;
    busy.value = false;
    return;
  }
  try {
    // Scan for characters while we're at it; a scan failure is surfaced on
    // the character step via startupStore.discoveredCharactersError.
    if (validation.value?.reports_found) {
      await startupStore.scanForCharacters(localPath.value);
    }
    startupStore.goToPhase("setup-watchers");
  } finally {
    busy.value = false;
  }
}
</script>
