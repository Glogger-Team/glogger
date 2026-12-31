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
  /** Stable frontend idempotency key for backend inserts. */
  clientId?: string;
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
const LEGACY_STORAGE_KEY = "glogger-user-timers";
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

/** Durable pending-delete markers survive a crash between local removal and
 * backend cleanup so deleted timers cannot resurrect from backend rows. */
function pendingDeletesStorageKey(key: string): string {
  return `${key}:pendingDeletes`;
}

function readPendingDeletes(key: string): Set<string> {
  try {
    const raw = localStorage.getItem(pendingDeletesStorageKey(key));
    const parsed = raw ? JSON.parse(raw) : [];
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((x): x is string => typeof x === "string"));
  } catch {
    return new Set();
  }
}

function writePendingDeletes(key: string, set: Set<string>) {
  if (set.size === 0) localStorage.removeItem(pendingDeletesStorageKey(key));
  else
    localStorage.setItem(
      pendingDeletesStorageKey(key),
      JSON.stringify([...set]),
    );
}

function isValidTimer(value: unknown): value is UserTimer {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const t = value as Record<string, unknown>;
  return (
    typeof t.id === "string" &&
    typeof t.label === "string" &&
    typeof t.durationSecs === "number" &&
    Number.isFinite(t.durationSecs) &&
    t.durationSecs >= 0 &&
    (t.endsAt === null ||
      (typeof t.endsAt === "number" && Number.isFinite(t.endsAt))) &&
    (t.pausedRemaining === null ||
      (typeof t.pausedRemaining === "number" &&
        Number.isFinite(t.pausedRemaining))) &&
    (t.presetId === undefined || typeof t.presetId === "string") &&
    (t.clientId === undefined || typeof t.clientId === "string")
  );
}

function loadTimers(key: string | null): UserTimer[] {
  if (!key) return [];
  try {
    const raw = localStorage.getItem(key);
    const parsed = raw ? JSON.parse(raw) : [];
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(isValidTimer);
  } catch {
    return [];
  }
}

