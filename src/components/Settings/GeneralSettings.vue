<template>
  <div>
    <div
      v-if="settingsError"
      class="mb-3 text-[11px] text-amber-400"
      role="alert"
    >
      {{ settingsError }}
    </div>
    <div class="settings-section">
      <h3 class="panel-label">Game Data Directory</h3>

      <div class="mb-4">
        <label
          for="game-data-path"
          class="block text-text-secondary mb-2 text-sm"
          >Project Gorgon Data Folder</label
        >
        <div class="flex gap-2">
          <input
            id="game-data-path"
            v-model="localGameDataPath"
            @blur="handleGameDataPathInput"
            @keyup.enter="handleGameDataPathInput"
            placeholder="Path to Elder Game\Project Gorgon folder..."
            class="input flex-1"
          />
          <button
            @click="browseGameDataFolder"
            class="btn btn-secondary whitespace-nowrap"
          >
            Browse
          </button>
        </div>
        <p class="mt-2 text-text-muted text-xs leading-relaxed">
          Default location (Windows): %APPDATA%\..\LocalLow\Elder Game\Project
          Gorgon\
          <br />
          Default location (macOS): ~/Library/Application Support/unity.Elder
          Game.Project Gorgon/
          <br />
          This folder holds Reports and ChatLogs. On Windows, Player.log lives
          here too. On macOS, Player.log lives separately under
          ~/Library/Logs/Elder Game/Project Gorgon/. Auto-detection works on
          Windows and macOS.
        </p>
      </div>

      <div class="flex flex-wrap gap-2">
        <button @click="autoDetectGamePath" class="btn btn-secondary">
          Auto-Detect Game Path
        </button>
        <button @click="autoDetectPlayerLogPath" class="btn btn-secondary">
          Auto-Detect Player.log Path
        </button>
        <button @click="resetPaths" class="btn btn-secondary">
          Reset Paths
        </button>
      </div>
      <p
        v-if="pathStatus"
        class="mt-2 text-xs leading-relaxed break-all"
        :class="pathStatusError ? 'text-red-400' : 'text-text-muted'"
      >
        {{ pathStatus }}
      </p>

      <div class="mt-4">
        <label class="flex items-center gap-2 cursor-pointer text-text-primary">
          <input
            type="checkbox"
            v-model="autoDetectPathsOnStartup"
            @change="handleAutoDetectPathsToggle"
            class="size-5 cursor-pointer"
          />
          <span>Auto-detect game &amp; Player.log paths on startup</span>
        </label>
        <p class="mt-2 text-text-muted text-xs leading-relaxed">
          When enabled, the game data and Player.log paths are reset to the
          platform defaults each time the app launches. Enable this if your game
          install or user profile moves between launches; leave it off if you've
          set custom paths.
        </p>
      </div>

      <div class="mt-4">
        <label class="flex items-center gap-2 cursor-pointer text-text-primary">
          <input
            type="checkbox"
            v-model="autoIngestPlayerPrev"
            @change="handleAutoIngestToggle"
            class="size-5 cursor-pointer"
          />
          <span
            >Keep rotated Player.log copies for poems and Statehelm gifts</span
          >
        </label>
        <p class="mt-2 text-text-muted text-xs leading-relaxed">
          When the game restarts it rotates your last session into
          Player-prev.log. With this on, glogger archives a copy under &lt;app
          data&gt;/player-logs — poems backfill and the Statehelm gift tracker
          still read that archive. Loot ingestion is frozen (the 10/21 game
          client stopped writing loot lines), so nothing new accrues to drop
          rates.
        </p>

        <div
          v-if="autoIngestPlayerPrev"
          class="mt-4 p-4 bg-surface-dark border border-border-default rounded"
        >
          <label class="block text-text-secondary mb-1"
            >Keep rotated Player.log copies:</label
          >
          <div class="flex items-center gap-2 mt-2 flex-wrap">
            <input
              type="number"
              v-model.number="archiveRetentionDays"
              @blur="handleArchiveLimitsChange"
              min="1"
              max="365"
              class="input w-25"
              placeholder="Days"
            />
            <span class="text-text-secondary">days</span>
            <input
              type="number"
              v-model.number="archiveMaxFiles"
              @blur="handleArchiveLimitsChange"
              min="1"
              max="200"
              class="input w-25"
              placeholder="Files"
            />
            <span class="text-text-secondary">copies</span>
            <input
              type="number"
              v-model.number="archiveMaxMb"
              @blur="handleArchiveLimitsChange"
              min="1"
              max="8192"
              class="input w-25"
              placeholder="MB"
            />
            <span class="text-text-secondary">MB total</span>
          </div>
          <p class="mt-2 text-text-muted text-xs leading-relaxed">
            Rotated sessions are archived in
            <code>&lt;app data&gt;/player-logs</code>, which the weekly
            Statehelm gift tracker can re-read for the game's own gift counts
            when that data is available, and so the game's own notes reach
            further back than the two logs the client keeps. Whichever limit is
            tightest wins — a session's Player.log is 30–45 MB, so the MB budget
            usually binds first — and the oldest copies are deleted first. Lower
            any of them to reclaim disk space; nothing else on disk is touched.
          </p>
        </div>
      </div>
    </div>

    <div class="settings-section">
      <h3 class="panel-label">Startup Behavior</h3>

      <div class="mb-4">
        <label class="flex items-center gap-2 cursor-pointer text-text-primary">
          <input
            type="checkbox"
            v-model="autoTailChat"
            @change="handleAutoTailChatToggle"
            class="size-5 cursor-pointer"
          />
          <span>Automatically start chat log watching on startup</span>
        </label>
        <p class="mt-2 text-text-muted text-xs leading-relaxed">
          When enabled, the app will automatically begin tailing chat log files
          when it launches.
        </p>
      </div>

      <div>
        <label class="flex items-center gap-2 cursor-pointer text-text-primary">
          <input
            type="checkbox"
            v-model="autoTailPlayerLog"
            @change="handleAutoTailPlayerLogToggle"
            class="size-5 cursor-pointer"
          />
          <span>Automatically start Player.log watching on startup</span>
        </label>
        <p class="mt-2 text-text-muted text-xs leading-relaxed">
          When enabled, the app will automatically begin tailing Player.log for
          skill updates, survey events, and other game data when it launches.
        </p>
      </div>
    </div>

    <div class="settings-section">
      <h3 class="panel-label">Timestamp Display</h3>

      <div class="mb-4">
        <label class="block text-text-secondary mb-2 text-sm"
          >Display timestamps in</label
        >
        <div class="flex gap-2">
          <button
            v-for="option in timestampOptions"
            :key="option.value"
            @click="handleTimestampModeChange(option.value)"
            :class="[
              'px-3 py-1.5 rounded text-sm border transition-colors',
              timestampMode === option.value
                ? 'bg-accent/20 border-accent text-accent'
                : 'border-border text-text-secondary hover:border-text-muted',
            ]"
          >
            {{ option.label }}
          </button>
        </div>
        <p class="mt-2 text-text-muted text-xs leading-relaxed">
          <span v-if="timestampMode === 'local'">
            Times are shown in your computer's local timezone.
          </span>
          <span v-else-if="timestampMode === 'server'">
            Times are shown in the game server's timezone
            <template v-if="serverOffsetLabel">
              ({{ serverOffsetLabel }})</template
            >.
            <template v-if="!hasServerOffset">
              <br />Server timezone not yet detected — start chat log tailing to
              auto-detect from a login line.
            </template>
          </span>
          <span v-else>
            Times are shown in UTC (Coordinated Universal Time).
          </span>
        </p>
      </div>

      <div>
        <label class="block text-text-secondary mb-2 text-sm"
          >Hour format</label
        >
        <div class="flex gap-2">
          <button
            v-for="option in hourFormatOptions"
            :key="String(option.value)"
            @click="handleHourFormatChange(option.value)"
            :class="[
              'px-3 py-1.5 rounded text-sm border transition-colors',
              use24Hour === option.value
                ? 'bg-accent/20 border-accent text-accent'
                : 'border-border text-text-secondary hover:border-text-muted',
            ]"
          >
            {{ option.label }}
          </button>
        </div>
        <p class="mt-2 text-text-muted text-xs leading-relaxed">
          <span v-if="use24Hour"
            >Times are shown in 24-hour format (e.g. 14:30).</span
          >
          <span v-else
            >Times are shown in 12-hour format with AM/PM (e.g. 2:30 PM).</span
          >
        </p>
      </div>
    </div>

    <div class="settings-section">
      <h3 class="panel-label">Crafting</h3>

      <div>
        <label class="flex items-center gap-2 cursor-pointer text-text-primary">
          <input
            type="checkbox"
            v-model="excludeMaxEnchanted"
            @change="handleExcludeMaxEnchantedToggle"
            class="size-5 cursor-pointer"
          />
          <span>Exclude "Max-Enchanted" recipes from automated selection</span>
        </label>
        <p class="mt-2 text-text-muted text-xs leading-relaxed">
          When enabled, Max-Enchanted recipe variants are excluded from the
          leveling optimizer, work order matching, and intermediate craft
          resolution. These recipes use extremely rare ingredients and are
          unlikely choices for leveling or work orders. You can still add them
          to projects manually.
        </p>
      </div>
    </div>
    <div class="settings-section">
      <div class="flex items-center gap-2">
        <h3 class="panel-label">Characters</h3>
        <button
          @click="loadCharacters"
          class="btn btn-secondary text-xs px-2 py-1 ml-auto"
          :disabled="loadingCharacters"
        >
          {{ loadingCharacters ? "Loading..." : "Refresh" }}
        </button>
      </div>
      <div v-if="characters.length === 0" class="text-sm text-text-muted">
        No characters yet — add one from the character picker in the header.
      </div>
      <div v-else class="space-y-2">
        <div
          v-for="char in characters"
          :key="`${char.character_name}-${char.server_name}`"
          class="flex items-center gap-2 text-sm"
        >
          <span class="font-medium text-text-primary">{{
            char.character_name
          }}</span>
          <span class="text-text-muted">{{ char.server_name }}</span>
          <span v-if="isActive(char)" class="text-xs text-accent-gold"
            >(active)</span
          >
          <button
            v-if="
              !renameTarget ||
              renameTarget.character_name !== char.character_name ||
              renameTarget.server_name !== char.server_name
            "
            class="btn btn-secondary text-xs px-2 py-1 ml-auto"
            :disabled="renameBusy"
            @click="startRename(char)"
          >
            Rename / move
          </button>
        </div>
        <div
          v-if="renameTarget"
          class="p-2 space-y-2 border border-border-default rounded"
        >
          <p class="text-sm text-text-primary m-0">
            Rename <strong>{{ renameTarget.character_name }}</strong>
            <span class="text-text-muted"
              >({{ renameTarget.server_name }})</span
            >
            — all history moves with it.
          </p>
          <div class="flex gap-2">
            <input
              v-model="renameName"
              placeholder="New character name"
              class="input flex-1 text-sm"
              :disabled="renameBusy"
              @keydown.enter="doRename"
            />
            <input
              v-model="renameServer"
              placeholder="New server"
              list="rename-server-suggestions"
              class="input flex-1 text-sm"
              :disabled="renameBusy"
              @keydown.enter="doRename"
            />
            <datalist id="rename-server-suggestions">
              <option v-for="s in serverList" :key="s" :value="s" />
            </datalist>
            <button
              class="btn btn-primary text-xs px-2 py-1"
              :disabled="
                !renameName.trim() ||
                !renameServer.trim() ||
                renameBusy ||
                isUnchangedRename
              "
              @click="doRename"
            >
              {{ renameBusy ? "Renaming…" : "Rename" }}
            </button>
            <button
              class="btn btn-secondary text-xs px-2 py-1"
              :disabled="renameBusy"
              @click="cancelRename"
            >
              Cancel
            </button>
          </div>
          <p v-if="renameError" class="error-box m-0">{{ renameError }}</p>
        </div>
        <p v-if="renameDone" class="success-box m-0">{{ renameDone }}</p>
        <p v-if="renameWarn" class="info-box m-0">{{ renameWarn }}</p>
      </div>
      <p class="mt-2 text-text-muted text-xs leading-relaxed">
        Renaming (or server-moving) a character carries all of its history —
        reports, skills, favor, survey sessions, kills, everything keyed to the
        character — to the new name. Deletion stays in the header character
        picker.
      </p>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import {
  useSettingsStore,
  type AppSettings,
  type BackendSettings,
} from "../../stores/settingsStore";
import { useGameStateStore } from "../../stores/gameStateStore";
import { useCharacterStore } from "../../stores/characterStore";
import type { UserCharacter } from "../../stores/startupStore";

