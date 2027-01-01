<template>
  <div class="card p-6">
    <h2 class="screen-title mb-2">Startup Behavior</h2>
    <p class="text-text-muted text-sm mb-6">
      Choose what glogger should do automatically when it starts. You can change
      these later in Settings.
    </p>

    <div class="space-y-4 mb-6">
      <label class="flex items-center gap-3 cursor-pointer text-text-primary">
        <input
          type="checkbox"
          v-model="startupStore.setupAutoTailPlayerLog"
          :disabled="busy"
          class="size-5 cursor-pointer"
        />
        <div>
          <span class="text-sm">Watch Player.log on startup</span>
          <p class="text-text-muted text-xs mt-0.5">
            Track session and area signals (login, chat-log path, area loads).
          </p>
        </div>
      </label>

      <label class="flex items-center gap-3 cursor-pointer text-text-primary">
        <input
          type="checkbox"
          v-model="startupStore.setupAutoTailChat"
          :disabled="busy"
          class="size-5 cursor-pointer"
        />
        <div>
          <span class="text-sm">Watch Chat logs on startup</span>
          <p class="text-text-muted text-xs mt-0.5">
            Capture chat messages for browsing and search.
          </p>
        </div>
      </label>
    </div>

    <div v-if="error" class="mb-4 text-[11px] text-amber-400" role="alert">
      {{ error }}
    </div>

    <div class="flex justify-between">
      <button @click="back" :disabled="busy" class="btn btn-secondary">
        Back
      </button>
      <button @click="next" :disabled="busy" class="btn btn-primary">
        {{ busy ? "Saving…" : "Next" }}
      </button>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref } from "vue";
import { useStartupStore } from "../../stores/startupStore";
import { useSettingsStore } from "../../stores/settingsStore";

const startupStore = useStartupStore();
const settingsStore = useSettingsStore();

const error = ref("");
const busy = ref(false);

function back() {
  startupStore.goToPhase("setup-path");
}

async function next() {
  if (busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    const saved = await settingsStore.updateSettings({
      autoTailPlayerLog: startupStore.setupAutoTailPlayerLog,
      autoTailChat: startupStore.setupAutoTailChat,
    });
    if (!saved.ok) {
      // The keyed error banner only renders in the ready phase; surface the
      // failure on this step and stay put instead of advancing unsaved.
      error.value = saved.superseded
        ? "A newer settings change superseded the startup preferences. Retry."
        : `Could not save startup preferences: ${saved.error}`;
      return;
    }
    startupStore.goToPhase("setup-character");
  } finally {
    busy.value = false;
  }
}
</script>
