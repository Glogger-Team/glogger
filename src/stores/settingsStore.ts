import { defineStore, acceptHMRUpdate } from "pinia";
import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import type { WatchRule } from "../types/database";
import { baselineFor, deepCopy } from "../composables/viewPrefsBaseline.ts";
export interface AppSettings {
  revision: number;
  logFilePath: string;
  gameDataPath: string;
  autoPurgeEnabled: boolean;
  autoPurgeDays: number;
  autoTailChat: boolean;
  autoTailPlayerLog: boolean;
  dbPath: string | null;
  excludedChatChannels: string[];
  devModeEnabled: boolean;
  autoCheckGameData: boolean;
  autoUpdateGameData: boolean;
  watchRules: WatchRule[];
  autoSkillbookWatchEnabled: boolean;
  autoSkillbookSoundEnabled: boolean;
  autoSkillbookBlockedSkills: string[];
  autoSkillbookDismissals: string[];
  setupCompleted: boolean;
  activeCharacterName: string | null;
  activeServerName: string | null;
  autoLoadLastCharacter: boolean;
  autoWatchReports: boolean;
  reportWatchIntervalSeconds: number;
  excludeMaxEnchantedRecipes: boolean;
  marketPriceMode: string;
  itemValuationMode: string;
  showRawJsonInDataBrowser: boolean;
  showUnobtainableItems: boolean;
  timestampDisplayMode: "local" | "server" | "utc";
  timezoneOffsetSeconds: number | null;
  manualTimezoneOverride: number | null;
  use24HourTime: boolean;
  uiFontFamily: string;
  uiFontSize: number;
  dashboardWidgetOpacity: number;
  uiScale: number;
  autoDetectPathsOnStartup: boolean;
  autoIngestPlayerPrev: boolean;
  playerLogArchiveRetentionDays: number;
  playerLogArchiveMaxFiles: number;
  playerLogArchiveMaxMb: number;
  farmingAutosaveMinutes: number;
  autoStartFarmingSessions: boolean;
  farmingSessionCapMinutes: number;
  viewPreferences: Record<string, Record<string, unknown>>;
}

// Backend settings format (snake_case)
export interface BackendSettings {
  revision: number;
  log_file_path: string;
  game_data_path: string;
  auto_purge_enabled: boolean;
  auto_purge_days: number;
  auto_tail_chat: boolean;
  auto_tail_player_log: boolean;
  db_path: string | null;
  excluded_chat_channels: string[];
  dev_mode_enabled: boolean;
  auto_check_game_data: boolean;
  auto_update_game_data: boolean;
  watch_rules: WatchRule[];
  auto_skillbook_watch_enabled: boolean;
  auto_skillbook_sound_enabled: boolean;
  auto_skillbook_blocked_skills: string[];
  auto_skillbook_dismissals: string[];
  setup_completed: boolean;
  active_character_name: string | null;
  active_server_name: string | null;
  auto_load_last_character: boolean;
  auto_watch_reports: boolean;
  report_watch_interval_seconds: number;
  exclude_max_enchanted_recipes: boolean;
  market_price_mode: string;
  item_valuation_mode: string;
  show_raw_json_in_data_browser: boolean;
  show_unobtainable_items: boolean;
  timestamp_display_mode: string;
  timezone_offset_seconds: number | null;
  manual_timezone_override: number | null;
  use_24_hour_time: boolean;
  ui_font_family: string;
  ui_font_size: number;
  dashboard_widget_opacity: number;
  ui_scale: number;
  auto_detect_paths_on_startup: boolean;
  auto_ingest_player_prev: boolean;
  player_log_archive_retention_days: number;
  player_log_archive_max_files: number;
  player_log_archive_max_mb: number;
  farming_autosave_minutes: number;
  auto_start_farming_sessions: boolean;
  farming_session_cap_minutes: number;
  view_preferences: Record<string, Record<string, unknown>>;
}

// Convert frontend format to backend format
function toBackendSettings(settings: AppSettings): BackendSettings {
  return {
    revision: settings.revision,
    log_file_path: settings.logFilePath,
    game_data_path: settings.gameDataPath,
    auto_purge_enabled: settings.autoPurgeEnabled,
    auto_purge_days: settings.autoPurgeDays,
    auto_tail_chat: settings.autoTailChat,
    auto_tail_player_log: settings.autoTailPlayerLog,
    db_path: settings.dbPath,
    excluded_chat_channels: settings.excludedChatChannels,
    dev_mode_enabled: settings.devModeEnabled,
    auto_check_game_data: settings.autoCheckGameData,
    auto_update_game_data: settings.autoUpdateGameData,
    watch_rules: settings.watchRules,
    auto_skillbook_watch_enabled: settings.autoSkillbookWatchEnabled,
    auto_skillbook_sound_enabled: settings.autoSkillbookSoundEnabled,
    auto_skillbook_blocked_skills: settings.autoSkillbookBlockedSkills,
    auto_skillbook_dismissals: settings.autoSkillbookDismissals,
    setup_completed: settings.setupCompleted,
    active_character_name: settings.activeCharacterName,
    active_server_name: settings.activeServerName,
    auto_load_last_character: settings.autoLoadLastCharacter,
    auto_watch_reports: settings.autoWatchReports,
    report_watch_interval_seconds: settings.reportWatchIntervalSeconds,
    exclude_max_enchanted_recipes: settings.excludeMaxEnchantedRecipes,
    market_price_mode: settings.marketPriceMode,
    item_valuation_mode: settings.itemValuationMode,
    show_raw_json_in_data_browser: settings.showRawJsonInDataBrowser,
    show_unobtainable_items: settings.showUnobtainableItems,
    timestamp_display_mode: settings.timestampDisplayMode,
    timezone_offset_seconds: settings.timezoneOffsetSeconds,
    manual_timezone_override: settings.manualTimezoneOverride,
    use_24_hour_time: settings.use24HourTime,
    ui_font_family: settings.uiFontFamily,
    ui_font_size: settings.uiFontSize,
    dashboard_widget_opacity: settings.dashboardWidgetOpacity,
    ui_scale: settings.uiScale,
    auto_detect_paths_on_startup: settings.autoDetectPathsOnStartup,
    auto_ingest_player_prev: settings.autoIngestPlayerPrev,
    player_log_archive_retention_days: settings.playerLogArchiveRetentionDays,
    player_log_archive_max_files: settings.playerLogArchiveMaxFiles,
    player_log_archive_max_mb: settings.playerLogArchiveMaxMb,
    farming_autosave_minutes: settings.farmingAutosaveMinutes,
    auto_start_farming_sessions: settings.autoStartFarmingSessions,
    farming_session_cap_minutes: settings.farmingSessionCapMinutes,
    view_preferences: settings.viewPreferences,
  };
}

