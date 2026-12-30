import { defineStore, acceptHMRUpdate } from "pinia";
import { ref, computed, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import type {
  SaveTimerInput,
  UserTimer as BackendUserTimer,
} from "../types/timer.specta";
import { useSettingsStore } from "./settingsStore";

export interface UserTimer {
  id: string;
  label: string;
  /** Duration in seconds */
  durationSecs: number;
  /** Unix timestamp (ms) when timer ends — null if paused */
  endsAt: number | null;
  /** Remaining seconds when paused — null if running */
  pausedRemaining: number | null;
  /** Whether the timer was created from a preset */
  presetId?: string;
}

export interface TimerPreset {
  id: string;
  label: string;
  /** Duration in seconds */
  durationSecs: number;
}

const STORAGE_KEY = "glogger-user-timers";
const PRESETS_KEY = "glogger-timer-presets";
const LOCAL_TIMESTAMP_RE = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2}):(\d{2})$/;

const DEFAULT_PRESETS: TimerPreset[] = [
  { id: "pudding", label: "Pudding", durationSecs: 3 * 60 * 60 },
];

function loadTimers(): UserTimer[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return raw ? JSON.parse(raw) : [];
  } catch {
    return [];
  }
}

function loadPresets(): TimerPreset[] {
  try {
    const raw = localStorage.getItem(PRESETS_KEY);
    return raw ? JSON.parse(raw) : [...DEFAULT_PRESETS];
  } catch {
    return [...DEFAULT_PRESETS];
  }
}

function saveTimers(timers: UserTimer[]) {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(timers));
}

function savePresets(presets: TimerPreset[]) {
  localStorage.setItem(PRESETS_KEY, JSON.stringify(presets));
}

function generateId(): string {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 6);
}

/** Parse backend local timestamp `YYYY-MM-DD HH:MM:SS` (no timezone suffix). */
function parseLocal(value: string): number {
  const match = LOCAL_TIMESTAMP_RE.exec(value);
  if (!match) return NaN;
  const [, year, month, day, hour, minute, second] = match;
  const y = Number(year);
  const mo = Number(month) - 1;
  const d = Number(day);
  const h = Number(hour);
  const mi = Number(minute);
  const s = Number(second);
  const date = new Date(y, mo, d, h, mi, s);
  if (
    date.getFullYear() !== y ||
    date.getMonth() !== mo ||
    date.getDate() !== d ||
    date.getHours() !== h ||
    date.getMinutes() !== mi ||
    date.getSeconds() !== s
  ) {
    return NaN;
  }
  return date.getTime();
}

/** Format ms as backend local timestamp `YYYY-MM-DD HH:MM:SS`. */
function formatLocal(ms: number): string {
  const date = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}

function numericId(id: string): number | null {
  return /^\d+$/.test(id) ? Number.parseInt(id, 10) : null;
}

function fromBackendTimer(row: BackendUserTimer, presetId?: string): UserTimer {
  const durationSecs = Number.isFinite(row.duration_seconds)
    ? Math.max(0, Math.trunc(row.duration_seconds))
    : 0;
  const startedMs = parseLocal(row.started_at);
  let endsAt: number | null;
  let pausedRemaining: number | null;
  if (row.paused_at == null) {
    endsAt =
      (Number.isFinite(startedMs) ? startedMs : Date.now()) +
      durationSecs * 1000;
    pausedRemaining = null;
  } else {
    const pausedMs = parseLocal(row.paused_at);
    endsAt = null;
    if (Number.isFinite(startedMs) && Number.isFinite(pausedMs)) {
      const elapsedSecs = Math.round((pausedMs - startedMs) / 1000);
      pausedRemaining = Math.min(
        durationSecs,
        Math.max(0, durationSecs - elapsedSecs),
      );
    } else {
      pausedRemaining = durationSecs;
    }
  }
  const timer: UserTimer = {
    id: String(row.id),
    label: row.label,
    durationSecs,
    endsAt,
    pausedRemaining,
  };
  if (presetId !== undefined) timer.presetId = presetId;
  return timer;
}

function activeIdentity(): {
  characterName: string;
  serverName: string;
} | null {
  const settingsStore = useSettingsStore();
  const characterName = settingsStore.settings.activeCharacterName;
  if (!characterName) return null;
  return {
    characterName,
    serverName: settingsStore.settings.activeServerName ?? "",
  };
}

