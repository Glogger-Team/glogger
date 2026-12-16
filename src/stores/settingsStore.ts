import { defineStore, acceptHMRUpdate } from "pinia";
import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import type { WatchRule } from "../types/database";
import { baselineFor, deepCopy } from "../composables/viewPrefsBaseline";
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
    viewPreferences: settings.view_preferences ?? {},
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

type SaveResult =
  | { ok: true; settings: AppSettings }
  | { ok: false; stale: AppSettings | null; message: string };

/** Sends the settings' own revision as the expected base; never writes stale. */
async function saveSettings(settings: AppSettings): Promise<SaveResult> {
  try {
    const saved = await invoke<BackendSettings>("save_settings", {
      settings: toBackendSettings(settings),
      expectedRevision: settings.revision,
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
  /** Last settings-save failure, surfaced in the app shell (not console-only). */
  const saveError = ref("");
  /** Monotonic stamp bumped on every saveError set; ownership checks compare stamps, not banner text. */
  const saveErrorSeq = ref(0);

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
    applyDerived(incoming);
    isLoaded.value = true;
    return true;
  }

  async function initialize(force = false): Promise<boolean> {
    if (isLoaded.value && !force) return true;

    // A failed read is `null`: keep whatever is loaded — on the forced re-read
    // that is the splash-phase copy — instead of replacing it with defaults,
    // which a later full-object `save_settings` would then persist. `isLoaded`
    // stays false when the *first* load fails, so the next call retries.
    const loaded = await loadSettings();
    if (!loaded) return false;
    if (installIfNewer({ ...getDefaultSettings(), ...loaded })) {
      seedViewPrefBaselines(settings.value);
    }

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
    if (installed) seedViewPrefBaselines(settings.value);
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
   * the fresh settings after a CAS rejection, so a losing writer's whole-map
   * snapshot cannot overwrite a winner's different key (same-key value-form
   * writes still settle by revision order).
   */
  async function updateViewPrefs<T extends Record<string, unknown>>(
    key: string,
    value: T | ((current: T | undefined) => T),
    isCurrent: () => boolean = () => true,
  ) {
    // Use the persisted baseline captured at load/install, not a copy of the
    // live store: sibling stores mutate aliased arrays in place right after
    // load(), so a save-entry copy would already contain their change and the
    // CAS rebase would see an empty delta and drop it.
    const snapshot = viewPrefBaselines.has(key)
      ? (deepCopy(viewPrefBaselines.get(key)) as T | undefined)
      : baselineFor<T>(settings.value.viewPreferences, key);
    const bannerSeqAtStart = saveErrorSeq.value;
    try {
      await persistWithRebase((current) => {
        const existing = current.viewPreferences[key] as T | undefined;
        const next =
          typeof value === "function"
            ? (value as (c: T | undefined) => T)(existing)
            : // Value form: replay only fields changed since our snapshot, so a
              // concurrent writer's other fields of this same key survive.
              {
                ...(existing ?? {}),
                ...deltaFrom(snapshot, value),
              };
        return {
          ...current,
          viewPreferences: { ...current.viewPreferences, [key]: next },
        };
      }, isCurrent);
      // Clear only if nobody else replaced the banner while we saved: a
      // concurrent writer's fresh failure must not be erased by our success.
      if (saveErrorSeq.value === bannerSeqAtStart) saveError.value = "";
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      // Mirror updateSettings: supersession means the backend accepted the
      // write (a newer generation owns the save), so only a real failure
      // deserves the visible banner. Direct callers previously logged to the
      // console only, losing prefs silently on restart.
      if (!message.includes("superseded")) {
        saveError.value = `Preferences could not be saved: ${message}`;
        saveErrorSeq.value++;
        console.error("view prefs save failed:", e);
      }
      throw e;
    }
  }

  /** Save a mutation, rebasing on fresh settings until writes quiesce (capped). */
  async function persistWithRebase(
    mutate: (current: AppSettings) => AppSettings,
    isCurrent: () => boolean = () => true,
  ): Promise<AppSettings> {
    const maxAttempts = 5;
    let base = settings.value;
    for (let attempt = 0; attempt < maxAttempts; attempt++) {
      // A newer click invalidates this sequence: stop before issuing a write
      // with older field values, and again before installing the response.
      if (!isCurrent()) throw new Error("settings save superseded");
      const result = await saveSettings(mutate(base));
      if (result.ok) {
        // The backend accepted this write: always adopt its revision and
        // refresh the baseline BEFORE honouring local supersession, or the
        // next generation would diff against a stale pre-write baseline.
        if (installIfNewer(result.settings)) {
          seedViewPrefBaselines(result.settings);
        }
        if (!isCurrent()) throw new Error("settings save superseded");
        return result.settings;
      }
      if (!isCurrent()) throw new Error("settings save superseded");
      if (result.stale && attempt < maxAttempts - 1) {
        base = result.stale;
        continue;
      }
      throw new Error(
        result.stale
          ? `settings still changing after ${maxAttempts - 1} rebases; retry the operation`
          : result.message,
      );
    }
    throw new Error("settings save failed after rebase");
  }

  async function updateLogFilePath(path: string) {
    await persistWithRebase((current) => ({ ...current, logFilePath: path }));
  }

  async function updateGameDataPath(path: string) {
    await persistWithRebase((current) => {
      const next = { ...current, gameDataPath: path };
      // Update log path only if it was derived from the old game data path.
      if (
        current.gameDataPath &&
        next.logFilePath.startsWith(current.gameDataPath)
      ) {
        next.logFilePath =
          path + next.logFilePath.slice(current.gameDataPath.length);
      }
      return next;
    });
  }

  /** Returns false on save failure instead of throwing (no bare-call rejections). */
  async function updateSettings(
    newSettings: Partial<AppSettings>,
    isCurrent: () => boolean = () => true,
  ): Promise<boolean> {
    const bannerSeqAtStart = saveErrorSeq.value;
    try {
      await persistWithRebase(
        (current) => ({ ...current, ...newSettings }),
        isCurrent,
      );
      if (saveErrorSeq.value === bannerSeqAtStart) saveError.value = "";
      return true;
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      // Supersession means the backend accepted the write; only a real save
      // failure deserves the visible error banner.
      if (!message.includes("superseded")) {
        saveError.value = `Settings could not be saved: ${message}`;
        saveErrorSeq.value++;
        console.error("settings save failed:", e);
      }
      return false;
    }
  }

  function getPlayerLogPath(): string {
    return settings.value.gameDataPath + "/Player.log";
  }

  return {
    settings,
    settingsFilePath,
    isLoaded,
    saveError,
    saveErrorSeq,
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