const DEFAULT_EXCLUDED_CHANNELS = [
  "System",
  "Error",
  "Emotes",
  "Action Emotes",
  "NPC Chatter",
  "Status",
  "Combat",
];

// Default UI font. "monospace" preserves the app's original appearance.
export const DEFAULT_FONT_FAMILY = "monospace";

// Selectable UI font options. The `value` is used directly as a CSS
// font-family stack; each falls back to monospace/sans-serif as appropriate.
export const FONT_FAMILY_OPTIONS: { value: string; label: string }[] = [
  { value: "monospace", label: "Monospace (default)" },
  { value: "Consolas, monospace", label: "Consolas" },
  {
    value: "'Cascadia Code', 'Cascadia Mono', monospace",
    label: "Cascadia Code",
  },
  { value: "'Courier New', Courier, monospace", label: "Courier New" },
  { value: "'Lucida Console', monospace", label: "Lucida Console" },
  { value: "Expressway, 'Segoe UI', sans-serif", label: "Expressway" },
  { value: "'Segoe UI', system-ui, sans-serif", label: "Segoe UI" },
  { value: "system-ui, sans-serif", label: "System Default (sans-serif)" },
  { value: "Arial, Helvetica, sans-serif", label: "Arial" },
  { value: "Georgia, 'Times New Roman', serif", label: "Georgia (serif)" },
  { value: "Verdana, Geneva, sans-serif", label: "Verdana" },
];

// Apply the chosen font family to the document by setting the CSS variable
// consumed in base.css (--app-font-family).
export function applyFontFamily(fontFamily: string) {
  const value =
    fontFamily && fontFamily.trim().length > 0
      ? fontFamily
      : DEFAULT_FONT_FAMILY;
  document.documentElement.style.setProperty("--app-font-family", value);
}

// Default root font size in pixels (matches base.css / Tailwind's 16px base).
// This drives all rem-based sizing, so it scales the whole UI uniformly.
export const DEFAULT_FONT_SIZE = 16;
export const MIN_FONT_SIZE = 12;
export const MAX_FONT_SIZE = 24;

// Apply the chosen root font size to the document by setting the CSS variable
// consumed in base.css (--app-font-size on the html element).
export function applyFontSize(fontSize: number) {
  const clamped = Math.min(
    MAX_FONT_SIZE,
    Math.max(MIN_FONT_SIZE, fontSize || DEFAULT_FONT_SIZE),
  );
  document.documentElement.style.setProperty("--app-font-size", `${clamped}px`);
}

// Dashboard widget background opacity, as a percentage (0–100). 100 = fully
// opaque (default), lower values let the page background show through.
export const DEFAULT_WIDGET_OPACITY = 100;
export const MIN_WIDGET_OPACITY = 0;
export const MAX_WIDGET_OPACITY = 100;

// Apply the dashboard widget background opacity by setting the CSS variable
// consumed by DashboardCard (--dashboard-widget-bg-opacity, a 0..1 fraction).
export function applyDashboardWidgetOpacity(percent: number) {
  const clamped = Math.min(
    MAX_WIDGET_OPACITY,
    Math.max(MIN_WIDGET_OPACITY, percent ?? DEFAULT_WIDGET_OPACITY),
  );
  document.documentElement.style.setProperty(
    "--dashboard-widget-bg-opacity",
    `${clamped / 100}`,
  );
}

// Whole-app UI scale as a percentage. 100 = native. Applied via CSS `zoom` on the
// document root, which scales the entire interface uniformly (text, spacing,
// icons, fixed elements) — useful on high-DPI / 4K displays where everything
// renders too large.
export const DEFAULT_UI_SCALE = 100;
export const MIN_UI_SCALE = 50;
export const MAX_UI_SCALE = 200;

export function applyUiScale(percent: number) {
  const clamped = Math.min(
    MAX_UI_SCALE,
    Math.max(MIN_UI_SCALE, percent || DEFAULT_UI_SCALE),
  );
  // `zoom` takes a unitless multiplier (1 = 100%).
  (
    document.documentElement.style as CSSStyleDeclaration & { zoom: string }
  ).zoom = `${clamped / 100}`;
}

/** View-pref keys whose UI features were removed. They are pruned when
 *  backend settings load so the next whole-map view_preferences patch drops
 *  them; loading itself never issues an extra write. */
const RETIRED_VIEW_PREF_KEYS = ["dashboard.recipe-items-known"] as const;

/** Drop retired keys from a loaded view_preferences map (returns the original
 *  map when none are present). */
function pruneRetiredViewPrefs(
  viewPreferences: Record<string, Record<string, unknown>>,
): Record<string, Record<string, unknown>> {
  let pruned: Record<string, Record<string, unknown>> | null = null;
  for (const key of RETIRED_VIEW_PREF_KEYS) {
    if (!(key in viewPreferences)) continue;
    pruned ??= { ...viewPreferences };
    delete pruned[key];
  }
  return pruned ?? viewPreferences;
}