function readLegacyTimers(): UserTimer[] {
  try {
    const raw = localStorage.getItem(LEGACY_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(isValidTimer);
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
  if (row.client_id) timer.clientId = row.client_id;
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
  const errorsByKey = new Map<string, string | null>();

  let tickInterval: ReturnType<typeof setInterval> | null = null;
  let loadGeneration = 0;
  let mutationVersion = 0;
  let pendingOps = 0;
  let reloadAfterOps = false;
  const failedTimersByKey = new Map<string, Set<string>>();
  let persistenceChain: Promise<void> = Promise.resolve();
  const removedTimerIds = new Set<string>();
  const removedTimerIndex = new Map<string, number>();
  const removedTimerSnapshots = new Map<string, UserTimer>();
  const tempIdAliasesByKey = new Map<string, Map<string, string>>();
  const pendingDeletesByKey = new Map<string, Set<string>>();
  const forgottenEpochByKey = new Map<string, number>();

  function keyEpoch(key: string): number {
    return forgottenEpochByKey.get(key) ?? 0;
  }

  function isForgotten(key: string, epoch: number): boolean {
    return keyEpoch(key) !== epoch;
  }

  function setErrorForKey(key: string | null, message: string | null) {
    if (key) {
      if (message == null) errorsByKey.delete(key);
      else errorsByKey.set(key, message);
      if (key === ownerKey) error.value = message;
      return;
    }
    error.value = message;
  }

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
      setErrorForKey(key, String(err));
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
      setErrorForKey(key, String(err));
      console.warn("Failed to persist timer failure state:", err);
    }
  }

  function mergePersistedFailures(key: string) {
    // In-memory state is authoritative once touched in this session; unioning
    // a stale persisted token back in would resurrect a cleared failure after a
    // failed localStorage write.
    if (failedTimersByKey.has(key)) return;
    const persisted = readFailedTokens(key);
    if (persisted.size === 0) return;
    failedTimersByKey.set(key, persisted);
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
    const resolved = resolveAlias(key, token);
    set.delete(token);
    set.delete(resolved);
    const aliases = tempIdAliasesByKey.get(key);
    if (aliases) {
      for (const [oldId, newId] of aliases) {
        if (
          oldId === token ||
          oldId === resolved ||
          newId === token ||
          newId === resolved
        ) {
          set.delete(oldId);
          set.delete(newId);
        }
      }
    }
    // Keep the (possibly empty) set so in-memory state stays authoritative.
    failedTimersByKey.set(key, set);
    writeFailedTokens(key, set);
  }

  function hasFailed(key: string): boolean {
    return (failedTimersByKey.get(key)?.size ?? 0) > 0;
  }

  function pendingDeletesFor(key: string): Set<string> {
    let set = pendingDeletesByKey.get(key);
    if (!set) {
      set = new Set();
      pendingDeletesByKey.set(key, set);
    }
    return set;
  }

  function mergePersistedPendingDeletes(key: string) {
    if (pendingDeletesByKey.has(key)) return;
    const persisted = readPendingDeletes(key);
    if (persisted.size === 0) return;
    pendingDeletesByKey.set(key, persisted);
  }

  function markPendingDelete(key: string, token: string) {
    const set = pendingDeletesFor(key);
    set.add(token);
    try {
      writePendingDeletes(key, set);
    } catch (err) {
      setErrorForKey(key, String(err));
      console.warn("Failed to persist timer pending-delete markers:", err);
    }
  }

  function clearPendingDelete(key: string, token: string) {
    const set = pendingDeletesByKey.get(key);
    if (!set) return;
    const resolved = resolveAlias(key, token);
    set.delete(token);
    set.delete(resolved);
    const aliases = tempIdAliasesByKey.get(key);
    if (aliases) {
      for (const [oldId, newId] of aliases) {
        if (
          oldId === token ||
          oldId === resolved ||
          newId === token ||
          newId === resolved
        ) {
          set.delete(oldId);
          set.delete(newId);
        }
      }
    }
    try {
      writePendingDeletes(key, set);
    } catch (err) {
      setErrorForKey(key, String(err));
      console.warn("Failed to persist timer pending-delete markers:", err);
    }
  }

  function pruneFailedTokens(key: string, liveTimers: UserTimer[]) {
    const set = failedTimersByKey.get(key);
    if (!set || set.size === 0) return;
    const pending = pendingDeletesByKey.get(key);
    const aliases = tempIdAliasesByKey.get(key);
    const liveIds = new Set<string>();
    for (const t of liveTimers) {
      liveIds.add(t.id);
      if (t.clientId) liveIds.add(t.clientId);
      const resolved = aliases?.get(t.id);
      if (resolved) liveIds.add(resolved);
      if (t.clientId) {
        const resolvedClient = aliases?.get(t.clientId);
        if (resolvedClient) liveIds.add(resolvedClient);
      }
    }
    let changed = false;
    for (const token of [...set]) {
      const resolved = aliases?.get(token) ?? token;
      const isPending = pending?.has(token) || pending?.has(resolved);
      let aliasRelated = false;
      if (aliases) {
        for (const [oldId, newId] of aliases) {
          if (
            oldId === token ||
            newId === token ||
            oldId === resolved ||
            newId === resolved
          ) {
            if (liveIds.has(oldId) || liveIds.has(newId)) {
              aliasRelated = true;
              break;
            }
          }
        }
      }
      const isLive =
        liveIds.has(token) || liveIds.has(resolved) || aliasRelated;
      if (!isLive && !isPending) {
        set.delete(token);
        changed = true;
      }
    }
    if (changed) writeFailedTokens(key, set);
  }

  if (ownerKey) {
    mergePersistedFailures(ownerKey);
    mergePersistedAliases(ownerKey);
    mergePersistedPendingDeletes(ownerKey);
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
      if (entry.clientId === undefined && mapped.clientId !== undefined) {
        entry.clientId = mapped.clientId;
      }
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
        setErrorForKey(ownerKey, String(err));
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

  async function reconcilePendingDeletes(
    key: string,
    rows: BackendUserTimer[],
    identity: TimerIdentity,
    epoch: number,
  ): Promise<{ rows: BackendUserTimer[]; hadFailures: boolean }> {
    const pending = pendingDeletesByKey.get(key);
    if (!pending || pending.size === 0) return { rows, hadFailures: false };
    const aliases = tempIdAliasesByKey.get(key);
    const kept: BackendUserTimer[] = [];
    let hadFailures = false;
    const failedRowTokens = new Set<string>();

    for (const row of rows) {
      if (isForgotten(key, epoch)) return { rows: kept, hadFailures: true };
      const rowId = String(row.id);
      const clientId = row.client_id ?? undefined;
      const isPending =
        pending.has(rowId) ||
        (clientId !== undefined && pending.has(clientId)) ||
        (clientId !== undefined && pending.has(aliases?.get(clientId) ?? "")) ||
        [...pending].some((token) => aliases?.get(token) === rowId);

      if (!isPending) {
        kept.push(row);
        continue;
      }

      try {
        await invoke("delete_user_timer", {
          characterName: identity.characterName,
          serverName: identity.serverName,
          id: row.id,
        });
        if (isForgotten(key, epoch)) return { rows: kept, hadFailures: true };
        clearPendingDelete(key, rowId);
        if (clientId) clearPendingDelete(key, clientId);
        clearFailed(key, rowId);
        if (clientId) clearFailed(key, clientId);
      } catch (err) {
        if (isForgotten(key, epoch)) return { rows: kept, hadFailures: true };
        hadFailures = true;
        failedRowTokens.add(rowId);
        if (clientId) failedRowTokens.add(clientId);
        setErrorForKey(key, String(err));
        console.warn("Failed to reconcile pending timer delete:", err);
        // Hide the row locally so it does not resurrect while the marker
        // remains durable for the next load attempt.
      }
    }

    if (isForgotten(key, epoch)) return { rows: kept, hadFailures: true };
    // Clear stale markers that no longer match any backend row.
    const keptIds = new Set(kept.map((r) => String(r.id)));
    const keptClientIds = new Set(
      kept
        .map((r) => r.client_id)
        .filter((v): v is string => typeof v === "string"),
    );
    for (const token of [...pending]) {
      const resolved = aliases?.get(token) ?? token;
      if (
        keptIds.has(token) ||
        keptIds.has(resolved) ||
        keptClientIds.has(token)
      ) {
        continue;
      }
      if (failedRowTokens.has(token) || failedRowTokens.has(resolved)) {
        continue;
      }
      const matchesOriginalRow = rows.some((r) => {
        const rid = String(r.id);
        const cid = r.client_id ?? undefined;
        return (
          token === rid || token === cid || resolved === rid || resolved === cid
        );
      });
      if (matchesOriginalRow) continue;
      clearPendingDelete(key, token);
    }
    return { rows: kept, hadFailures };
  }

  function importLegacyTimersForKey(key: string): UserTimer[] {
    const legacy = readLegacyTimers();
    // Consume the legacy key once so it cannot be imported again.
    try {
      localStorage.removeItem(LEGACY_STORAGE_KEY);
    } catch (err) {
      setErrorForKey(key, String(err));
      console.warn("Failed to remove legacy timer cache:", err);
    }
    if (legacy.length === 0) return [];
    // Ensure each imported timer has a stable clientId for idempotent inserts.
    return legacy.map((timer) => ({
      ...timer,
      clientId:
        timer.clientId ??
        (numericId(timer.id) == null ? timer.id : generateId()),
    }));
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
    const epoch = keyEpoch(key);
    if (ownerKey !== key) {
      ownerKey = key;
      mergePersistedFailures(key);
      mergePersistedAliases(key);
      mergePersistedPendingDeletes(key);
      timers.value = loadTimers(key);
      error.value = ownerKey ? (errorsByKey.get(ownerKey) ?? null) : null;
      syncTicking();
    }
    const versionAtStart = mutationVersion;
    try {
      let rows = await invoke<BackendUserTimer[]>("get_user_timers", {
        characterName: identity.characterName,
        serverName: identity.serverName,
      });
      if (
        generation !== loadGeneration ||
        !isCurrentIdentity(key) ||
        isForgotten(key, epoch)
      ) {
        return;
      }
      if (mutationVersion !== versionAtStart || pendingOps > 0) {
        // A local action raced the fetch: keep optimistic state and reload
        // once queued persistence settles instead of clobbering it.
        if (pendingOps > 0) {
          reloadAfterOps = true;
        } else if (!hasFailed(key)) {
          void loadUserTimers();
        }
        return;
      }

      // Prune crash-leaked failure tokens before gating so a stale token does
      // not block reconciliation/pruning forever when no user action occurs.
      pruneFailedTokens(key, loadTimers(key));

      const reconciled = await reconcilePendingDeletes(
        key,
        rows,
        identity,
        epoch,
      );
      rows = reconciled.rows;
      if (
        generation !== loadGeneration ||
        !isCurrentIdentity(key) ||
        isForgotten(key, epoch)
      ) {
        return;
      }
      if (mutationVersion !== versionAtStart || pendingOps > 0) {
        if (pendingOps > 0) reloadAfterOps = true;
        return;
      }
      pruneFailedTokens(key, loadTimers(key));
      if (hasFailed(key)) {
        // A failure recorded before/while loading blocks applying stale rows.
        return;
      }

      const presetIds = new Map<string, string>();
      for (const timer of timers.value) {
        if (timer.presetId !== undefined) {
          presetIds.set(timer.id, timer.presetId);
          const alias = tempIdAliasesByKey.get(key)?.get(timer.id);
          if (alias) presetIds.set(alias, timer.presetId);
          if (timer.clientId) presetIds.set(timer.clientId, timer.presetId);
        }
      }

      if (
        rows.length === 0 &&
        timers.value.length === 0 &&
        loadTimers(key).length === 0 &&
        !hasFailed(key)
      ) {
        const legacy = importLegacyTimersForKey(key);
        if (legacy.length > 0) {
          timers.value = legacy;
          mutationVersion++;
          saveTimers(key, timers.value);
          syncTicking();
          for (const timer of legacy) {
            persistTimer(
              timer,
              identity,
              timer.endsAt != null
                ? formatLocal(timer.endsAt - timer.durationSecs * 1000)
                : formatLocal(
                    Date.now() -
                      (timer.durationSecs -
                        (timer.pausedRemaining ?? timer.durationSecs)) *
                        1000,
                  ),
              timer.pausedRemaining == null ? null : formatLocal(Date.now()),
            );
          }
          pruneFailedTokens(key, timers.value);
          if (!reconciled.hadFailures) setErrorForKey(key, null);
          return;
        }
      } else if (localStorage.getItem(LEGACY_STORAGE_KEY) != null) {
        // Stale global legacy cache: do not let a later unrelated identity claim it.
        try {
          localStorage.removeItem(LEGACY_STORAGE_KEY);
        } catch (err) {
          setErrorForKey(key, String(err));
          console.warn("Failed to remove legacy timer cache:", err);
        }
      }

      timers.value = rows.map((row) => {
        const rowId = String(row.id);
        const clientId = row.client_id ?? undefined;
        const presetId =
          presetIds.get(rowId) ??
          (clientId ? presetIds.get(clientId) : undefined) ??
          (clientId ? presetIds.get(resolveAlias(key, clientId)) : undefined);
        return fromBackendTimer(row, presetId);
      });
      saveTimers(key, timers.value);
      pruneFailedTokens(key, timers.value);
      if (!reconciled.hadFailures) setErrorForKey(key, null);
      syncTicking();
    } catch (err) {
      if (
        generation !== loadGeneration ||
        !isCurrentIdentity(key) ||
        isForgotten(key, epoch)
      ) {
        return;
      }
      setErrorForKey(key, String(err));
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
    const epoch = keyEpoch(key);
    enqueuePersistence(async () => {
      if (isForgotten(key, epoch)) return;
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
      const resolvedId = resolveId(timerState.id);
      const idAtSave = numericId(resolvedId);
      const clientId =
        timerState.clientId ??
        rawTarget.clientId ??
        (numericId(originalId) == null ? originalId : undefined);
      if (clientId && timerState.clientId === undefined) {
        timerState.clientId = clientId;
        rawTarget.clientId = clientId;
      }
      const input: SaveTimerInput = {
        id: idAtSave,
        label: snapshot.label,
        duration_seconds: snapshot.durationSecs,
        started_at: startedAt,
        paused_at: pausedAt,
        area_key: null,
        source: "manual",
        client_id: clientId ?? null,
      };
      try {
        const row = await invoke<BackendUserTimer>("save_user_timer", {
          characterName: identity.characterName,
          serverName: identity.serverName,
          timer: input,
        });
        if (isForgotten(key, epoch)) return;
        const removedNow = (id: string) =>
          removedTimerIds.has(id) || removedTimerIds.has(resolveAlias(key, id));
        const wasRemoved = removedNow(originalId) || removedNow(rawTarget.id);
        if (wasRemoved) {
          if (idAtSave == null && row.id != null) {
            // The timer was removed while its insert was in flight — clean up
            // the row inside the serialized queue. The removal tombstone stays
            // until removeTimer's terminal queue task clears it so queued
            // saves behind this insert still abort.
            markPendingDelete(key, String(row.id));
            if (clientId) markPendingDelete(key, clientId);
            try {
              await invoke("delete_user_timer", {
                characterName: identity.characterName,
                serverName: identity.serverName,
                id: row.id,
              });
              if (isForgotten(key, epoch)) return;
              clearFailed(key, attemptToken);
              clearPendingDelete(key, originalId);
              clearPendingDelete(key, rawTarget.id);
              clearPendingDelete(key, String(row.id));
              if (clientId) clearPendingDelete(key, clientId);
            } catch (err) {
              if (isForgotten(key, epoch)) return;
              const mapped = fromBackendTimer(row, rawTarget.presetId);
              markFailed(key, attemptToken);
              setErrorForKey(key, String(err));
              console.warn("Failed to clean up user timer:", err);
              recordAlias(key, originalId, mapped.id);
              recordAlias(key, rawTarget.id, mapped.id);
              if (clientId) recordAlias(key, clientId, mapped.id);
              const removedTimer =
                removedTimerSnapshots.get(originalId) ??
                removedTimerSnapshots.get(rawTarget.id) ??
                rawTarget;
              removedTimer.id = mapped.id;
              if (removedTimer.clientId === undefined && mapped.clientId) {
                removedTimer.clientId = mapped.clientId;
              }
              if (
                removedTimer.presetId === undefined &&
                rawTarget.presetId !== undefined
              ) {
                removedTimer.presetId = rawTarget.presetId;
              }
              const restoreIndex =
                removedTimerIndex.get(originalId) ??
                removedTimerIndex.get(rawTarget.id) ??
                timers.value.length;
              try {
                restoreTimerToOwner(key, removedTimer, restoreIndex);
                removedTimerIds.delete(originalId);
                removedTimerIds.delete(rawTarget.id);
                removedTimerIndex.delete(originalId);
                removedTimerIndex.delete(rawTarget.id);
                removedTimerSnapshots.delete(originalId);
                removedTimerSnapshots.delete(rawTarget.id);
                clearPendingDelete(key, originalId);
                clearPendingDelete(key, rawTarget.id);
                clearPendingDelete(key, mapped.id);
                if (clientId) clearPendingDelete(key, clientId);
              } catch (restoreErr) {
                // DB still has the authoritative row; let next load reconcile.
                removedTimerIds.delete(originalId);
                removedTimerIds.delete(rawTarget.id);
                removedTimerIndex.delete(originalId);
                removedTimerIndex.delete(rawTarget.id);
                removedTimerSnapshots.delete(originalId);
                removedTimerSnapshots.delete(rawTarget.id);
                clearPendingDelete(key, originalId);
                clearPendingDelete(key, rawTarget.id);
                clearPendingDelete(key, mapped.id);
                if (clientId) clearPendingDelete(key, clientId);
                clearFailed(key, attemptToken);
                console.warn(
                  "Failed to restore user timer after cleanup failure:",
                  restoreErr,
                );
              }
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
          if (clientId) recordAlias(key, clientId, mapped.id);
          rawTarget.id = mapped.id;
          if (mapped.clientId) rawTarget.clientId = mapped.clientId;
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
              if (mapped.clientId) current.clientId = mapped.clientId;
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
        if (isForgotten(key, epoch)) return;
        const resolvedAttemptToken = resolveId(attemptToken);
        if (resolvedAttemptToken !== attemptToken) {
          clearFailed(key, attemptToken);
        }
        markFailed(key, resolvedAttemptToken);
        setErrorForKey(key, String(err));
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
    timer.clientId = timer.id;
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
    removedTimerSnapshots.set(id, removed);
    markPendingDelete(key, id);
    if (removed.clientId) markPendingDelete(key, removed.clientId);
    mutationVersion++;
    saveTimers(key, timers.value);
    syncTicking();
    const epoch = keyEpoch(key);
    const numeric = numericId(id);
    if (numeric == null) {
      // No backend row exists yet; keep the durable pending-delete marker so a
      // later load can reconcile a lost-IPC insert response. The in-memory
      // tombstone is cleared once queued saves have drained.
      enqueuePersistence(async () => {
        removedTimerIds.delete(id);
        removedTimerIndex.delete(id);
        removedTimerSnapshots.delete(id);
        if (isForgotten(key, epoch)) return;
        clearFailed(key, id);
        // Intentionally keep pending-delete marker for temp-id removals.
      });
      return;
    }
    enqueuePersistence(async () => {
      if (isForgotten(key, epoch)) {
        removedTimerIds.delete(id);
        removedTimerIndex.delete(id);
        removedTimerSnapshots.delete(id);
        return;
      }
      try {
        await invoke("delete_user_timer", {
          characterName: identity.characterName,
          serverName: identity.serverName,
          id: numeric,
        });
        removedTimerIds.delete(id);
        removedTimerIndex.delete(id);
        removedTimerSnapshots.delete(id);
        if (isForgotten(key, epoch)) return;
        clearFailed(key, id);
        clearPendingDelete(key, id);
        if (removed.clientId) clearPendingDelete(key, removed.clientId);
      } catch (err) {
        removedTimerIds.delete(id);
        removedTimerIndex.delete(id);
        removedTimerSnapshots.delete(id);
        if (isForgotten(key, epoch)) return;
        markFailed(key, id);
        console.warn("Failed to delete user timer:", err);
        setErrorForKey(key, String(err));
        try {
          restoreTimerToOwner(key, removed, index);
          clearPendingDelete(key, id);
          if (removed.clientId) clearPendingDelete(key, removed.clientId);
        } catch (restoreErr) {
          // DB still has the authoritative row (delete failed). Drop local
          // failure/tombstone state so the next load can reconcile from backend.
          clearFailed(key, id);
          clearPendingDelete(key, id);
          if (removed.clientId) clearPendingDelete(key, removed.clientId);
          console.warn(
            "Failed to restore user timer after delete failure:",
            restoreErr,
          );
        }
      }
    });
  }

  function forgetIdentity(characterName: string, serverName: string) {
    const key = storageKeyFor({ characterName, serverName });
    forgottenEpochByKey.set(key, keyEpoch(key) + 1);
    let clearError: unknown = null;
    try {
      localStorage.removeItem(key);
      localStorage.removeItem(failedStorageKey(key));
      localStorage.removeItem(aliasesStorageKey(key));
      localStorage.removeItem(pendingDeletesStorageKey(key));
    } catch (err) {
      clearError = err;
      setErrorForKey(key, String(err));
      console.warn("Failed to clear timer identity state:", err);
    }
    failedTimersByKey.delete(key);
    tempIdAliasesByKey.delete(key);
    pendingDeletesByKey.delete(key);
    if (!clearError) errorsByKey.delete(key);
    if (ownerKey === key) {
      timers.value = [];
      error.value = clearError ? String(clearError) : null;
      stopTicking();
    }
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
    forgetIdentity,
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
