<template>
  <div class="flex flex-col gap-2 text-sm h-full min-h-0">
    <!-- Search -->
    <input
      v-model="search"
      type="text"
      placeholder="Search words..."
      class="w-full px-2 py-1 rounded bg-surface-2 border border-border text-sm text-text-primary placeholder:text-text-dim focus:outline-none focus:border-accent-blue shrink-0"
    />

    <!-- Expand/Collapse all -->
    <div v-if="filteredGroups.length > 1" class="flex gap-2 shrink-0">
      <button
        class="text-[11px] text-text-dim hover:text-text-primary cursor-pointer"
        @click="expandAll"
      >
        Expand all
      </button>
      <span class="text-[11px] text-text-dim">|</span>
      <button
        class="text-[11px] text-text-dim hover:text-text-primary cursor-pointer"
        @click="collapseAll"
      >
        Collapse all
      </button>
    </div>

    <!-- Word list grouped by category, sub-grouped by level -->
    <div class="flex-1 overflow-y-auto min-h-0 flex flex-col gap-2">
      <div
        v-for="group in filteredGroups"
        :key="group.category"
        class="rounded bg-surface-2/50 px-2 py-1.5"
      >
        <div
          class="text-xs font-semibold text-accent-gold flex items-center gap-1 cursor-pointer select-none"
          :class="{ 'mb-1': !collapsedGroups.has(group.category) }"
          @click="toggleGroup(group.category)"
        >
          <span class="text-[10px] text-text-dim w-3 inline-block">{{
            collapsedGroups.has(group.category) ? "▶" : "▼"
          }}</span>
          {{ group.category }}
          <span class="text-[10px] text-text-dim font-normal ml-auto">{{
            group.count
          }}</span>
        </div>
        <div
          v-show="!collapsedGroups.has(group.category)"
          class="flex flex-col gap-1.5"
        >
          <div v-for="sub in group.levels" :key="sub.level ?? -1">
            <div class="text-[11px] font-medium text-text-dim mb-0.5">
              {{ sub.level !== null ? `Level ${sub.level}` : "Level unknown" }}
            </div>
            <div class="flex flex-col gap-1">
              <div
                v-for="word in sub.words"
                :key="word.id"
                class="flex items-center gap-2 py-0.5 group"
              >
                <span
                  class="font-mono text-xs px-1.5 py-0.5 rounded cursor-pointer transition-colors shrink-0"
                  :class="wordAgeClass(word)"
                  :title="'Click to copy — Discovered ' + formatWordAge(word)"
                  @click="copyWord(word.word)"
                >
                  {{ word.word }}
                </span>
                <span
                  class="text-[11px] text-text-primary truncate"
                  :title="word.description ?? ''"
                >
                  {{ word.power_name }}
                </span>
                <span
                  class="text-[11px] text-text-dim flex-1 truncate text-right"
                >
                  {{ formatWordAge(word) }}
                </span>
                <button
                  class="text-text-dim hover:text-value-negative opacity-0 group-hover:opacity-100 transition-opacity text-xs shrink-0 cursor-pointer"
                  title="Remove word"
                  @click="removeWord(word.id)"
                >
                  &times;
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>

      <div
        v-if="filteredGroups.length === 0 && words.length > 0"
        class="text-xs text-text-dim italic py-2"
      >
        No words match your search.
      </div>
      <div v-if="words.length === 0" class="text-xs text-text-dim italic py-2">
        No words of power recorded yet. Craft a word in-game to auto-capture it,
        or add one manually below.
      </div>
    </div>

    <!-- Copied toast -->
    <div
      v-if="copiedWord"
      class="text-xs text-value-positive text-center shrink-0 transition-opacity"
    >
      Copied "{{ copiedWord }}" to clipboard
    </div>

    <!-- Action error -->
    <div
      v-if="actionError"
      class="text-xs text-value-negative shrink-0"
      role="alert"
    >
      {{ actionError }}
    </div>

    <!-- Export / Import -->
    <div class="shrink-0 flex gap-3">
      <button
        class="text-xs text-text-dim hover:text-text-primary cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
        :disabled="words.length === 0"
        @click="exportCsv"
      >
        Export to CSV
      </button>
      <button
        class="text-xs text-text-dim hover:text-text-primary cursor-pointer"
        @click="importCsv"
      >
        Import from CSV
      </button>
      <span v-if="exportStatus" class="text-[11px] text-text-dim ml-2">{{
        exportStatus
      }}</span>
    </div>

    <!-- Add manually -->
    <div class="shrink-0 border-t border-border pt-2">
      <button
        v-if="!showAddForm"
        class="text-xs text-text-dim hover:text-text-primary cursor-pointer"
        @click="showAddForm = true"
      >
        + Add word manually
      </button>
      <div v-else class="flex flex-col gap-1.5">
        <input
          v-model="newWord"
          type="text"
          placeholder="Word (e.g. TOAEOACHROF)"
          class="w-full px-2 py-1 rounded bg-surface-2 border border-border text-xs text-text-primary placeholder:text-text-dim focus:outline-none focus:border-accent-blue font-mono"
        />
        <input
          v-model="newPowerName"
          type="text"
          placeholder="Power name (e.g. Unnatural Gravity)"
          class="w-full px-2 py-1 rounded bg-surface-2 border border-border text-xs text-text-primary placeholder:text-text-dim focus:outline-none focus:border-accent-blue"
        />
        <div class="flex gap-1.5">
          <button
            class="px-2 py-1 text-xs rounded bg-accent-blue/20 text-accent-blue hover:bg-accent-blue/30 transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
            :disabled="!newWord.trim() || !newPowerName.trim()"
            @click="addManualWord"
          >
            Add
          </button>
          <button
            class="px-2 py-1 text-xs rounded text-text-dim hover:text-text-primary transition-colors cursor-pointer"
            @click="cancelAdd"
          >
            Cancel
          </button>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useSettingsStore } from "../../../stores/settingsStore";