// Convert backend format to frontend format
function fromBackendSettings(settings: BackendSettings): AppSettings {
  return {
    revision: settings.revision ?? 0,
    logFilePath: settings.log_file_path,
    gameDataPath: settings.game_data_path,
    autoPurgeEnabled: settings.auto_purge_enabled,
    autoPurgeDays: settings.auto_purge_days,
    autoTailChat: settings.auto_tail_chat ?? false,
    autoTailPlayerLog: settings.auto_tail_player_log ?? false,
    dbPath: settings.db_path ?? null,
    excludedChatChannels:
      settings.excluded_chat_channels ?? DEFAULT_EXCLUDED_CHANNELS,
    devModeEnabled: settings.dev_mode_enabled ?? false,
    autoCheckGameData: settings.auto_check_game_data ?? true,
    autoUpdateGameData: settings.auto_update_game_data ?? true,
    watchRules: settings.watch_rules ?? [],
    autoSkillbookWatchEnabled: settings.auto_skillbook_watch_enabled ?? true,
    autoSkillbookSoundEnabled: settings.auto_skillbook_sound_enabled ?? false,
    autoSkillbookBlockedSkills: settings.auto_skillbook_blocked_skills ?? [],
    autoSkillbookDismissals: settings.auto_skillbook_dismissals ?? [],
    setupCompleted: settings.setup_completed ?? false,
    activeCharacterName: settings.active_character_name ?? null,
    activeServerName: settings.active_server_name ?? null,
    autoLoadLastCharacter: settings.auto_load_last_character ?? true,
    autoWatchReports: settings.auto_watch_reports ?? true,
    reportWatchIntervalSeconds: settings.report_watch_interval_seconds ?? 60,
    excludeMaxEnchantedRecipes: settings.exclude_max_enchanted_recipes ?? true,
    marketPriceMode: settings.market_price_mode ?? "universal",
    itemValuationMode: settings.item_valuation_mode ?? "highest_market_vendor",
    showRawJsonInDataBrowser: settings.show_raw_json_in_data_browser ?? false,
    showUnobtainableItems: settings.show_unobtainable_items ?? false,
    timestampDisplayMode: (settings.timestamp_display_mode ?? "local") as
      "local" | "server" | "utc",
    timezoneOffsetSeconds: settings.timezone_offset_seconds ?? null,
    manualTimezoneOverride: settings.manual_timezone_override ?? null,
    use24HourTime: settings.use_24_hour_time ?? true,
    uiFontFamily: settings.ui_font_family ?? DEFAULT_FONT_FAMILY,
    uiFontSize: settings.ui_font_size ?? DEFAULT_FONT_SIZE,
    dashboardWidgetOpacity:
      settings.dashboard_widget_opacity ?? DEFAULT_WIDGET_OPACITY,
    uiScale: settings.ui_scale ?? DEFAULT_UI_SCALE,
    autoDetectPathsOnStartup: settings.auto_detect_paths_on_startup ?? false,
    autoIngestPlayerPrev: settings.auto_ingest_player_prev ?? true,
    playerLogArchiveRetentionDays:
      settings.player_log_archive_retention_days ?? 14,
    playerLogArchiveMaxFiles: settings.player_log_archive_max_files ?? 20,
    playerLogArchiveMaxMb: settings.player_log_archive_max_mb ?? 512,
    farmingAutosaveMinutes: settings.farming_autosave_minutes ?? 5,
    autoStartFarmingSessions: settings.auto_start_farming_sessions ?? false,
    farmingSessionCapMinutes: settings.farming_session_cap_minutes ?? 120,
    viewPreferences: pruneRetiredViewPrefs(settings.view_preferences ?? {}),
  };
}

// Default settings
function getDefaultSettings(): AppSettings {
  return {
    revision: 0,
    logFilePath: "",
    gameDataPath: "",
    autoPurgeEnabled: false,
    autoPurgeDays: 90,
    autoTailChat: false,
    autoTailPlayerLog: false,
    dbPath: null,
    excludedChatChannels: DEFAULT_EXCLUDED_CHANNELS,
    devModeEnabled: false,
    autoCheckGameData: true,
    autoUpdateGameData: true,
    watchRules: [],
    autoSkillbookWatchEnabled: true,
    autoSkillbookSoundEnabled: false,
    autoSkillbookBlockedSkills: [],
    autoSkillbookDismissals: [],
    setupCompleted: false,
    activeCharacterName: null,
    activeServerName: null,
    autoLoadLastCharacter: true,
    autoWatchReports: true,
    reportWatchIntervalSeconds: 60,
    excludeMaxEnchantedRecipes: true,
    marketPriceMode: "universal",
    itemValuationMode: "highest_market_vendor",
    showRawJsonInDataBrowser: false,
    showUnobtainableItems: false,
    timestampDisplayMode: "local" as const,
    timezoneOffsetSeconds: null,
    manualTimezoneOverride: null,
    use24HourTime: true,
    uiFontFamily: DEFAULT_FONT_FAMILY,
    uiFontSize: DEFAULT_FONT_SIZE,
    dashboardWidgetOpacity: DEFAULT_WIDGET_OPACITY,
    uiScale: DEFAULT_UI_SCALE,
    autoDetectPathsOnStartup: false,
    autoIngestPlayerPrev: true,
    playerLogArchiveRetentionDays: 14,
    playerLogArchiveMaxFiles: 20,
    playerLogArchiveMaxMb: 512,
    farmingAutosaveMinutes: 5,
    autoStartFarmingSessions: false,
    farmingSessionCapMinutes: 120,
    viewPreferences: {},
  };
}