const settingsStore = useSettingsStore();
const pathStatus = ref("");
const pathStatusError = ref(false);
// Separate error slots per saver family: a successful path save must not
// erase a still-visible persist() error (and vice versa). One banner shows
// the persist error first when both slots are populated.
const persistError = ref("");
const pathError = ref("");
const settingsError = computed(() => persistError.value || pathError.value);
const localGameDataPath = ref(settingsStore.settings.gameDataPath);
const autoTailChat = ref(settingsStore.settings.autoTailChat);
const autoTailPlayerLog = ref(settingsStore.settings.autoTailPlayerLog);
const excludeMaxEnchanted = ref(
  settingsStore.settings.excludeMaxEnchantedRecipes,
);
const timestampMode = ref(settingsStore.settings.timestampDisplayMode);
const use24Hour = ref(settingsStore.settings.use24HourTime);
const autoDetectPathsOnStartup = ref(
  settingsStore.settings.autoDetectPathsOnStartup,
);
const autoIngestPlayerPrev = ref(settingsStore.settings.autoIngestPlayerPrev);
const archiveRetentionDays = ref(
  settingsStore.settings.playerLogArchiveRetentionDays,
);
const archiveMaxFiles = ref(settingsStore.settings.playerLogArchiveMaxFiles);
const archiveMaxMb = ref(settingsStore.settings.playerLogArchiveMaxMb);