export const useTimerStore = defineStore("user-timers", () => {
  const timers = ref<UserTimer[]>(loadTimers());
  const presets = ref<TimerPreset[]>(loadPresets());
  const now = ref(Date.now());
  const error = ref<string | null>(null);
  const settingsStore = useSettingsStore();

  let tickInterval: ReturnType<typeof setInterval> | null = null;
  let loadGeneration = 0;

  function startTicking() {
    if (tickInterval) return;
    tickInterval = setInterval(() => {
      now.value = Date.now();
    }, 1000);
  }

  function stopTicking() {
    if (tickInterval) {
      clearInterval(tickInterval);
      tickInterval = null;
    }
  }

  /** Get remaining seconds for a timer (negative = expired) */
  function getRemaining(timer: UserTimer): number {
    if (timer.pausedRemaining != null) return timer.pausedRemaining;
    if (timer.endsAt == null) return 0;
    return Math.ceil((timer.endsAt - now.value) / 1000);
  }

  /** All timers with computed remaining time, sorted: running first, then expired */
  const timersWithRemaining = computed(() => {
    return timers.value
      .map((t) => ({
        ...t,
        remaining: getRemaining(t),
        isRunning: t.endsAt != null && t.pausedRemaining == null,
        isPaused: t.pausedRemaining != null,
        isExpired:
          t.endsAt != null && t.pausedRemaining == null && getRemaining(t) <= 0,
      }))
      .sort((a, b) => {
        // Expired first, then running (nearest expiry first), then paused
        if (a.isExpired && !b.isExpired) return -1;
        if (!a.isExpired && b.isExpired) return 1;
        if (a.isRunning && !b.isRunning) return -1;
        if (!a.isRunning && b.isRunning) return 1;
        return a.remaining - b.remaining;
      });
  });

  const hasActiveTimers = computed(() =>
    timers.value.some((t) => t.endsAt != null && t.pausedRemaining == null),
  );

  async function loadUserTimers(): Promise<void> {
    const identity = activeIdentity();
    if (!identity) return;
    const generation = ++loadGeneration;
    error.value = null;
    try {
      const rows = await invoke<BackendUserTimer[]>("get_user_timers", {
        characterName: identity.characterName,
        serverName: identity.serverName,
      });
      if (generation !== loadGeneration) return;
      const current = activeIdentity();
      if (
        !current ||
        current.characterName !== identity.characterName ||
        current.serverName !== identity.serverName
      ) {
        return;
      }
      const presetIds = new Map<string, string>();
      for (const timer of timers.value) {
        if (timer.presetId !== undefined) {
          presetIds.set(timer.id, timer.presetId);
        }
      }
      timers.value = rows.map((row) =>
        fromBackendTimer(row, presetIds.get(String(row.id))),
      );
      saveTimers(timers.value);
      error.value = null;
      if (hasActiveTimers.value) startTicking();
      else stopTicking();
    } catch (err) {
      error.value = String(err);
      console.warn("Failed to load user timers:", err);
    }
  }

  async function persistTimer(
    timer: UserTimer,
    startedAt: string,
    pausedAt: string | null,
    tempId?: string,
  ): Promise<void> {
    const identity = activeIdentity();
    if (!identity) return;
    const input: SaveTimerInput = {
      id: tempId ? null : numericId(timer.id),
      label: timer.label,
      duration_seconds: timer.durationSecs,
      started_at: startedAt,
      paused_at: pausedAt,
      area_key: null,
      source: "manual",
    };
    const lookupId = tempId ?? timer.id;
    const snapshot = {
      label: timer.label,
      durationSecs: timer.durationSecs,
      endsAt: timer.endsAt,
      pausedRemaining: timer.pausedRemaining,
    };
    try {
      const row = await invoke<BackendUserTimer>("save_user_timer", {
        characterName: identity.characterName,
        serverName: identity.serverName,
        timer: input,
      });
      const current = activeIdentity();
      if (
        !current ||
        current.characterName !== identity.characterName ||
        current.serverName !== identity.serverName
      ) {
        return;
      }
      const existing = timers.value.find((t) => t.id === lookupId);
      if (!existing) {
        // The timer was removed while its insert was in flight — drop the
        // newly created backend row instead of resurrecting it on next load.
        if (tempId && row.id != null) {
          void invoke("delete_user_timer", { id: row.id }).catch((err) => {
            error.value = String(err);
            console.warn("Failed to clean up user timer:", err);
          });
        }
        return;
      }
      const mapped = fromBackendTimer(row, existing.presetId);
      const unchanged =
        existing.label === snapshot.label &&
        existing.durationSecs === snapshot.durationSecs &&
        existing.endsAt === snapshot.endsAt &&
        existing.pausedRemaining === snapshot.pausedRemaining;
      if (unchanged) {
        Object.assign(existing, mapped);
      } else if (tempId) {
        existing.id = mapped.id;
      }
      saveTimers(timers.value);
      error.value = null;
    } catch (err) {
      error.value = String(err);
      console.warn("Failed to save user timer:", err);
    }
  }

  function addTimer(label: string, durationSecs: number, presetId?: string) {
    const nowMs = Date.now();
    const tempId = generateId();
    const timer: UserTimer = {
      id: tempId,
      label,
      durationSecs,
      endsAt: nowMs + durationSecs * 1000,
      pausedRemaining: null,
      presetId,
    };
    timers.value.push(timer);
    saveTimers(timers.value);
    startTicking();
    void persistTimer(timer, formatLocal(nowMs), null, tempId);
  }

  function pauseTimer(id: string) {
    const timer = timers.value.find((t) => t.id === id);
    if (!timer || timer.endsAt == null || timer.pausedRemaining != null) return;
    const nowMs = Date.now();
    timer.pausedRemaining = Math.max(
      0,
      Math.ceil((timer.endsAt - nowMs) / 1000),
    );
    timer.endsAt = null;
    saveTimers(timers.value);
    const elapsedMs = (timer.durationSecs - timer.pausedRemaining) * 1000;
    void persistTimer(
      timer,
      formatLocal(nowMs - elapsedMs),
      formatLocal(nowMs),
    );
  }

  function resumeTimer(id: string) {
    const timer = timers.value.find((t) => t.id === id);
    if (!timer || timer.pausedRemaining == null) return;
    const nowMs = Date.now();
    const remaining = timer.pausedRemaining;
    timer.endsAt = nowMs + remaining * 1000;
    timer.pausedRemaining = null;
    saveTimers(timers.value);
    startTicking();
    const elapsedMs = (timer.durationSecs - remaining) * 1000;
    void persistTimer(timer, formatLocal(nowMs - elapsedMs), null);
  }

  function restartTimer(id: string) {
    const timer = timers.value.find((t) => t.id === id);
    if (!timer) return;
    const nowMs = Date.now();
    timer.endsAt = nowMs + timer.durationSecs * 1000;
    timer.pausedRemaining = null;
    saveTimers(timers.value);
    startTicking();
    void persistTimer(timer, formatLocal(nowMs), null);
  }

  function removeTimer(id: string) {
    const index = timers.value.findIndex((t) => t.id === id);
    if (index < 0) return;
    const removed = timers.value.splice(index, 1)[0];
    saveTimers(timers.value);
    if (!hasActiveTimers.value) stopTicking();
    const numeric = numericId(id);
    if (numeric == null) return;
    void invoke("delete_user_timer", { id: numeric }).catch((err) => {
      error.value = String(err);
      console.warn("Failed to delete user timer:", err);
      // Keep the last-known timer when the backend delete fails.
      if (!timers.value.some((t) => t.id === removed.id)) {
        timers.value.splice(Math.min(index, timers.value.length), 0, removed);
        saveTimers(timers.value);
        if (hasActiveTimers.value) startTicking();
      }
    });
  }

  function addPreset(label: string, durationSecs: number) {
    presets.value.push({ id: generateId(), label, durationSecs });
    savePresets(presets.value);
  }

  function removePreset(id: string) {
    presets.value = presets.value.filter((p) => p.id !== id);
    savePresets(presets.value);
  }

  function resetPresets() {
    presets.value = [...DEFAULT_PRESETS];
    savePresets(presets.value);
  }

  // Reload timers whenever the active character/server identity changes.
  watch(
    [
      () => settingsStore.settings.activeCharacterName,
      () => settingsStore.settings.activeServerName,
    ],
    () => {
      void loadUserTimers();
    },
  );

  // Start ticking if there are active timers on load.
  if (hasActiveTimers.value) startTicking();
  void loadUserTimers();

  return {
    timers,
    presets,
    now,
    error,
    timersWithRemaining,
    hasActiveTimers,
    loadUserTimers,
    addTimer,
    pauseTimer,
    resumeTimer,
    restartTimer,
    removeTimer,
    addPreset,
    removePreset,
    resetPresets,
    startTicking,
    stopTicking,
  };
});

if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useTimerStore, import.meta.hot));
}
