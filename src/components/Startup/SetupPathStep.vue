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
    <div
      v-if="validation && startupStore.pathValidationFor === localPath"
      class="space-y-2 mb-6"
    >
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
const canProceed = computed(
  () =>
    validation.value?.path_exists === true &&
    startupStore.pathValidationFor === localPath.value,
);
const error = ref("");
const busy = ref(false);

onMounted(() => {
  if (localPath.value) void validate();
});

async function validate() {
  error.value = "";
  const pathAtCall = localPath.value;
  try {
    await startupStore.validatePath(pathAtCall);
  } catch (e) {
    // Only the failure for the path still in the box may clear the stored
    // validation or show the error — a slow failure for an older path must
    // not null a newer path's fresh success.
    if (localPath.value !== pathAtCall) return;
    startupStore.pathValidation = null;
    startupStore.pathValidationFor = "";
    error.value = `Could not validate the folder: ${e instanceof Error ? e.message : String(e)}`;
  }
}

async function onPathChange() {
  if (localPath.value) {
    await validate();
  } else {
    // Clearing the box invalidates the stored validation immediately.
    startupStore.pathValidation = null;
    startupStore.pathValidationFor = "";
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
  // Re-validate the path in the box right now: the stored result may belong
  // to an earlier path, or a blur validation may still be in flight.
  await validate();
  if (error.value || !canProceed.value) {
    busy.value = false;
    return;
  }
  const reportsFound = validation.value?.reports_found === true;
  const result = await settingsStore.updateGameDataPath(localPath.value);
  if (!result.ok) {
    // Surface the failure on this step and stay put instead of advancing unsaved.
    error.value = result.superseded
      ? "Another settings change superseded the folder save. Retry."
      : `Could not save the game folder: ${result.error}`;
    busy.value = false;
    return;
  }
  try {
    // Scan for characters while we're at it; a scan failure is surfaced on
    // the character step via startupStore.discoveredCharactersError.
    if (reportsFound) {
      await startupStore.scanForCharacters(localPath.value);
    } else {
      // No scan for this path: drop any previous path's discovered list so
      // the character step never shows another folder's results.
      startupStore.discoveredCharacters = [];
      startupStore.discoveredCharactersError = "";
    }
    startupStore.goToPhase("setup-watchers");
  } finally {
    busy.value = false;
  }
}
</script>
