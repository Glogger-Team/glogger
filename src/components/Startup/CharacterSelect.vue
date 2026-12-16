<template>
  <div
    class="fixed inset-0 bg-surface-dark flex items-center justify-center p-8"
  >
    <div class="w-full max-w-md">
      <div class="mb-8 text-center">
        <h1 class="h1-brand">glogger</h1>
        <p class="text-text-muted text-xs mt-1">Select Character</p>
      </div>

      <div class="card p-6">
        <div
          v-if="startupStore.userCharactersError"
          class="mb-4 text-[11px] text-amber-400 flex items-center gap-2"
          role="alert"
        >
          <span>{{ startupStore.userCharactersError }}</span>
          <button
            type="button"
            class="underline cursor-pointer rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-accent-gold/60 disabled:opacity-40"
            :disabled="busy"
            @click="startupStore.loadUserCharacters()"
          >
            Retry
          </button>
        </div>
        <div v-if="error" class="mb-4 text-[11px] text-amber-400" role="alert">
          {{ error }}
        </div>

        <!-- Existing characters -->
        <div
          v-if="startupStore.userCharacters.length > 0"
          class="space-y-2 mb-6"
        >
          <button
            v-for="char in startupStore.userCharacters"
            :key="char.id"
            :disabled="busy"
            @click="select(char.character_name, char.server_name)"
            class="w-full text-left px-4 py-3 rounded border border-border-default bg-surface-card text-text-secondary hover:border-border-hover hover:text-text-primary transition-colors disabled:opacity-40"
          >
            <span class="font-bold">{{ char.character_name }}</span>
            <span class="text-text-muted ml-2">{{ char.server_name }}</span>
            <span v-if="char.is_active" class="text-accent-green text-xs ml-2"
              >(last used)</span
            >
          </button>
        </div>

        <div
          v-else-if="!startupStore.userCharactersError"
          class="text-text-muted text-sm text-center mb-6 py-4"
        >
          No characters found. Add one below.
        </div>

        <!-- Add new character -->
        <div v-if="showAdd" class="mb-4">
          <div class="flex gap-2 mb-2">
            <input
              v-model="newName"
              :disabled="busy"
              placeholder="Character name"
              class="input flex-1"
            />
            <select v-model="newServer" class="input" :disabled="busy">
              <option value="" disabled>Server</option>
              <option v-for="s in startupStore.serverList" :key="s" :value="s">
                {{ s }}
              </option>
            </select>
          </div>
          <div class="flex gap-2 justify-end">
            <button
              @click="showAdd = false"
              :disabled="busy"
              class="btn btn-secondary"
            >
              Cancel
            </button>
            <button
              @click="addAndSelect"
              :disabled="busy || !newName.trim() || !newServer"
              class="btn btn-primary"
            >
              Add & Launch
            </button>
          </div>
        </div>

        <button
          v-else
          @click="showAdd = true"
          :disabled="busy"
          class="btn btn-secondary w-full"
        >
          + Add Character
        </button>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref } from "vue";
import { useStartupStore } from "../../stores/startupStore";

const startupStore = useStartupStore();

const showAdd = ref(false);
const newName = ref("");
const newServer = ref("");
const error = ref("");
const busy = ref(false);

async function select(characterName: string, serverName: string) {
  if (busy.value) return;
  busy.value = true;
  error.value = "";
  try {
    const started = await startupStore.selectCharacter(
      characterName,
      serverName,
    );
    if (!started) {
      error.value =
        "Character was selected in the database, but settings could not be updated. Retry to finish loading.";
    }
  } catch (e) {
    error.value = `Could not select the character: ${e instanceof Error ? e.message : String(e)}`;
  } finally {
    busy.value = false;
  }
}

async function addAndSelect() {
  if (busy.value) return;
  const name = newName.value.trim();
  busy.value = true;
  error.value = "";
  try {
    await startupStore.saveCharacter(name, newServer.value, "manual");
    const started = await startupStore.selectCharacter(name, newServer.value);
    if (!started) {
      error.value =
        "Character was added in the database, but settings could not be updated. Retry to finish loading.";
    }
  } catch (e) {
    error.value = `Could not add the character: ${e instanceof Error ? e.message : String(e)}`;
  } finally {
    busy.value = false;
  }
}
</script>