const gameStateStore = useGameStateStore();
const characterStore = useCharacterStore();
const characters = ref<UserCharacter[]>([]);
const loadingCharacters = ref(false);
const serverList = ref<string[]>([]);
const renameTarget = ref<UserCharacter | null>(null);
const renameName = ref("");
const renameServer = ref("");
const renameBusy = ref(false);
const renameError = ref("");
const renameDone = ref("");
const renameWarn = ref("");

const timestampOptions = [
  { value: "local" as const, label: "Local Time" },
  { value: "server" as const, label: "Server Time" },
  { value: "utc" as const, label: "UTC" },
];

const hourFormatOptions = [
  { value: true, label: "24-hour" },
  { value: false, label: "12-hour" },
];

const hasServerOffset = computed(() => {
  return (
    settingsStore.settings.manualTimezoneOverride != null ||
    settingsStore.settings.timezoneOffsetSeconds != null
  );
});

const serverOffsetLabel = computed(() => {
  const offset =
    settingsStore.settings.manualTimezoneOverride ??
    settingsStore.settings.timezoneOffsetSeconds;
  if (offset == null) return "";
  const sign = offset >= 0 ? "+" : "-";
  const abs = Math.abs(offset);
  const h = Math.floor(abs / 3600);
  const m = Math.floor((abs % 3600) / 60);
  return `UTC${sign}${h}${m > 0 ? ":" + String(m).padStart(2, "0") : ""}`;
});