/** `null` when the backend read failed: the caller keeps the copy it has. */
async function loadSettings(): Promise<AppSettings | null> {
  try {
    const backendSettings = await invoke<BackendSettings>("load_settings");
    return fromBackendSettings(backendSettings);
  } catch (e) {
    console.error("Failed to load settings:", e);
    return null;
  }
}

/** Detached persisted baseline per viewPrefs key, captured at load/install.
 *  Lives on globalThis so Vite HMR re-executing this module does not clear
 *  the baselines and degrade later saves to the live-copy fallback. */
const VIEW_PREF_BASELINES_KEY = Symbol.for("glogger.viewPref.baselines");
const baselineScope = globalThis as unknown as Record<
  symbol,
  Map<string, unknown> | undefined
>;
const viewPrefBaselines: Map<string, unknown> =
  baselineScope[VIEW_PREF_BASELINES_KEY] ?? new Map<string, unknown>();
baselineScope[VIEW_PREF_BASELINES_KEY] = viewPrefBaselines;

function seedViewPrefBaselines(settings: AppSettings) {
  viewPrefBaselines.clear();
  for (const [key, value] of Object.entries(settings.viewPreferences ?? {})) {
    viewPrefBaselines.set(key, deepCopy(value));
  }
}

/** Detached per-key baseline of the last installed settings snapshot, used to
 *  derive the keys a whole-map caller actually changed (and never revert a
 *  co-fired winner's key). Global like viewPrefBaselines so HMR keeps it. */
const SETTINGS_BASELINES_KEY = Symbol.for("glogger.settings.baselines");
const settingsBaselineScope = globalThis as unknown as Record<
  symbol,
  Map<string, unknown> | undefined
>;
const settingsBaselines: Map<string, unknown> =
  settingsBaselineScope[SETTINGS_BASELINES_KEY] ?? new Map<string, unknown>();
settingsBaselineScope[SETTINGS_BASELINES_KEY] = settingsBaselines;

function seedSettingsBaselines(settings: AppSettings) {
  settingsBaselines.clear();
  for (const [key, value] of Object.entries(settings)) {
    if (key === "revision") continue;
    settingsBaselines.set(key, deepCopy(value));
  }
}

/** Rebuild a detached snapshot of the last installed settings.
 *  Live settings.value can be mutated in place through aliased viewPreferences
 *  arrays (referenceShelf pins, dataBrowser favorites/history), so patch diffs
 *  must compare against these detached per-key baselines instead. */
function installedSettingsSnapshot(revision: number): AppSettings {
  const snapshot: Record<string, unknown> = { revision };
  for (const [key, value] of settingsBaselines) {
    snapshot[key] = deepCopy(value);
  }
  // Every AppSettings key (except revision) is seeded on install.
  return snapshot as unknown as AppSettings;
}

/** Value-form delta plus uncommitted predecessor carry-over.
 *  `snapshot` is what the caller last saw (its local state), while `existing`
 *  is the actual backend base for this attempt. Fields the caller changed are
 *  taken from `desired`; fields it left unchanged are re-applied only when the
 *  prior requested snapshot differs from the actual base (a superseded
 *  predecessor never committed). */
function valueFormDelta<T extends Record<string, unknown>>(
  snapshot: T | undefined,
  desired: T,
  existing: T | undefined,
  reapplyUncommitted: boolean,
): Record<string, unknown> {
  const delta = deltaFrom(snapshot, desired);
  if (!reapplyUncommitted || !snapshot) return delta;
  const snap: Record<string, unknown> = snapshot;
  const requested: Record<string, unknown> = desired;
  const base: Record<string, unknown> = existing ?? {};
  for (const field of new Set([
    ...Object.keys(snap),
    ...Object.keys(requested),
  ])) {
    if (JSON.stringify(snap[field]) !== JSON.stringify(requested[field])) {
      continue;
    }
    if (JSON.stringify(base[field]) === JSON.stringify(requested[field])) {
      continue;
    }
    delta[field] = requested[field];
  }
  return delta;
}

/** Fields whose value changed from the snapshot — a per-key delta for CAS replay. */
function deltaFrom<T>(
  snapshot: T | undefined,
  value: T,
): Record<string, unknown> {
  if (
    typeof snapshot !== "object" ||
    snapshot === null ||
    typeof value !== "object" ||
    value === null
  ) {
    return value as Record<string, unknown>;
  }
  const before = snapshot as Record<string, unknown>;
  const after = value as Record<string, unknown>;
  const delta: Record<string, unknown> = {};
  // Union, not caller-only: a field removed from the value is an intentional
  // deletion and must be replayed as undefined, not resurrected from baseline.
  for (const field of new Set([
    ...Object.keys(before),
    ...Object.keys(after),
  ])) {
    const next = after[field];
    if (JSON.stringify(before[field]) !== JSON.stringify(next)) {
      delta[field] = next;
    }
  }
  return delta;
}

export type SettingsSaveResult =
  | { ok: true; settings: AppSettings }
  | { ok: false; superseded: true }
  | { ok: false; superseded: false; error: string };

/** Whether a completed save should reconcile post-commit side effects from the
 *  installed settings. Success reconciles the new value; a non-superseded
 *  failure may have installed an accepted superseded snapshot on the failure
 *  path. A superseded call defers to the newer generation's handler. */
export function shouldReconcileSettingsSideEffects(
  result: SettingsSaveResult,
): boolean {
  return result.ok || !result.superseded;
}

/** Whether local input refs should be resynced from installed settings after a
 *  save. Success keeps in-progress edits to other fields; a non-superseded
 *  failure may have installed an accepted superseded snapshot and must refill
 *  the inputs; superseded calls defer to the newer write. */