import { parseUtc } from "../../../composables/useTimestamp";

interface WordOfPower {
  id: number;
  character_name: string;
  server_name: string;
  word: string;
  power_name: string;
  description: string | null;
  discovered_at: string;
  source: string;
  category: string;
  level: number | null;
}

interface LevelGroup {
  level: number | null;
  words: WordOfPower[];
}

interface CategoryGroup {
  category: string;
  count: number;
  levels: LevelGroup[];
}

const settings = useSettingsStore();
const words = ref<WordOfPower[]>([]);
const search = ref("");
const showAddForm = ref(false);
const newWord = ref("");
const newPowerName = ref("");
const copiedWord = ref("");
const exportStatus = ref("");
const actionError = ref("");

watch(
  [
    () => settings.settings.activeCharacterName,
    () => settings.settings.activeServerName,
  ],
  () => {
    actionError.value = "";
    exportStatus.value = "";
  },
);

function sameIdentity(
  characterName: string | null | undefined,
  serverName: string | null | undefined,
): boolean {
  return (
    settings.settings.activeCharacterName === characterName &&
    settings.settings.activeServerName === serverName
  );
}

const now = ref(Date.now());
const collapsedGroups = ref(new Set<string>());

let refreshInterval: ReturnType<typeof setInterval> | null = null;
let copiedTimeout: ReturnType<typeof setTimeout> | null = null;
let unlisten: UnlistenFn | null = null;