watch(
  () => settingsStore.settings.gameDataPath,
  (newPath) => {
    localGameDataPath.value = newPath;
  },
);

watch(
  () => settingsStore.settings.autoTailChat,
  (val) => {
    autoTailChat.value = val;
  },
);

watch(
  () => settingsStore.settings.autoTailPlayerLog,
  (val) => {
    autoTailPlayerLog.value = val;
  },
);

watch(
  () => settingsStore.settings.excludeMaxEnchantedRecipes,
  (val) => {
    excludeMaxEnchanted.value = val;
  },
);

watch(
  () => settingsStore.settings.timestampDisplayMode,
  (val) => {
    timestampMode.value = val;
  },
);

watch(
  () => settingsStore.settings.use24HourTime,
  (val) => {
    use24Hour.value = val;
  },
);

watch(
  () => settingsStore.settings.autoDetectPathsOnStartup,
  (val) => {
    autoDetectPathsOnStartup.value = val;
  },
);

watch(
  () => settingsStore.settings.autoIngestPlayerPrev,
  (val) => {
    autoIngestPlayerPrev.value = val;
  },
);

watch(
  () => settingsStore.settings.playerLogArchiveRetentionDays,
  (val) => {
    archiveRetentionDays.value = val;
  },
);

watch(
  () => settingsStore.settings.playerLogArchiveMaxFiles,
  (val) => {
    archiveMaxFiles.value = val;
  },
);

