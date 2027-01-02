/**
 * Pins for runDeleteTransition committed-failure cleanup: both the outer
 * post-commit catch and the committed-retry non-settings-follow error catch
 * forget the deleted identity's timer cache (mirroring rename).
 * Run: `node --test src/composables/startupDeleteForgetIdentity.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { afterEach, describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
// @ts-ignore: no @types/node on purpose
import { registerHooks } from "node:module";
// @ts-ignore: no @types/node on purpose
import { existsSync } from "node:fs";
// @ts-ignore: no @types/node on purpose
import { fileURLToPath } from "node:url";
import { createPinia, setActivePinia } from "pinia";
import { nextTick } from "vue";
import type { BackendSettings } from "../stores/settingsStore.ts";

const scope = globalThis as unknown as Record<string, unknown>;

const EVENT_MOCK = `export function listen() { return Promise.resolve(() => {}); }`;
const AUTO_WATCH_MOCK = `export function useAutoSkillbookWatch() {
  return { initAutoWatch: async () => {} };
}`;
const STALL_TRACKER_MOCK = `export function useStallTrackerStore() {
  return { loadStats: async () => {}, loadFilterOptions: async () => {} };
}`;

// Startup store modules use bundler-style extensionless imports and Tauri
// event listening; mock listen and the two unused startup stores so the pure
// node test runner can drive delete transitions directly.
registerHooks({
  resolve(
    specifier: string,
    context: { parentURL?: string },
    nextResolve: (specifier: string, context: unknown) => unknown,
  ) {
    if (specifier === "@tauri-apps/api/event") {
      return {
        url: `data:text/javascript,${encodeURIComponent(EVENT_MOCK)}`,
        shortCircuit: true,
      };
    }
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
  load(
    url: string,
    context: unknown,
    nextLoad: (url: string, context: unknown) => unknown,
  ) {
    if (url.endsWith("/src/composables/useAutoSkillbookWatch.ts")) {
      return { format: "module", source: AUTO_WATCH_MOCK, shortCircuit: true };
    }
    if (url.endsWith("/src/stores/stallTrackerStore.ts")) {
      return {
        format: "module",
        source: STALL_TRACKER_MOCK,
        shortCircuit: true,
      };
    }
    return nextLoad(url, context);
  },
});

const storage = new Map<string, string>();
Object.defineProperty(globalThis, "localStorage", {
  configurable: true,
  value: {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => {
      storage.set(key, value);
    },
    removeItem: (key: string) => {
      storage.delete(key);
    },
    clear: () => {
      storage.clear();
    },
  },
});

// Dynamic imports are required because registerHooks must run before the store
// graph's extensionless specifiers are resolved by the node loader.
const { useStartupStore } = await import("../stores/startupStore.ts");
const { useSettingsStore } = await import("../stores/settingsStore.ts");
const { useTimerStore } = await import("../stores/timerStore.ts");

type InvokeHandler = (
  cmd: string,
  args?: Record<string, unknown>,
) => unknown | Promise<unknown>;

let invokeHandler: InvokeHandler = (cmd) =>
  cmd === "get_user_timers" ? [] : null;

function installWindow(): void {
  scope.window = {
    __TAURI_INTERNALS__: {
      invoke: (cmd: string, args?: Record<string, unknown>) =>
        Promise.resolve(invokeHandler(cmd, args)),
    },
    addEventListener() {},
  };
  scope.document = {
    visibilityState: "visible",
    documentElement: { style: { setProperty() {}, zoom: "" } },
    addEventListener() {},
  };
}

function makeBackend(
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

async function flush(): Promise<void> {
  for (let i = 0; i < 10; i++) await Promise.resolve();
  await nextTick();
  for (let i = 0; i < 10; i++) await Promise.resolve();
  await nextTick();
}

function aliceCacheKey(): string {
  return `glogger-user-timers:${encodeURIComponent("Alice")}@${encodeURIComponent("Dreva")}`;
}

function seedStaleTimer(id: string): void {
  storage.set(
    aliceCacheKey(),
    JSON.stringify([
      {
        id,
        label: "Stale timer",
        durationSecs: 60,
        endsAt: null,
        pausedRemaining: 30,
      },
    ]),
  );
}

afterEach(() => {
  storage.clear();
  invokeHandler = (cmd) => (cmd === "get_user_timers" ? [] : null);
});

describe("startupStore delete failure timer cleanup", () => {
  it("forgets the deleted identity's timer cache when a post-commit follow-up throws", async () => {
    installWindow();
    setActivePinia(createPinia());
    const settings = useSettingsStore();
    settings.installFromBackend(
      makeBackend({
        active_character_name: "Alice",
        active_server_name: "Dreva",
      }),
    );
    invokeHandler = async (cmd) => {
      if (cmd === "get_user_timers") return [];
      if (cmd === "delete_character") {
        return makeBackend({
          revision: 1,
          active_character_name: null,
          active_server_name: null,
        });
      }
      return null;
    };
    const startup = useStartupStore();
    const timerStore = useTimerStore();
    try {
      await flush();
      seedStaleTimer("1");
      settings.installFromBackend = () => {
        throw new Error("install boom");
      };
      const result = await startup.deleteCharacter("Alice", "Dreva");
      assert.equal(result.committed, true);
      assert.match(result.message ?? "", /install boom/);
      assert.equal(
        storage.get(aliceCacheKey()),
        undefined,
        "outer committed catch forgot the deleted identity's timer cache",
      );
      assert.equal(startup.identityTransition.phase, "retryable-failure");
    } finally {
      timerStore.stopTicking();
    }
  });

  it("does not forget the timer cache when delete fails before commit", async () => {
    installWindow();
    setActivePinia(createPinia());
    const settings = useSettingsStore();
    settings.installFromBackend(
      makeBackend({
        active_character_name: "Alice",
        active_server_name: "Dreva",
      }),
    );
    invokeHandler = async (cmd) => {
      if (cmd === "get_user_timers") return [];
      if (cmd === "delete_character") throw new Error("pre-commit boom");
      return null;
    };
    const startup = useStartupStore();
    const timerStore = useTimerStore();
    let forgetCalls = 0;
    const forgetIdentity = timerStore.forgetIdentity;
    timerStore.forgetIdentity = (
      ...args: Parameters<typeof forgetIdentity>
    ) => {
      forgetCalls++;
      return forgetIdentity(...args);
    };
    try {
      await flush();
      seedStaleTimer("1");
      const result = await startup.deleteCharacter("Alice", "Dreva");
      assert.equal(result.committed, false);
      assert.match(result.message ?? "", /pre-commit boom/);
      assert.equal(forgetCalls, 0, "pre-commit failure must not forget timers");
      assert.notEqual(
        storage.get(aliceCacheKey()),
        undefined,
        "pre-commit failure must not clear the timer cache",
      );
      assert.equal(startup.identityTransition.phase, "retryable-failure");
    } finally {
      timerStore.forgetIdentity = forgetIdentity;
      timerStore.stopTicking();
    }
  });

  it("forgets the deleted identity's timer cache when a committed delete retry fails", async () => {
    installWindow();
    setActivePinia(createPinia());
    const settings = useSettingsStore();
    settings.installFromBackend(
      makeBackend({
        active_character_name: "Alice",
        active_server_name: "Dreva",
      }),
    );
    let deleteCalls = 0;
    invokeHandler = async (cmd) => {
      if (cmd === "get_user_timers") return [];
      if (cmd === "delete_character") {
        deleteCalls++;
        if (deleteCalls === 1) {
          throw new Error("delete committed [settings-follow] failed");
        }
        throw new Error("network down");
      }
      return null;
    };
    settings.reloadFromBackend = async () => true;
    const startup = useStartupStore();
    const timerStore = useTimerStore();
    try {
      await flush();
      seedStaleTimer("1");
      const first = await startup.deleteCharacter("Alice", "Dreva");
      assert.equal(first.committed, true);
      assert.equal(startup.identityTransition.retry?.operation, "delete");
      assert.equal(startup.identityTransition.retry?.committed, true);

      // Re-seed after the settings-follow branch's own forgetIdentity so only
      // the committed-retry catch can clear the cache.
      seedStaleTimer("2");
      const result = await startup.retryIdentityTransition();
      assert.equal(result?.committed, true);
      assert.match(result?.message ?? "", /network down/);
      assert.equal(deleteCalls, 2);
      assert.equal(
        storage.get(aliceCacheKey()),
        undefined,
        "committed-retry catch forgot the deleted identity's timer cache",
      );
      assert.equal(timerStore.timers.length, 0);
    } finally {
      timerStore.stopTicking();
    }
  });
});