const filteredGroups = computed<CategoryGroup[]>(() => {
  const q = search.value.toLowerCase().trim();
  const filtered = q
    ? words.value.filter(
        (w) =>
          w.word.toLowerCase().includes(q) ||
          w.power_name.toLowerCase().includes(q) ||
          w.category.toLowerCase().includes(q),
      )
    : words.value;

  const byCategory = new Map<string, WordOfPower[]>();
  for (const w of filtered) {
    const list = byCategory.get(w.category) || [];
    list.push(w);
    byCategory.set(w.category, list);
  }

  const groups: CategoryGroup[] = [...byCategory.entries()].map(
    ([category, catWords]) => {
      const byLevel = new Map<number | null, WordOfPower[]>();
      for (const w of catWords) {
        const list = byLevel.get(w.level) || [];
        list.push(w);
        byLevel.set(w.level, list);
      }

      const levels = [...byLevel.entries()]
        .map(([level, levelWords]) => ({
          level,
          words: levelWords.sort(
            (a, b) =>
              parseUtc(b.discovered_at).getTime() -
              parseUtc(a.discovered_at).getTime(),
          ),
        }))
        .sort((a, b) => (a.level ?? -1) - (b.level ?? -1));

      return { category, count: catWords.length, levels };
    },
  );

  return groups.sort((a, b) => {
    const aNewest = Math.max(
      ...a.levels.flatMap((l) =>
        l.words.map((w) => parseUtc(w.discovered_at).getTime()),
      ),
    );
    const bNewest = Math.max(
      ...b.levels.flatMap((l) =>
        l.words.map((w) => parseUtc(w.discovered_at).getTime()),
      ),
    );
    return bNewest - aNewest;
  });
});

function wordAgeMs(word: WordOfPower): number {
  const discovered = parseUtc(word.discovered_at).getTime();
  if (isNaN(discovered)) return 0;
  return now.value - discovered;
}

function formatWordAge(word: WordOfPower): string {
  const ms = wordAgeMs(word);
  if (ms < 0 || ms < 60_000) return "<1 minute ago";

  const totalMinutes = Math.floor(ms / 60_000);
  const totalHours = Math.floor(ms / 3_600_000);
  const totalDays = Math.floor(ms / 86_400_000);

  const parts: string[] = [];
  if (totalDays > 0)
    parts.push(`${totalDays} day${totalDays !== 1 ? "s" : ""}`);
  if (totalHours % 24 > 0)
    parts.push(`${totalHours % 24} hour${totalHours % 24 !== 1 ? "s" : ""}`);
  if (totalDays === 0 && totalMinutes % 60 > 0)
    parts.push(
      `${totalMinutes % 60} minute${totalMinutes % 60 !== 1 ? "s" : ""}`,
    );

  return parts.join(", ") + " ago";
}

function wordAgeClass(word: WordOfPower): string {
  const ms = wordAgeMs(word);
  const hours = ms / 3_600_000;

  if (hours < 1) return "bg-green-500/20 text-value-positive";
  if (hours < 6) return "bg-accent-gold/20 text-accent-gold";
  if (hours < 24) return "bg-orange-500/20 text-orange-400";
  return "bg-red-500/20 text-value-negative";
}

function toggleGroup(powerName: string) {
  if (collapsedGroups.value.has(powerName)) {
    collapsedGroups.value.delete(powerName);
  } else {
    collapsedGroups.value.add(powerName);
  }
}

function expandAll() {
  collapsedGroups.value.clear();
}

function collapseAll() {
  collapsedGroups.value = new Set(filteredGroups.value.map((g) => g.category));
}

async function copyWord(word: string) {
  try {
    await navigator.clipboard.writeText(word);
    copiedWord.value = word;
    if (copiedTimeout) clearTimeout(copiedTimeout);
    copiedTimeout = setTimeout(() => {
      copiedWord.value = "";
    }, 2000);
  } catch {
    // Clipboard may not be available
  }
}

async function loadWords() {
  const char = settings.settings.activeCharacterName;
  const server = settings.settings.activeServerName;
  if (!char || !server) return;

  try {
    const loaded = await invoke<WordOfPower[]>("get_words_of_power", {
      characterName: char,
      serverName: server,
    });
    if (!sameIdentity(char, server)) return;
    words.value = loaded;
  } catch (e) {
    console.error("Failed to load words of power:", e);
  }
}

async function addManualWord() {
  const char = settings.settings.activeCharacterName;
  const server = settings.settings.activeServerName;
  if (!char || !server) return;

  actionError.value = "";
  try {
    await invoke("add_word_of_power", {
      characterName: char,
      serverName: server,
      input: {
        word: newWord.value.trim(),
        power_name: newPowerName.value.trim(),
        description: null,
      },
    });
    if (!sameIdentity(char, server)) return;
    cancelAdd();
    await loadWords();
  } catch (e) {
    console.error("Failed to add word of power:", e);
    if (!sameIdentity(char, server)) return;
    actionError.value = `Failed to add word of power: ${e}`;
  }
}