watch(
  () => settingsStore.settings.playerLogArchiveMaxMb,
  (val) => {
    archiveMaxMb.value = val;
  },
);

async function browseGameDataFolder() {
  let selected: string | null;
  try {
    selected = await open({
      directory: true,
      multiple: false,
    });
  } catch (e) {
    pathStatusError.value = true;
    pathStatus.value = `Couldn't open the folder picker: ${saveFailureMessage(e)}`;
    return;
  }
  if (selected) {
    const previous = settingsStore.settings.gameDataPath;
    localGameDataPath.value = selected;
    await savePath(
      () => settingsStore.updateGameDataPath(selected),
      () => {
        localGameDataPath.value = previous;
      },
    );
  }
}

function handleGameDataPathInput() {
  const previous = settingsStore.settings.gameDataPath;
  const next = localGameDataPath.value;
  void savePath(
    () => settingsStore.updateGameDataPath(next),
    () => {
      localGameDataPath.value = previous;
    },
  );
}

// Platform-aware default game data folder (Windows/macOS resolved in the
// backend; empty on unsupported OSes like Linux).
async function resolveDefaultGamePath(): Promise<string> {
  return await invoke<string>("get_default_game_data_path_command");
}

// Resolve a concrete Player.log path. The backend returns an explicit path on
// macOS (logs live separately from game data) and empty on Windows, where
// Player.log sits inside the game data folder — so fall back to that.
async function resolveDefaultPlayerLogPath(
  gameDataPath: string,
): Promise<string> {
  const direct = await invoke<string>("get_default_player_log_path_command");
  if (direct) return direct;
  const base = gameDataPath || (await resolveDefaultGamePath());
  return base ? base.replace(/[\\/]+$/, "") + "/Player.log" : "";
}

async function autoDetectGamePath() {
  let path: string;
  try {
    path = await resolveDefaultGamePath();
  } catch (e) {
    pathStatusError.value = true;
    pathStatus.value = `Couldn't auto-detect the game data folder: ${saveFailureMessage(e)}`;
    return;
  }
  if (!path) {
    pathStatusError.value = true;
    pathStatus.value =
      "Couldn't auto-detect the game data folder on this operating system. Please set it manually with Browse.";
    return;
  }
  const previous = settingsStore.settings.gameDataPath;
  localGameDataPath.value = path;
  if (
    !(await savePath(
      () => settingsStore.updateGameDataPath(path),
      () => {
        localGameDataPath.value = previous;
      },
    ))
  ) {
    return;
  }
  pathStatusError.value = false;
  pathStatus.value = `Game data folder set to: ${path}`;
}