export function shouldSyncSettingsInputsAfterSave(
  result: SettingsSaveResult,
): boolean {
  return !result.ok && !result.superseded;
}

interface PendingSettingsWrite {
  promise: Promise<void>;
  outcome: { settings: AppSettings | null };
}

/** Keyed write generation/error slot for one viewPreferences screen entry. */
export function viewPrefsWriteKey(screenKey: string): string {
  return `viewPrefs:${screenKey}`;
}

export interface AutoPurgeToggleSettings {
  autoPurgeEnabled?: boolean;
  autoPurgeDays?: number;
}

/** Toggle payload for auto-purge; includes days only when enabling from an
 *  unset persisted baseline, seeded from valid local input (fallback 90). */
export function autoPurgeToggleSettings(
  enabled: boolean,
  persistedDays: number,
  localDays: number,
): AutoPurgeToggleSettings {
  if (!enabled || persistedDays) return { autoPurgeEnabled: enabled };
  return {
    autoPurgeEnabled: enabled,
    autoPurgeDays: localDays && localDays > 0 ? localDays : 90,
  };
}

/** Fields to restore from persisted settings after a failed partial update:
 *  only keys present in the attempted payload. */
export function revertAutoPurgeSettings(
  attempted: AutoPurgeToggleSettings,
  persisted: { autoPurgeEnabled: boolean; autoPurgeDays: number },
): AutoPurgeToggleSettings {
  const revert: AutoPurgeToggleSettings = {};
  if (attempted.autoPurgeEnabled !== undefined) {
    revert.autoPurgeEnabled = persisted.autoPurgeEnabled;
  }
  if (attempted.autoPurgeDays !== undefined) {
    revert.autoPurgeDays = persisted.autoPurgeDays;
  }
  return revert;
}

type SaveResult =
  | { ok: true; settings: AppSettings }
  | { ok: false; stale: AppSettings | null; message: string };

/** Changed snake_case keys only — the backend merges them onto its fresh copy. */
function backendPatch(
  base: AppSettings,
  next: AppSettings,
): Record<string, unknown> {
  const before = toBackendSettings(base) as unknown as Record<string, unknown>;
  const after = toBackendSettings(next) as unknown as Record<string, unknown>;
  const patch: Record<string, unknown> = {};
  for (const key of Object.keys(after)) {
    if (key === "revision") continue;
    if (JSON.stringify(before[key]) !== JSON.stringify(after[key])) {
      patch[key] = after[key];
    }
  }
  return patch;
}

/** Generation/error keys whose own field actually changed between base and next.
 *  A multi-key mutator may deliberately skip a key after awaiting a predecessor
 *  (e.g. gameDataPath no longer deriving a custom Player.log path), so only
 *  fields present in the attempted patch own error attribution. */
function changedWriteKeys(
  keys: string[],
  base: AppSettings,
  next: AppSettings,
): string[] {
  const before = base as unknown as Record<string, unknown>;
  const after = next as unknown as Record<string, unknown>;
  const beforeView = base.viewPreferences ?? {};
  const afterView = next.viewPreferences ?? {};
  const changed: string[] = [];
  for (const key of keys) {
    if (key.startsWith("viewPrefs:")) {
      const screenKey = key.slice("viewPrefs:".length);
      if (
        JSON.stringify(beforeView[screenKey]) !==
        JSON.stringify(afterView[screenKey])
      ) {
        changed.push(key);
      }
      continue;
    }
    if (JSON.stringify(before[key]) !== JSON.stringify(after[key])) {
      changed.push(key);
    }
  }
  return changed;
}

/** Sends a partial patch with the captured revision as the expected base. */
async function saveSettingsPatch(
  patch: Record<string, unknown>,
  expectedRevision: number,
): Promise<SaveResult> {
  try {
    const saved = await invoke<BackendSettings>("save_settings_patch", {
      patch,
      expectedRevision,
    });
    return { ok: true, settings: fromBackendSettings(saved) };
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    try {
      const rejection = JSON.parse(message) as {
        kind?: string;
        current?: BackendSettings;
      };
      if (rejection.kind === "stale_revision" && rejection.current) {
        return {
          ok: false,
          stale: fromBackendSettings(rejection.current),
          message,
        };
      }
    } catch {
      // A plain error string — not a structured stale rejection.
    }
    return { ok: false, stale: null, message };
  }
}

