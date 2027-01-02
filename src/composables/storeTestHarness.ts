/**
 * Shared Node test harness for Pinia store tests: registers the extensionless
 * `.ts` resolver hook, stubs the Tauri window bridge, and installs backend
 * command handlers with call capture.
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { registerHooks } from "node:module";
// @ts-ignore: no @types/node on purpose
import { existsSync } from "node:fs";
// @ts-ignore: no @types/node on purpose
import { fileURLToPath } from "node:url";
import { createPinia, setActivePinia } from "pinia";
import { nextTick } from "vue";
import type { BackendSettings } from "../stores/settingsStore.ts";

registerHooks({
  resolve(
    specifier: string,
    context: { parentURL?: string },
    nextResolve: (specifier: string, context: unknown) => unknown,
  ) {
    if (
      (specifier.startsWith("./") || specifier.startsWith("../")) &&
      !/\.[a-z]+$/i.test(specifier) &&
      context.parentURL?.startsWith("file:")
    ) {
      const candidate = new URL(`${specifier}.ts`, context.parentURL);
      if (existsSync(fileURLToPath(candidate))) {
        return nextResolve(candidate.href, context);
      }
    }
    return nextResolve(specifier, context);
  },
});

// Global stubs (`setInterval`, `setTimeout`, `document`, and `window` set by
// `installBackend`) are process-global and intentionally not restored between
// tests: `node --test` runs each test file in its own process, so isolation
// comes from per-file process boundaries. If tests ever run in one shared
// process, restore these stubs explicitly in a per-test hook.
// Pinia setup stores (e.g. gameStateStore) start background clocks on
// creation; unref the handles so a test process never hangs on them.
function unrefIfNodeTimer(handle: unknown) {
  if (
    handle &&
    typeof handle === "object" &&
    "unref" in handle &&
    typeof handle.unref === "function"
  ) {
    handle.unref();
  }
}
const realSetInterval = globalThis.setInterval;
globalThis.setInterval = ((...args: Parameters<typeof setInterval>) => {
  const handle = realSetInterval(...args);
  unrefIfNodeTimer(handle);
  return handle;
}) as typeof setInterval;
const realSetTimeout = globalThis.setTimeout;
globalThis.setTimeout = ((...args: Parameters<typeof setTimeout>) => {
  const handle = realSetTimeout(...args);
  unrefIfNodeTimer(handle);
  return handle;
}) as typeof setTimeout;

// `settings.installFromBackend()` applies font/opacity/zoom CSS variables
// through `document.documentElement.style`; install the DOM stub at module
// scope so tests that call `setupSettings()` before `installBackend()` work
// in isolated runs too.
const domScope = globalThis as unknown as Record<string, unknown>;
domScope.document ??= {
  visibilityState: "visible",
  documentElement: { style: { setProperty() {}, zoom: "" } },
  addEventListener() {},
};

export interface BackendCall {
  cmd: string;
  args: Record<string, unknown>;
}

export type BackendHandler = (args: Record<string, unknown>) => unknown;

const callbacks = new Map<number, (event: unknown) => void>();
let nextCallbackId = 1;

export function installBackend(handlers: Record<string, BackendHandler> = {}) {
  const calls: BackendCall[] = [];
  async function invoke(cmd: string, args?: Record<string, unknown>) {
    const resolved = args ?? {};
    if (cmd === "plugin:event|listen") {
      return nextCallbackId++;
    }
    if (cmd === "plugin:event|unlisten") {
      return null;
    }
    if (cmd === "get_cache_status") {
      return { item_count: 0 };
    }
    const handler = handlers[cmd];
    if (!handler) throw new Error(`unexpected command: ${cmd}`);
    calls.push({ cmd, args: resolved });
    return handler(resolved);
  }
  const scope = globalThis as unknown as Record<string, unknown>;
  const existingWindow =
    (scope.window as Record<string, unknown> | undefined) ?? {};
  scope.window = {
    ...existingWindow,
    __TAURI_INTERNALS__: {
      invoke,
      transformCallback(callback: (event: unknown) => void) {
        const id = nextCallbackId++;
        callbacks.set(id, callback);
        return id;
      },
    },
    addEventListener() {},
  };
  scope.document ??= {
    visibilityState: "visible",
    documentElement: { style: { setProperty() {}, zoom: "" } },
    addEventListener() {},
  };
  return { calls };
}

/** Deliver a Tauri event payload to the registered listener callback. */
export function emitEvent(handlerId: number, payload: unknown) {
  const callback = callbacks.get(handlerId);
  if (!callback) throw new Error(`no callback registered for ${handlerId}`);
  callback({ payload });
}

export function makeBackendSettings(
  overrides: Partial<BackendSettings> = {},
): BackendSettings {
  return {
    revision: 0,
    log_file_path: "/game/Player.log",
    game_data_path: "/game",
    auto_purge_enabled: false,
    auto_purge_days: 90,
    auto_tail_chat: false,
    auto_tail_player_log: false,
    db_path: null,
    excluded_chat_channels: [],
    dev_mode_enabled: false,
    auto_check_game_data: true,
    auto_update_game_data: true,
    watch_rules: [],
    auto_skillbook_watch_enabled: true,
    auto_skillbook_sound_enabled: false,
    auto_skillbook_blocked_skills: [],
    auto_skillbook_dismissals: [],
    setup_completed: true,
    active_character_name: null,
    active_server_name: null,
    auto_load_last_character: true,
    auto_watch_reports: true,
    report_watch_interval_seconds: 60,
    exclude_max_enchanted_recipes: true,
    market_price_mode: "universal",
    item_valuation_mode: "highest_market_vendor",
    show_raw_json_in_data_browser: false,
    show_unobtainable_items: false,
    timestamp_display_mode: "local",
    timezone_offset_seconds: null,
    manual_timezone_override: null,
    use_24_hour_time: true,
    ui_font_family: "monospace",
    ui_font_size: 16,
    dashboard_widget_opacity: 100,
    ui_scale: 100,
    auto_detect_paths_on_startup: false,
    auto_ingest_player_prev: true,
    player_log_archive_retention_days: 14,
    player_log_archive_max_files: 20,
    player_log_archive_max_mb: 512,
    farming_autosave_minutes: 5,
    auto_start_farming_sessions: false,
    farming_session_cap_minutes: 120,
    view_preferences: {},
    ...overrides,
  };
}

export const { useSettingsStore } = await import("../stores/settingsStore.ts");

export function setupSettings(
  character: string | null = "Alice",
  overrides: Partial<BackendSettings> = {},
) {
  setActivePinia(createPinia());
  const settings = useSettingsStore();
  settings.installFromBackend(
    makeBackendSettings({
      active_character_name: character,
      active_server_name: "Dreva",
      ...overrides,
    }),
  );
  return settings;
}

export async function flush(): Promise<void> {
  for (let i = 0; i < 10; i++) await Promise.resolve();
  await nextTick();
  for (let i = 0; i < 10; i++) await Promise.resolve();
  await nextTick();
}
