import { defineStore, acceptHMRUpdate } from "pinia";
import { ref, computed, toRaw, watch } from "vue";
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

interface TimerIdentity {
  characterName: string;
  serverName: string;
}

const STORAGE_KEY_PREFIX = "glogger-user-timers:";
const PRESETS_KEY = "glogger-timer-presets";
const LOCAL_TIMESTAMP_RE = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2}):(\d{2})$/;

const DEFAULT_PRESETS: TimerPreset[] = [
  { id: "pudding", label: "Pudding", durationSecs: 3 * 60 * 60 },
];

/** Per-character/server cache key so timers never leak across identities. */
function storageKeyFor(identity: TimerIdentity): string {
  return `${STORAGE_KEY_PREFIX}${encodeURIComponent(identity.characterName)}@${encodeURIComponent(identity.serverName)}`;
}

/** Durable per-identity failure token list: survives restart so unsynced
 * optimistic timers are not overwritten by a backend load. */
function failedStorageKey(key: string): string {
  return `${key}:failed`;
}

function readFailedTokens(key: string): Set<string> {
  try {
    const raw = localStorage.getItem(failedStorageKey(key));
    const parsed = raw ? JSON.parse(raw) : [];
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((x): x is string => typeof x === "string"));
  } catch {
    return new Set();
  }
}

/** Durable temp-id -> backend-id alias map per identity, so a post-insert
 * local failure can retry with an UPDATE instead of re-inserting a duplicate. */
function aliasesStorageKey(key: string): string {
  return `${key}:aliases`;
}

function readAliases(key: string): Map<string, string> {
  try {
    const raw = localStorage.getItem(aliasesStorageKey(key));
    const parsed = raw ? JSON.parse(raw) : null;
    const aliases = new Map<string, string>();
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return aliases;
    }
    for (const [oldId, newId] of Object.entries(parsed)) {
      if (typeof newId === "string") aliases.set(oldId, newId);
    }
    return aliases;
  } catch {
    return new Map();
  }
}