export const useSettingsStore = defineStore("settings", () => {
  const settings = ref<AppSettings>(getDefaultSettings());
  const settingsFilePath = ref<string>("");
  const isLoaded = ref(false);
  /** Increments on every accepted install (including forced reloads). */
  const installGeneration = ref(0);
  /** Keyed save failures (settings key / screen pref key / path field key), surfaced in the app shell. */
  const saveErrors = ref<Record<string, string>>({});
  /** Per-key write generation; a newer write for a key supersedes older ones. */
  const writeGenerations = new Map<string, number>();
  /** Latest in-flight write per key; newer writes serialize behind it. */
  const pendingWrites = new Map<string, PendingSettingsWrite>();
  /** Last value-form requested per viewPrefs key (in-flight included). */
  const lastDesiredViewPrefs = new Map<string, unknown>();
  if (settingsBaselines.size === 0) seedSettingsBaselines(settings.value);

  function setSaveError(key: string, message: string) {
    if (saveErrors.value[key] === message) return;
    saveErrors.value = { ...saveErrors.value, [key]: message };
  }

  function clearSaveError(key: string) {
    if (!(key in saveErrors.value)) return;
    const next = { ...saveErrors.value };
    delete next[key];
    saveErrors.value = next;
  }

  function beginWrite(keys: string[]): Map<string, number> {
    const token = new Map<string, number>();
    for (const key of keys) {
      const generation = (writeGenerations.get(key) ?? 0) + 1;
      writeGenerations.set(key, generation);
      token.set(key, generation);
    }
    return token;
  }

  function activeKeysFor(token: Map<string, number>): string[] {
    const active: string[] = [];
    for (const [key, generation] of token) {
      if ((writeGenerations.get(key) ?? 0) === generation) active.push(key);
    }
    return active;
  }

  // Initialize settings on store creation.
  //
  // `force` re-reads the backend copy even though the store is already loaded:
  // the catch-up replay can change the active character/server *after* the
  // splash-phase load (per-session Player.log attribution syncs `settings` at
  // the end of the catch-up poll), and startup then keys the character and
  // game-state loads on it — without the re-read the UI would stay on the
  // pre-catch-up selection.
  function applyDerived(s: AppSettings) {
    applyFontFamily(s.uiFontFamily);
    applyFontSize(s.uiFontSize);
    applyDashboardWidgetOpacity(s.dashboardWidgetOpacity);
    applyUiScale(s.uiScale);
  }

  /** Install a strictly newer revision; `force` is for post-commit follow reloads. */
  function installIfNewer(incoming: AppSettings, force = false): boolean {
    if (
      !force &&
      (incoming.revision < settings.value.revision ||
        (incoming.revision === settings.value.revision && isLoaded.value))
    ) {
      return false;
    }
    settings.value = incoming;
    seedSettingsBaselines(incoming);
    seedViewPrefBaselines(incoming);
    for (const key of [...lastDesiredViewPrefs.keys()]) {
      if (!pendingWrites.has(viewPrefsWriteKey(key))) {
        lastDesiredViewPrefs.delete(key);
      }
    }
    applyDerived(incoming);
    isLoaded.value = true;
    installGeneration.value++;
    return true;
  }

  async function initialize(force = false): Promise<boolean> {
    if (isLoaded.value && !force) return true;

    // A failed read is `null`: keep whatever is loaded — on the forced re-read
    // that is the splash-phase copy — instead of replacing it with defaults,
    // which a later settings write would then persist. `isLoaded`
    // stays false when the *first* load fails, so the next call retries.
    const loaded = await loadSettings();
    if (!loaded) return false;
    installIfNewer({ ...getDefaultSettings(), ...loaded });

    // Get settings file path for user reference
    try {
      settingsFilePath.value = await invoke<string>("get_settings_file_path");
    } catch (e) {
      console.error("Failed to get settings file path:", e);
    }
    return true;
  }

  /** Install a newer backend snapshot; `force` for a committed op's follow reload. */
  function installFromBackend(
    backend: BackendSettings,
    force = false,
  ): boolean {
    const installed = installIfNewer(fromBackendSettings(backend), force);
    if (!installed) {
      console.warn("[settings] ignored an older backend settings snapshot");
    }
    return installed;
  }

  /** Re-read authoritative settings; force after a committed follow failure. */
  async function reloadFromBackend(force = false): Promise<boolean> {
    const backend = await invoke<BackendSettings>("load_settings");
    return installFromBackend(backend, force);
  }

  /**
   * Persist a change to ONE viewPreferences key. The mutator is re-executed on
   * the fresh settings after a CAS rejection, so a losing writer's snapshot
   * cannot overwrite a winner's different key. Generation/error ownership is
   * per screen key, so independent screens never supersede or clear each
   * other; newer same-key writes serialize behind older ones.
   */
  async function updateViewPrefs<T extends Record<string, unknown>>(
    key: string,
    value: T | ((current: T | undefined) => T),
  ): Promise<SettingsSaveResult> {
    // Value-form snapshot: the last requested value for this key while it may
    // still be in flight, else the persisted baseline captured at load/install.
    // Not a copy of the live store: sibling stores mutate aliased arrays in
    // place right after load(), which would make the delta look empty.
    const valueForm = typeof value !== "function";
    const usingLastDesired = valueForm && lastDesiredViewPrefs.has(key);
    const snapshot = usingLastDesired
      ? (deepCopy(lastDesiredViewPrefs.get(key)) as T | undefined)
      : viewPrefBaselines.has(key)
        ? (deepCopy(viewPrefBaselines.get(key)) as T | undefined)
        : baselineFor<T>(settings.value.viewPreferences, key);
    const desiredValue = typeof value === "function" ? value : deepCopy(value);
    if (typeof desiredValue === "function") {
      lastDesiredViewPrefs.delete(key);
    } else {
      lastDesiredViewPrefs.set(key, deepCopy(desiredValue));
    }
    const writeKey = viewPrefsWriteKey(key);
    const result = await persistWithRebase(
      [writeKey],
      (current, active) => {
        if (!active.has(writeKey)) return current;
        const existing = current.viewPreferences[key] as T | undefined;
        const next =
          typeof desiredValue === "function"
            ? (desiredValue as (c: T | undefined) => T)(existing)
            : // Value form: replay fields changed since our snapshot, carrying
              // unchanged predecessor fields the actual base never committed,
              // while a concurrent writer's other fields of this key survive.
              {
                ...(existing ?? {}),
                ...valueFormDelta(
                  snapshot,
                  desiredValue,
                  existing,
                  usingLastDesired,
                ),
              };
        return {
          ...current,
          viewPreferences: { ...current.viewPreferences, [key]: next },
        };
      },
      "Preferences could not be saved",
    );
    return result;
  }

  /**
   * Send partial patches, serialize same-key writes, rebase on CAS
   * rejections, and reconcile each key's latest desired state. `keys` are the
   * per-key generation/error ownership units; the mutator receives the
   * still-current key set so a mixed multi-key write keeps unaffected keys.
   * A newer generation awaits the previous in-flight write for its keys, uses
   * that backend snapshot as its base, and corrects it if needed; a superseded
   * response hands its snapshot forward without installing a stale value over
   * the newer desired state. Empty patches after that wait still install the
   * latest accepted snapshot. Never throws; failures record a keyed error and
   * return the raw reason.
   */
  async function persistWithRebase(
    keys: string[],
    mutate: (current: AppSettings, active: Set<string>) => AppSettings,
    errorPrefix: string,
    extraKeysForBase?: (base: AppSettings) => string[],
  ): Promise<SettingsSaveResult> {
    let uniqueKeys = [...new Set(keys)];
    if (uniqueKeys.length === 0) return { ok: true, settings: settings.value };
    const primaryKeys = [...uniqueKeys];
    const priorPending = [
      ...new Set(
        uniqueKeys
          .map((key) => pendingWrites.get(key))
          .filter(
            (entry): entry is PendingSettingsWrite => entry !== undefined,
          ),
      ),
    ];
    const token = beginWrite(uniqueKeys);
    const outcome: PendingSettingsWrite["outcome"] = { settings: null };
    // Explicit constructor deferred: Promise.withResolvers is missing on
    // older WebKit (macOS WKWebView / WebKitGTK) and is not polyfilled.
    let resolvePending: () => void = () => {};
    const pendingPromise = new Promise<void>((resolve) => {
      resolvePending = resolve;
    });
    const pending: PendingSettingsWrite = { promise: pendingPromise, outcome };
    for (const key of uniqueKeys) pendingWrites.set(key, pending);
    let latestSnapshot: AppSettings | null = null;
    let attemptedKeys: string[] | null = null;
    const newestSnapshot = (): AppSettings =>
      latestSnapshot && latestSnapshot.revision > settings.value.revision
        ? deepCopy(latestSnapshot)
        : installedSettingsSnapshot(settings.value.revision);
    /** Dependent keys acquired from the base must not keep a call alive after
     *  every primary key it owns has been superseded by newer writes. */
    const activePrimaryKeys = () =>
      activeKeysFor(token).filter((key) => primaryKeys.includes(key));
    /** Only keys present in the attempted patch can own success/error state. */
    const attributed = (active: string[]): string[] =>
      attemptedKeys === null
        ? active
        : active.filter((key) => attemptedKeys?.includes(key));
    const fail = (active: string[], message: string): SettingsSaveResult => {
      const keys = attributed(active);
      if (keys.length === 0) return { ok: false, superseded: true };
      // A superseded predecessor may have committed a newer revision that was
      // handed forward instead of installed. On failure install that accepted
      // backend snapshot so the store/baselines match settings.json and
      // failure reverts do not discard the committed change.
      if (latestSnapshot) installIfNewer(latestSnapshot);
      const display = `${errorPrefix}: ${message}`;
      for (const key of keys) setSaveError(key, display);
      console.error(errorPrefix, message);
      return { ok: false, superseded: false, error: message };
    };
    try {
      if (priorPending.length > 0) {
        await Promise.all(priorPending.map((entry) => entry.promise));
        for (const entry of priorPending) {
          const snapshot = entry.outcome.settings;
          if (
            snapshot &&
            (!latestSnapshot || snapshot.revision > latestSnapshot.revision)
          ) {
            latestSnapshot = snapshot;
          }
        }
      }
      const maxAttempts = 5;
      let base = newestSnapshot();
      /** Acquire dependent field keys from the base actually being mutated
       *  (after waiting on prior writes and stale rebases). Waiting happens
       *  before acquiring so an earlier independent write is never silently
       *  superseded; a late-arriving writer still serializes behind us. */
      const ensureDependentKeys = async (
        candidate: AppSettings,
      ): Promise<AppSettings> => {
        if (!extraKeysForBase) return candidate;
        let current = candidate;
        for (let wait = 0; wait < 10; wait++) {
          if (activePrimaryKeys().length === 0) return current;
          const required = extraKeysForBase(current).filter(
            (key) => !uniqueKeys.includes(key),
          );
          if (required.length === 0) return current;
          const blocking = [
            ...new Set(
              required
                .map((key) => pendingWrites.get(key))
                .filter(
                  (entry): entry is PendingSettingsWrite =>
                    entry !== undefined && entry !== pending,
                ),
            ),
          ];
          if (blocking.length === 0) {
            const extraToken = beginWrite(required);
            for (const [key, generation] of extraToken) {
              token.set(key, generation);
              pendingWrites.set(key, pending);
              uniqueKeys.push(key);
            }
            return current;
          }
          await Promise.all(blocking.map((entry) => entry.promise));
          for (const entry of blocking) {
            const snapshot = entry.outcome.settings;
            if (
              snapshot &&
              (!latestSnapshot || snapshot.revision > latestSnapshot.revision)
            ) {
              latestSnapshot = snapshot;
            }
          }
          current = newestSnapshot();
        }
        throw new Error(
          "settings still changing while acquiring dependent keys",
        );
      };
      for (let attempt = 0; attempt < maxAttempts; attempt++) {
        base = await ensureDependentKeys(base);
        const active = activeKeysFor(token);
        if (activePrimaryKeys().length === 0) {
          return { ok: false, superseded: true };
        }
        attemptedKeys = active;
        const next = mutate(base, new Set(active));
        const patch = backendPatch(base, next);
        if (Object.keys(patch).length === 0) {
          const allActive = active.length === uniqueKeys.length;
          if (allActive) installIfNewer(base);
          // No backend write occurred: reconcile the base, but do not clear a
          // prior keyed failure. Programmatic failure reverts re-issue a
          // baseline-equal value and must not erase the error being shown.
          return { ok: true, settings: allActive ? settings.value : base };
        }
        attemptedKeys = changedWriteKeys(active, base, next);
        const result = await saveSettingsPatch(patch, base.revision);
        if (result.ok) {
          latestSnapshot = result.settings;
        } else if (result.stale) {
          latestSnapshot = result.stale;
        }
        const activeAfter = activeKeysFor(token);
        if (activeAfter.length === 0 || activePrimaryKeys().length === 0) {
          return { ok: false, superseded: true };
        }
        if (result.ok) {
          const allActive = activeAfter.length === uniqueKeys.length;
          if (allActive) installIfNewer(result.settings);
          for (const key of attributed(activeAfter)) clearSaveError(key);
          return {
            ok: true,
            settings: allActive ? settings.value : result.settings,
          };
        }
        if (result.stale && attempt < maxAttempts - 1) {
          base = deepCopy(result.stale);
          continue;
        }
        return fail(
          activeAfter,
          result.stale
            ? `settings still changing after ${maxAttempts - 1} rebases; retry the operation`
            : result.message,
        );
      }
      return fail(activeKeysFor(token), "settings save failed after rebase");
    } catch (e) {
      const active = activeKeysFor(token);
      if (active.length === 0) return { ok: false, superseded: true };
      return fail(active, e instanceof Error ? e.message : String(e));
    } finally {
      outcome.settings = latestSnapshot;
      resolvePending();
      for (const key of uniqueKeys) {
        if (pendingWrites.get(key) === pending) pendingWrites.delete(key);
      }
      // A settled key has no in-flight desired value left; the installed
      // backend baseline (or restored failure snapshot) is authoritative.
      for (const key of [...lastDesiredViewPrefs.keys()]) {
        if (!pendingWrites.has(viewPrefsWriteKey(key))) {
          lastDesiredViewPrefs.delete(key);
        }
      }
    }
  }

  async function updateLogFilePath(path: string): Promise<SettingsSaveResult> {
    return persistWithRebase(
      ["logFilePath"],
      (current, active) =>
        active.has("logFilePath") ? { ...current, logFilePath: path } : current,
      "Settings could not be saved",
    );
  }

  async function updateGameDataPath(path: string): Promise<SettingsSaveResult> {
    return persistWithRebase(
      ["gameDataPath"],
      (base, active) => {
        if (!active.has("gameDataPath")) return base;
        const next = { ...base, gameDataPath: path };
        // Update a derived log path in the same patch even if a newer
        // logFilePath write superseded the dependent generation: that newer
        // write serializes behind this pending write, adopts this committed
        // snapshot, and either overrides it on success or its failure revert
        // preserves this derived path. A custom log path is left untouched.
        if (
          base.gameDataPath &&
          base.logFilePath.startsWith(base.gameDataPath)
        ) {
          next.logFilePath =
            path + base.logFilePath.slice(base.gameDataPath.length);
        }
        return next;
      },
      "Settings could not be saved",
      (base) =>
        base.gameDataPath && base.logFilePath.startsWith(base.gameDataPath)
          ? ["logFilePath"]
          : [],
    );
  }

  /** Keys changed versus the last installed per-key baseline (revision is CAS-only). */
  function changedSettingsKeys(
    values: Partial<AppSettings>,
  ): (keyof AppSettings)[] {
    const keys: (keyof AppSettings)[] = [];
    for (const key of Object.keys(values) as (keyof AppSettings)[]) {
      if (key === "revision") continue;
      if (
        !settingsBaselines.has(key) ||
        JSON.stringify(settingsBaselines.get(key)) !==
          JSON.stringify(values[key])
      ) {
        keys.push(key);
      }
    }
    return keys;
  }

  /**
   * Partial callers name explicit keys: every supplied key still begins its
   * write generation even when the desired value equals the last baseline
   * (reversing an in-flight write). Whole-map callers (all known keys present)
   * are reduced to keys that differ from baseline, so an unchanged stale
   * snapshot never supersedes a co-fired winner's key.
   */
  function requestedSettingsKeys(
    values: Partial<AppSettings>,
  ): (keyof AppSettings)[] {
    const provided = (Object.keys(values) as (keyof AppSettings)[]).filter(
      (key) => key !== "revision",
    );
    if (provided.length === 0) return [];
    const knownKeys = [...settingsBaselines.keys()];
    const isWholeMap =
      knownKeys.length > 0 && knownKeys.every((key) => key in values);
    return isWholeMap ? changedSettingsKeys(values) : provided;
  }

  /**
   * Patch one or more named settings keys. Every caller must handle the
   * result: `ok` on commit, `superseded` when a newer write owns every key, or
   * `superseded: false` with the raw error (also recorded under each
   * still-current key). Partial keys always take ownership; whole-map callers
   * are reduced to keys that differ from the last installed baseline.
   */
  async function updateSettings(
    newSettings: Partial<AppSettings>,
  ): Promise<SettingsSaveResult> {
    const values = deepCopy(newSettings);
    const requestedKeys = requestedSettingsKeys(values);
    if (requestedKeys.length === 0) {
      return { ok: true, settings: settings.value };
    }
    const keyNames = requestedKeys.map((key) => String(key));
    return persistWithRebase(
      keyNames,
      (current, active) => {
        const next = { ...current } as Record<string, unknown>;
        for (const key of requestedKeys) {
          if (active.has(String(key))) {
            next[key] = (values as Record<string, unknown>)[key];
          }
        }
        return next as unknown as AppSettings;
      },
      "Settings could not be saved",
    );
  }

  function getPlayerLogPath(): string {
    return settings.value.gameDataPath + "/Player.log";
  }

  return {
    settings,
    settingsFilePath,
    isLoaded,
    installGeneration,
    saveErrors,
    setSaveError,
    clearSaveError,
    initialize,
    installFromBackend,
    reloadFromBackend,
    updateViewPrefs,
    updateLogFilePath,
    updateGameDataPath,
    updateSettings,
    getPlayerLogPath,
  };
});

if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useSettingsStore, import.meta.hot));
}