async function autoDetectPlayerLogPath() {
  let path: string;
  try {
    path = await resolveDefaultPlayerLogPath(
      settingsStore.settings.gameDataPath,
    );
  } catch (e) {
    pathStatusError.value = true;
    pathStatus.value = `Couldn't auto-detect Player.log: ${saveFailureMessage(e)}`;
    return;
  }
  if (!path) {
    pathStatusError.value = true;
    pathStatus.value =
      "Couldn't auto-detect Player.log. Set the game data folder first, or pick the file manually.";
    return;
  }
  if (!(await savePath(() => settingsStore.updateLogFilePath(path)))) return;
  pathStatusError.value = false;
  pathStatus.value = `Player.log path set to: ${path}`;
}

// Restore both paths to the platform defaults reported by the backend.
async function resetPaths() {
  let gamePath: string;
  let logPath: string;
  try {
    gamePath = await resolveDefaultGamePath();
    // Backend default: explicit on macOS, empty on Windows (derived from game
    // data folder at read time), empty on unsupported OSes.
    logPath = await invoke<string>("get_default_player_log_path_command");
  } catch (e) {
    pathStatusError.value = true;
    pathStatus.value = `Couldn't load the default paths: ${saveFailureMessage(e)}`;
    return;
  }
  const previousGamePath = settingsStore.settings.gameDataPath;
  localGameDataPath.value = gamePath;
  if (
    !(await savePath(
      () => settingsStore.updateGameDataPath(gamePath),
      () => {
        localGameDataPath.value = previousGamePath;
      },
    ))
  ) {
    return;
  }
  if (!(await savePath(() => settingsStore.updateLogFilePath(logPath)))) return;
  pathStatusError.value = !gamePath;
  pathStatus.value = gamePath
    ? "Paths reset to the platform defaults."
    : "Paths reset, but this operating system has no known default — set them manually.";
}