function loadTimers(key: string | null): UserTimer[] {
  if (!key) return [];
  try {
    const raw = localStorage.getItem(key);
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

function saveTimers(key: string | null, timers: UserTimer[]) {
  if (!key) return;
  localStorage.setItem(key, JSON.stringify(timers));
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

function activeIdentity(): TimerIdentity | null {
  const settingsStore = useSettingsStore();
  const characterName = settingsStore.settings.activeCharacterName;
  const serverName = settingsStore.settings.activeServerName;
  if (!characterName || !serverName) return null;
  return { characterName, serverName };
}

export const useTimerStore = defineStore("user-timers", () => {
  const settingsStore = useSettingsStore();
  const initialIdentity = activeIdentity();
  let ownerKey: string | null = initialIdentity
    ? storageKeyFor(initialIdentity)
    : null;
  const timers = ref<UserTimer[]>(loadTimers(ownerKey));
  const presets = ref<TimerPreset[]>(loadPresets());
  const now = ref(Date.now());
  const error = ref<string | null>(null);

  let tickInterval: ReturnType<typeof setInterval> | null = null;
  let loadGeneration = 0;
  let mutationVersion = 0;
  let pendingOps = 0;
  let reloadAfterOps = false;
  const failedTimersByKey = new Map<string, Set<string>>();
  let persistenceChain: Promise<void> = Promise.resolve();
  const removedTimerIds = new Set<string>();
  const removedTimerIndex = new Map<string, number>();
  const tempIdAliasesByKey = new Map<string, Map<string, string>>();

  function aliasesFor(key: string): Map<string, string> {
    let aliases = tempIdAliasesByKey.get(key);
    if (!aliases) {
      aliases = new Map();
      tempIdAliasesByKey.set(key, aliases);
    }
    return aliases;
  }

  function resolveAlias(key: string, id: string): string {
    return tempIdAliasesByKey.get(key)?.get(id) ?? id;
  }

  function writeAliases(key: string, aliases: Map<string, string>) {
    try {
      if (aliases.size === 0) localStorage.removeItem(aliasesStorageKey(key));
      else
        localStorage.setItem(
          aliasesStorageKey(key),
          JSON.stringify(Object.fromEntries(aliases)),
        );
    } catch (err) {
      error.value = String(err);
      console.warn("Failed to persist timer id aliases:", err);
    }
  }

  function recordAlias(key: string, oldId: string, newId: string) {
    if (oldId === newId || numericId(oldId) != null) return;
    const aliases = aliasesFor(key);
    if (aliases.get(oldId) === newId) return;
    aliases.set(oldId, newId);
    writeAliases(key, aliases);
  }

  function mergePersistedAliases(key: string) {
    const persisted = readAliases(key);
    if (persisted.size === 0) return;
    const aliases = aliasesFor(key);
    for (const [oldId, newId] of persisted) {
      if (!aliases.has(oldId)) aliases.set(oldId, newId);
    }
  }

  function writeFailedTokens(key: string, set: Set<string>) {
    try {
      if (set.size === 0) localStorage.removeItem(failedStorageKey(key));
      else
        localStorage.setItem(failedStorageKey(key), JSON.stringify([...set]));
    } catch (err) {
      error.value = String(err);
      console.warn("Failed to persist timer failure state:", err);
    }
  }

  function mergePersistedFailures(key: string) {
    const persisted = readFailedTokens(key);
    if (persisted.size === 0) return;
    const existing = failedTimersByKey.get(key);
    if (existing) {
      for (const token of persisted) existing.add(token);
    } else {
      failedTimersByKey.set(key, persisted);
    }
  }

  function markFailed(key: string, token: string) {
    const set = failedTimersByKey.get(key) ?? new Set<string>();
    set.add(token);
    failedTimersByKey.set(key, set);
    writeFailedTokens(key, set);
  }

  function clearFailed(key: string, token: string) {
    const set = failedTimersByKey.get(key);
    if (!set) return;
    set.delete(token);
    set.delete(resolveAlias(key, token));
    if (set.size === 0) failedTimersByKey.delete(key);
    writeFailedTokens(key, set);
  }

  function hasFailed(key: string): boolean {
    return (failedTimersByKey.get(key)?.size ?? 0) > 0;
  }

  if (ownerKey) {
    mergePersistedFailures(ownerKey);
    mergePersistedAliases(ownerKey);
  }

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

  function syncTicking() {
    if (hasActiveTimers.value) startTicking();
    else stopTicking();
  }

  function currentKey(): string | null {
    const identity = activeIdentity();
    return identity ? storageKeyFor(identity) : null;
  }

  function isCurrentIdentity(key: string): boolean {
    return ownerKey === key && currentKey() === key;
  }

  /** Active identity that owns the visible timers, or null. */
  function ownerIdentity(): TimerIdentity | null {
    const identity = activeIdentity();
    if (!identity) return null;
    return storageKeyFor(identity) === ownerKey ? identity : null;
  }

  function restoreTimerToOwner(key: string, timer: UserTimer, index: number) {
    if (isCurrentIdentity(key)) {
      if (!timers.value.some((t) => t.id === timer.id)) {
        timers.value.splice(Math.min(index, timers.value.length), 0, timer);
        mutationVersion++;
      }
      saveTimers(key, timers.value);
      syncTicking();
      return;
    }
    const cached = loadTimers(key);
    if (!cached.some((t) => t.id === timer.id)) {
      cached.splice(Math.min(index, cached.length), 0, timer);
    }
    saveTimers(key, cached);
  }

  function adoptIdInCache(
    key: string,
    oldId: string,
    mapped: UserTimer,
    presetId?: string,
  ) {
    const cached = loadTimers(key);
    const entry = cached.find((t) => t.id === oldId);
    if (entry) {
      entry.id = mapped.id;
      if (entry.presetId === undefined && presetId !== undefined) {
        entry.presetId = presetId;
      }
    } else if (
      !removedTimerIds.has(oldId) &&
      !removedTimerIds.has(resolveAlias(key, oldId)) &&
      !removedTimerIds.has(mapped.id) &&
      !cached.some((t) => t.id === mapped.id)
    ) {
      cached.push(presetId !== undefined ? { ...mapped, presetId } : mapped);
    }
    saveTimers(key, cached);
  }

  function enqueuePersistence(task: () => Promise<void>): void {
    pendingOps++;
    persistenceChain = persistenceChain
      .then(task, task)
      .catch((err) => {
        error.value = String(err);
        console.warn("Failed to persist user timer:", err);
      })
      .finally(() => {
        pendingOps--;
        if (pendingOps === 0 && reloadAfterOps) {
          reloadAfterOps = false;
          const reloadKey = ownerKey;
          if (reloadKey === null || !hasFailed(reloadKey)) {
            void loadUserTimers();
          }
        }
      });
  }

  async function loadUserTimers(): Promise<void> {
    const identity = activeIdentity();
    const generation = ++loadGeneration;
    if (!identity) {
      ownerKey = null;
      timers.value = [];
      stopTicking();
      error.value = null;
      return;
    }
    const key = storageKeyFor(identity);
    if (ownerKey !== key) {
      ownerKey = key;
      mergePersistedFailures(key);
      mergePersistedAliases(key);
      timers.value = loadTimers(key);
      if (!hasFailed(key)) error.value = null;
      syncTicking();
    }
    const versionAtStart = mutationVersion;
    try {
      const rows = await invoke<BackendUserTimer[]>("get_user_timers", {
        characterName: identity.characterName,
        serverName: identity.serverName,
      });
      if (generation !== loadGeneration || !isCurrentIdentity(key)) return;
      if (
        mutationVersion !== versionAtStart ||
        pendingOps > 0 ||
        hasFailed(key)
      ) {
        // A local action raced the fetch: keep optimistic state and reload
        // once queued persistence settles instead of clobbering it. A failure
        // recorded during or before this load also blocks applying stale rows.
        if (pendingOps > 0) {
          reloadAfterOps = true;
        } else if (!hasFailed(key)) {
          void loadUserTimers();
        }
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
      saveTimers(key, timers.value);
      error.value = null;
      syncTicking();
    } catch (err) {
      if (generation !== loadGeneration || !isCurrentIdentity(key)) return;
      error.value = String(err);
      console.warn("Failed to load user timers:", err);
    }
  }

  function persistTimer(
    target: UserTimer,
    identity: TimerIdentity,
    startedAt: string,
    pausedAt: string | null,
  ): void {
    const key = storageKeyFor(identity);
    const rawTarget = toRaw(target);
    const originalId = target.id;
    const hadTempId =
      numericId(originalId) == null || numericId(rawTarget.id) == null;
    const snapshot = {
      label: target.label,
      durationSecs: target.durationSecs,
      endsAt: target.endsAt,
      pausedRemaining: target.pausedRemaining,
    };
    enqueuePersistence(async () => {
      const resolveId = (id: string) => resolveAlias(key, id);
      const attemptToken = resolveId(originalId);
      const resolvedOriginalId = attemptToken;
      const resolvedTargetId = resolveId(rawTarget.id);
      const findTimer = () =>
        timers.value.find(
          (t) =>
            toRaw(t) === rawTarget ||
            t.id === originalId ||
            t.id === resolvedOriginalId ||
            t.id === rawTarget.id ||
            t.id === resolvedTargetId,
        );
      if (
        removedTimerIds.has(originalId) ||
        removedTimerIds.has(rawTarget.id) ||
        removedTimerIds.has(resolvedOriginalId) ||
        removedTimerIds.has(resolvedTargetId)
      ) {
        return;
      }
      const existing = findTimer();
      const timerState = existing ?? rawTarget;
      const idAtSave = numericId(resolveId(timerState.id));
      const input: SaveTimerInput = {
        id: idAtSave,
        label: snapshot.label,
        duration_seconds: snapshot.durationSecs,
        started_at: startedAt,
        paused_at: pausedAt,
        area_key: null,
        source: "manual",
      };
      try {
        const row = await invoke<BackendUserTimer>("save_user_timer", {
          characterName: identity.characterName,
          serverName: identity.serverName,
          timer: input,
        });
        const removedNow = (id: string) =>
          removedTimerIds.has(id) || removedTimerIds.has(resolveId(id));
        const wasRemoved = removedNow(originalId) || removedNow(rawTarget.id);
        if (wasRemoved) {
          if (idAtSave == null && row.id != null) {
            // The timer was removed while its insert was in flight — clean up
            // the row inside the serialized queue. The removal tombstone stays
            // until removeTimer's terminal queue task clears it so queued
            // saves behind this insert still abort.
            try {
              await invoke("delete_user_timer", {
                characterName: identity.characterName,
                serverName: identity.serverName,
                id: row.id,
              });
              clearFailed(key, attemptToken);
            } catch (err) {
              const mapped = fromBackendTimer(row, rawTarget.presetId);
              markFailed(key, attemptToken);
              if (isCurrentIdentity(key)) error.value = String(err);
              console.warn("Failed to clean up user timer:", err);
              recordAlias(key, originalId, mapped.id);
              recordAlias(key, rawTarget.id, mapped.id);
              rawTarget.id = mapped.id;
              const restoreIndex =
                removedTimerIndex.get(originalId) ?? timers.value.length;
              removedTimerIds.delete(originalId);
              removedTimerIds.delete(rawTarget.id);
              removedTimerIndex.delete(originalId);
              restoreTimerToOwner(key, rawTarget, restoreIndex);
            }
          }
          return;
        }
        const mapped = fromBackendTimer(
          row,
          existing?.presetId ?? rawTarget.presetId,
        );
        if (idAtSave == null || hadTempId) {
          recordAlias(key, originalId, mapped.id);
          recordAlias(key, rawTarget.id, mapped.id);
          rawTarget.id = mapped.id;
        }
        if (isCurrentIdentity(key)) {
          const current = findTimer();
          if (current) {
            const unchanged =
              current.label === snapshot.label &&
              current.durationSecs === snapshot.durationSecs &&
              current.endsAt === snapshot.endsAt &&
              current.pausedRemaining === snapshot.pausedRemaining;
            if (unchanged) {
              Object.assign(current, mapped);
            } else if (numericId(current.id) == null) {
              // A newer local action raced this save; keep its optimistic
              // state but adopt the backend id so follow-ups update it.
              current.id = mapped.id;
            }
            saveTimers(key, timers.value);
          } else if (idAtSave == null || hadTempId) {
            adoptIdInCache(key, originalId, mapped, rawTarget.presetId);
          }
        } else if (idAtSave == null || hadTempId) {
          // Adopt the id on the owning identity's cache even if the user has
          // switched to another character while the insert was in flight.
          adoptIdInCache(key, originalId, mapped, rawTarget.presetId);
        }
        clearFailed(key, attemptToken);
      } catch (err) {
        const resolvedAttemptToken = resolveId(attemptToken);
        if (resolvedAttemptToken !== attemptToken) {
          clearFailed(key, attemptToken);
        }
        markFailed(key, resolvedAttemptToken);
        if (isCurrentIdentity(key)) error.value = String(err);
        console.warn("Failed to save user timer:", err);
      }
    });
  }

  function addTimer(label: string, durationSecs: number, presetId?: string) {
    const identity = ownerIdentity();
    if (!identity) return;
    const key = storageKeyFor(identity);
    const nowMs = Date.now();
    const timer: UserTimer = {
      id: generateId(),
      label,
      durationSecs,
      endsAt: nowMs + durationSecs * 1000,
      pausedRemaining: null,
      presetId,
    };
    timers.value.push(timer);
    mutationVersion++;
    saveTimers(key, timers.value);
    syncTicking();
    persistTimer(timer, identity, formatLocal(nowMs), null);
  }

  function pauseTimer(id: string) {
    const identity = ownerIdentity();
    if (!identity) return;
    const timer = timers.value.find((t) => t.id === id);
    if (!timer || timer.endsAt == null || timer.pausedRemaining != null) return;
    const nowMs = Date.now();
    const remaining = Math.max(0, Math.ceil((timer.endsAt - nowMs) / 1000));
    timer.pausedRemaining = remaining;
    timer.endsAt = null;
    mutationVersion++;
    saveTimers(storageKeyFor(identity), timers.value);
    const elapsedMs = (timer.durationSecs - remaining) * 1000;
    persistTimer(
      timer,
      identity,
      formatLocal(nowMs - elapsedMs),
      formatLocal(nowMs),
    );
  }

  function resumeTimer(id: string) {
    const identity = ownerIdentity();
    if (!identity) return;
    const timer = timers.value.find((t) => t.id === id);
    if (!timer || timer.pausedRemaining == null) return;
    const nowMs = Date.now();
    const remaining = timer.pausedRemaining;
    timer.endsAt = nowMs + remaining * 1000;
    timer.pausedRemaining = null;
    mutationVersion++;
    saveTimers(storageKeyFor(identity), timers.value);
    syncTicking();
    const elapsedMs = (timer.durationSecs - remaining) * 1000;
    persistTimer(timer, identity, formatLocal(nowMs - elapsedMs), null);
  }

  function restartTimer(id: string) {
    const identity = ownerIdentity();
    if (!identity) return;
    const timer = timers.value.find((t) => t.id === id);
    if (!timer) return;
    const nowMs = Date.now();
    timer.endsAt = nowMs + timer.durationSecs * 1000;
    timer.pausedRemaining = null;
    mutationVersion++;
    saveTimers(storageKeyFor(identity), timers.value);
    syncTicking();
    persistTimer(timer, identity, formatLocal(nowMs), null);
  }

  function removeTimer(id: string) {
    const identity = ownerIdentity();
    if (!identity) return;
    const key = storageKeyFor(identity);
    const index = timers.value.findIndex((t) => t.id === id);
    if (index < 0) return;
    const removed = timers.value.splice(index, 1)[0];
    removedTimerIds.add(id);
    removedTimerIndex.set(id, index);
    mutationVersion++;
    saveTimers(key, timers.value);
    syncTicking();
    const numeric = numericId(id);
    if (numeric == null) {
      // No backend row exists yet; a terminal queue task after any pending
      // inserts clears the tombstone once queued saves have drained.
      enqueuePersistence(async () => {
        removedTimerIds.delete(id);
        removedTimerIndex.delete(id);
        clearFailed(key, id);
      });
      return;
    }
    enqueuePersistence(async () => {
      try {
        await invoke("delete_user_timer", {
          characterName: identity.characterName,
          serverName: identity.serverName,
          id: numeric,
        });
        removedTimerIds.delete(id);
        removedTimerIndex.delete(id);
        clearFailed(key, id);
      } catch (err) {
        markFailed(key, id);
        console.warn("Failed to delete user timer:", err);
        removedTimerIds.delete(id);
        removedTimerIndex.delete(id);
        if (isCurrentIdentity(key)) error.value = String(err);
        // Keep the last-known timer when the backend delete fails, even if the
        // user switched identity while the delete was in flight.
        restoreTimerToOwner(key, removed, index);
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