async function removeWord(id: number) {
  const char = settings.settings.activeCharacterName;
  const server = settings.settings.activeServerName;
  actionError.value = "";
  try {
    await invoke("delete_word_of_power", { id });
    if (!sameIdentity(char, server)) return;
    words.value = words.value.filter((w) => w.id !== id);
  } catch (e) {
    console.error("Failed to delete word of power:", e);
    if (!sameIdentity(char, server)) return;
    actionError.value = `Failed to delete word of power: ${e}`;
  }
}

function csvField(value: string): string {
  return `"${value.replace(/"/g, '""')}"`;
}

async function exportCsv() {
  const char = settings.settings.activeCharacterName;
  const server = settings.settings.activeServerName;
  exportStatus.value = "";
  try {
    const { save } = await import("@tauri-apps/plugin-dialog");
    const filePath = await save({
      filters: [{ name: "CSV", extensions: ["csv"] }],
      defaultPath: "words-of-power.csv",
    });
    if (!filePath) return;

    const header = [
      "Date",
      "Time",
      "Word",
      "Power Name",
      "Category",
      "Level",
    ].join(",");
    const rows = words.value
      .slice()
      .sort(
        (a, b) =>
          parseUtc(b.discovered_at).getTime() -
          parseUtc(a.discovered_at).getTime(),
      )
      .map((w) => {
        const d = parseUtc(w.discovered_at);
        const date = isNaN(d.getTime()) ? "" : d.toLocaleDateString();
        const time = isNaN(d.getTime()) ? "" : d.toLocaleTimeString();
        return [
          csvField(date),
          csvField(time),
          csvField(w.word),
          csvField(w.power_name),
          csvField(w.category),
          csvField(w.level !== null ? String(w.level) : ""),
        ].join(",");
      });

    const content = [header, ...rows].join("\n") + "\n";
    await invoke("export_text_file", { filePath, content });
    if (!sameIdentity(char, server)) return;
    exportStatus.value = "Exported";
    setTimeout(() => {
      if (sameIdentity(char, server)) exportStatus.value = "";
    }, 2500);
  } catch (e) {
    console.error("Failed to export words of power CSV:", e);
    if (!sameIdentity(char, server)) return;
    exportStatus.value = "Export failed";
  }
}

async function importCsv() {
  exportStatus.value = "";
  const char = settings.settings.activeCharacterName;
  const server = settings.settings.activeServerName;
  if (!char || !server) return;

  try {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const filePath = await open({
      filters: [{ name: "CSV", extensions: ["csv"] }],
      multiple: false,
    });
    if (!filePath) return;

    const count = await invoke<number>("import_words_of_power_csv", {
      characterName: char,
      serverName: server,
      filePath,
    });
    if (!sameIdentity(char, server)) return;
    exportStatus.value = `Imported ${count} word${count !== 1 ? "s" : ""}`;
    await loadWords();
    if (!sameIdentity(char, server)) return;
    setTimeout(() => {
      if (sameIdentity(char, server)) exportStatus.value = "";
    }, 3000);
  } catch (e) {
    console.error("Failed to import words of power CSV:", e);
    if (!sameIdentity(char, server)) return;
    exportStatus.value = `Import failed: ${e}`;
  }
}

function cancelAdd() {
  showAddForm.value = false;
  newWord.value = "";
  newPowerName.value = "";
}

onMounted(async () => {
  await loadWords();

  // Refresh age counters every 30s
  refreshInterval = setInterval(() => {
    now.value = Date.now();
  }, 30_000);

  unlisten = await listen<string[]>("game-state-updated", (event) => {
    if (event.payload.includes("words_of_power")) {
      loadWords();
    }
  });
});

onUnmounted(() => {
  if (refreshInterval) clearInterval(refreshInterval);
  if (copiedTimeout) clearTimeout(copiedTimeout);
  if (unlisten) unlisten();
});
</script>