function saveFailureMessage(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function surfaceSaveFailure(
  e: unknown,
  revert?: () => void,
  target: "persist" | "path" = "persist",
) {
  const message = `Settings could not be saved: ${saveFailureMessage(e)}`;
  if (target === "path") pathError.value = message;
  else persistError.value = message;
  revert?.(); // v-model locals stay flipped on failure — put them back.
  console.error("settings save failed:", e);
  return message;
}

/** Per-field sequence so a late failure/success cannot clobber a newer toggle. */
const saveSequences = new Map<string, number>();

/** Fire-and-forget settings save: revert the flipped local and show the error. */
function persist(partial: Partial<AppSettings>, revert?: () => void) {
  const key = Object.keys(partial)[0] ?? "default";
  const seq = (saveSequences.get(key) ?? 0) + 1;
  saveSequences.set(key, seq);
  const current = () => saveSequences.get(key) === seq;
  void settingsStore.updateSettings(partial, current).then((ok) => {
    if (!current()) return;
    if (ok) persistError.value = "";
    else surfaceSaveFailure(new Error("settings save failed"), revert);
  });
}

/** Awaited settings save for path handlers, with the same failure contract. */
let pathSeq = 0;

async function savePath(
  operation: () => Promise<void>,
  revert?: () => void,
): Promise<boolean> {
  const seq = ++pathSeq;
  const current = () => pathSeq === seq;
  try {
    await operation();
    if (current()) pathError.value = "";
    return true;
  } catch (e) {
    if (current()) prefsWarningForPaths(e, revert);
    return false;
  }
}

function prefsWarningForPaths(e: unknown, revert?: () => void) {
  pathStatus.value = surfaceSaveFailure(e, revert, "path");
  pathStatusError.value = true;
}

function handleAutoDetectPathsToggle() {
  const previous = settingsStore.settings.autoDetectPathsOnStartup;
  persist(
    { autoDetectPathsOnStartup: autoDetectPathsOnStartup.value },
    () => (autoDetectPathsOnStartup.value = previous),
  );
}

function handleAutoIngestToggle() {
  const previous = settingsStore.settings.autoIngestPlayerPrev;
  persist(
    { autoIngestPlayerPrev: autoIngestPlayerPrev.value },
    () => (autoIngestPlayerPrev.value = previous),
  );
}

/** Save all three archive limits together, clamped to the same minimums the
 *  backend enforces (Rust clamps to >= 1 as well). */
function handleArchiveLimitsChange() {
  const atLeast = (value: number, min: number, max: number) =>
    Math.min(max, Math.max(min, Math.floor(value || min)));
  archiveRetentionDays.value = atLeast(archiveRetentionDays.value, 1, 365);
  archiveMaxFiles.value = atLeast(archiveMaxFiles.value, 1, 200);
  archiveMaxMb.value = atLeast(archiveMaxMb.value, 1, 8192);
  const previous = {
    days: settingsStore.settings.playerLogArchiveRetentionDays,
    files: settingsStore.settings.playerLogArchiveMaxFiles,
    mb: settingsStore.settings.playerLogArchiveMaxMb,
  };
  persist(
    {
      playerLogArchiveRetentionDays: archiveRetentionDays.value,
      playerLogArchiveMaxFiles: archiveMaxFiles.value,
      playerLogArchiveMaxMb: archiveMaxMb.value,
    },
    () => {
      archiveRetentionDays.value = previous.days;
      archiveMaxFiles.value = previous.files;
      archiveMaxMb.value = previous.mb;
    },
  );
}

function handleAutoTailChatToggle() {
  const previous = settingsStore.settings.autoTailChat;
  persist(
    { autoTailChat: autoTailChat.value },
    () => (autoTailChat.value = previous),
  );
}

function handleAutoTailPlayerLogToggle() {
  const previous = settingsStore.settings.autoTailPlayerLog;
  persist(
    { autoTailPlayerLog: autoTailPlayerLog.value },
    () => (autoTailPlayerLog.value = previous),
  );
}

function handleExcludeMaxEnchantedToggle() {
  const previous = settingsStore.settings.excludeMaxEnchantedRecipes;
  persist(
    { excludeMaxEnchantedRecipes: excludeMaxEnchanted.value },
    () => (excludeMaxEnchanted.value = previous),
  );
}

function handleTimestampModeChange(mode: "local" | "server" | "utc") {
  const previous = settingsStore.settings.timestampDisplayMode;
  timestampMode.value = mode;
  persist(
    { timestampDisplayMode: mode },
    () => (timestampMode.value = previous),
  );
}

function handleHourFormatChange(value: boolean) {
  const previous = settingsStore.settings.use24HourTime;
  use24Hour.value = value;
  persist({ use24HourTime: value }, () => (use24Hour.value = previous));
}

function isActive(char: UserCharacter): boolean {
  return (
    char.character_name === settingsStore.settings.activeCharacterName &&
    char.server_name === settingsStore.settings.activeServerName
  );
}

const isUnchangedRename = computed(() => {
  const target = renameTarget.value;
  return (
    !!target &&
    renameName.value.trim() === target.character_name &&
    renameServer.value.trim() === target.server_name
  );
});

async function loadCharacters(): Promise<boolean> {
  loadingCharacters.value = true;
  try {
    characters.value = await invoke<UserCharacter[]>("get_user_characters");
    serverList.value = await invoke<string[]>("get_server_list");
    return true;
  } catch (e) {
    console.error("Failed to load user characters:", e);
    return false;
  } finally {
    loadingCharacters.value = false;
  }
}

function startRename(char: UserCharacter) {
  renameTarget.value = char;
  renameName.value = char.character_name;
  renameServer.value = char.server_name;
  renameError.value = "";
  renameDone.value = "";
  renameWarn.value = "";
}

function cancelRename() {
  renameTarget.value = null;
  renameName.value = "";
  renameServer.value = "";
  renameError.value = "";
}

async function doRename() {
  const target = renameTarget.value;
  const newName = renameName.value.trim();
  const newServer = renameServer.value.trim();
  // Same-identity submit is a backend no-op — close the form instead of
  // churning caches and flashing a Rename-X-to-X success line.
  if (!target || !newName || !newServer || renameBusy.value) return;
  if (newName === target.character_name && newServer === target.server_name) {
    cancelRename();
    return;
  }
  renameBusy.value = true;
  renameError.value = "";
  renameDone.value = "";
  renameWarn.value = "";
  // An idle-alt rename does not change the active identity: only warn about
  // a refused install when the renamed character was the active one.
  const renamedWasActive =
    settingsStore.settings.activeCharacterName === target.character_name &&
    settingsStore.settings.activeServerName === target.server_name;
  let committed = false;
  try {
    // Install the backend's post-rename settings; the backend owns the active
    // identity, so no local intent assignment or compensation is needed.
    const backend = await invoke<BackendSettings>("rename_character", {
      characterName: target.character_name,
      serverName: target.server_name,
      newCharacterName: newName,
      newServerName: newServer,
    });
    if (!settingsStore.installFromBackend(backend) && renamedWasActive) {
      renameWarn.value =
        "Renamed in the database, but a newer local settings snapshot kept a different active identity. Refresh to verify.";
    }
    committed = true;
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    if (message.includes("[settings-follow]")) {
      // DB rename committed. Re-read the authoritative identity before any
      // session work; never proceed on the pre-rename local identity.
      committed = true;
      try {
        await settingsStore.reloadFromBackend();
      } catch (reloadErr) {
        console.error("backend settings reload failed:", reloadErr);
      }
      renameWarn.value = `Renamed in the database, but follow-up failed: ${message}`;
    } else {
      renameError.value = message;
      renameBusy.value = false;
      return;
    }
  }
  if (!committed) {
    renameBusy.value = false;
    return;
  }

  try {
    // Mirror the backend identity from the reload/return value, not intent.
    const renamedIsActive =
      settingsStore.settings.activeCharacterName === newName &&
      settingsStore.settings.activeServerName === newServer;

    // Rows moved identity, not gone: clear cross-character caches and bump
    // generations so in-flight loads drop stale results. Reload the session
    // only when the renamed character is active — an idle alt stays untouched.
    characterStore.allCharacterItems = [];
    characterStore.allCharacterItemsLoaded = false;
    characterStore.allCharacterItemsGeneration++;
    characterStore.allCharacterWorkOrders = [];
    characterStore.allCharacterWorkOrdersLoaded = false;
    characterStore.allCharacterWorkOrdersGeneration++;
    if (renamedIsActive) {
      // loadAll reports false when it skipped or failed internally (it logs
      // and swallows), so warn instead of showing stale state as fresh.
      try {
        gameStateStore.resetSessionSkills();
        gameStateStore.clearLiveInventory();
        const loaded = await gameStateStore.loadAll();
        if (!loaded) {
          throw new Error("game state reload did not complete");
        }
        await characterStore.initForActiveCharacter();
        await gameStateStore.reloadCombatAndDeathsForCharacter();
      } catch (refreshErr) {
        console.error("Rename committed but state refresh failed:", refreshErr);
        const warning = `Renamed, but reloading game state failed: ${refreshErr instanceof Error ? refreshErr.message : String(refreshErr)} — switch characters to refresh.`;
        renameWarn.value = [renameWarn.value, warning]
          .filter(Boolean)
          .join(" ");
      }
    }
    renameDone.value = `Renamed ${target.character_name} (${target.server_name}) to ${newName} (${newServer}) — all history moved. Note: old export files (Reports/Character_${target.character_name}_*.json) still name the old character — remove or re-export them, or the next report scan will recreate the old identity.`;
    renameTarget.value = null;
    if (!(await loadCharacters())) {
      renameWarn.value = [
        renameWarn.value,
        "Could not refresh the character list.",
      ]
        .filter(Boolean)
        .join(" ");
    }
  } finally {
    // Keep the form disabled through the whole tail (session reload/list load).
    renameBusy.value = false;
  }
}

onMounted(loadCharacters);
</script>
