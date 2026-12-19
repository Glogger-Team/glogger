/**
 * Regression pins for useViewPrefs shared refs: every authoritative settings
 * install (including a second install from a forced reload after catch-up)
 * re-seeds already-created refs, while a pending unsaved update still wins.
 * Run: `node --test src/composables/useViewPrefs.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { effectScope, nextTick } from "vue";
import { createPinia, setActivePinia } from "pinia";
import { useViewPrefs } from "./useViewPrefs.ts";
import {
  useSettingsStore,
  type BackendSettings,
} from "../stores/settingsStore.ts";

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

function createFakeTauri(initial: BackendSettings) {
  let current = structuredClone(initial);
  let failSaves = false;

  async function invoke(cmd: string, args?: Record<string, unknown>) {
    if (cmd === "load_settings") return structuredClone(current);
    if (cmd === "get_settings_file_path") return "/tmp/settings.json";
    if (cmd === "save_settings_patch") {
      if (failSaves) throw new Error("disk full");
      const patch = args?.patch as Record<string, unknown>;
      if (args?.expectedRevision !== current.revision) {
        throw JSON.stringify({
          kind: "stale_revision",
          current: structuredClone(current),
        });
      }
      const next = { ...current } as unknown as Record<string, unknown>;
      let changed = false;
      for (const [key, value] of Object.entries(patch)) {
        if (JSON.stringify(next[key]) !== JSON.stringify(value)) {
          next[key] = value;
          changed = true;
        }
      }
      if (changed) {
        next.revision = current.revision + 1;
        current = next as unknown as BackendSettings;
      }
      return structuredClone(current);
    }
    throw new Error(`unexpected command: ${cmd}`);
  }

  const scope = globalThis as unknown as Record<string, unknown>;
  scope.window = {
    __TAURI_INTERNALS__: { invoke },
    addEventListener() {},
  };
  scope.document = {
    visibilityState: "visible",
    documentElement: { style: { setProperty() {}, zoom: "" } },
    addEventListener() {},
  };
  return {
    get current() {
      return current;
    },
    setBackend(next: BackendSettings) {
      current = structuredClone(next);
    },
    setFailSaves(next: boolean) {
      failSaves = next;
    },
  };
}

let keySeq = 0;

interface MockTimerContext {
  mock: {
    timers: {
      enable(options: { apis: string[] }): void;
      tick(ms: number): void;
    };
  };
}

describe("useViewPrefs shared ref re-seed", () => {
  it("re-seeds an already-created shared ref on a second authoritative install", async () => {
    const key = `shared-reseed-${++keySeq}`;
    const tauri = createFakeTauri(
      makeBackend({ view_preferences: { [key]: { collapsed: true } } }),
    );
    setActivePinia(createPinia());
    const store = useSettingsStore();
    const { prefs } = useViewPrefs(key, { collapsed: false });
    assert.equal(prefs.value.collapsed, false);

    assert.equal(await store.initialize(), true);
    await nextTick();
    assert.equal(prefs.value.collapsed, true);

    tauri.setBackend(
      makeBackend({
        revision: 2,
        view_preferences: { [key]: { collapsed: false } },
      }),
    );
    assert.equal(await store.initialize(true), true);
    await nextTick();
    assert.equal(prefs.value.collapsed, false);
  });

  it("keeps re-seeding a cached shared ref after the first consumer scope stops", async () => {
    const key = `shared-detached-${++keySeq}`;
    const tauri = createFakeTauri(
      makeBackend({ view_preferences: { [key]: { collapsed: false } } }),
    );
    setActivePinia(createPinia());
    const store = useSettingsStore();
    const consumerScope = effectScope();
    const first = consumerScope.run(() =>
      useViewPrefs(key, { collapsed: false }),
    );
    if (!first) throw new Error("useViewPrefs did not run");
    assert.equal(await store.initialize(), true);
    await nextTick();
    assert.equal(first.prefs.value.collapsed, false);

    // Simulate the first component unmounting while _sharedRefs still holds the
    // shared ref. The re-seed watcher must keep observing later installs.
    consumerScope.stop();
    tauri.setBackend(
      makeBackend({
        revision: 2,
        view_preferences: { [key]: { collapsed: true } },
      }),
    );
    assert.equal(await store.initialize(true), true);
    await nextTick();
    assert.equal(first.prefs.value.collapsed, true);
  });

  it("keeps a pending unsaved update when an authoritative install arrives", async (t: MockTimerContext) => {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const key = `shared-pending-${++keySeq}`;
    const tauri = createFakeTauri(
      makeBackend({ view_preferences: { [key]: { collapsed: false } } }),
    );
    setActivePinia(createPinia());
    const store = useSettingsStore();
    assert.equal(await store.initialize(), true);
    const { prefs, update } = useViewPrefs(key, { collapsed: false });
    assert.equal(prefs.value.collapsed, false);

    update({ collapsed: true });
    tauri.setBackend(
      makeBackend({
        revision: 2,
        view_preferences: { [key]: { collapsed: false } },
      }),
    );
    assert.equal(await store.initialize(true), true);
    await nextTick();
    assert.equal(prefs.value.collapsed, true);

    // Drain the debounced save deterministically; the local choice persists.
    t.mock.timers.tick(550);
    for (let i = 0; i < 10; i++) await Promise.resolve();
    await nextTick();
    assert.equal(prefs.value.collapsed, true);
    const saved = tauri.current.view_preferences[key];
    assert.ok(saved && typeof saved === "object" && "collapsed" in saved);
    assert.equal(saved.collapsed, true);
  });

  it("re-seeds after a successful save when an authoritative install arrives idle", async (t: MockTimerContext) => {
    // mutant-killing: dropping the success-branch settledGeneration assignment
    // leaves the update permanently pending and blocks this re-seed.
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const key = `shared-idle-reseed-after-success-${++keySeq}`;
    const tauri = createFakeTauri(
      makeBackend({ view_preferences: { [key]: { collapsed: false } } }),
    );
    setActivePinia(createPinia());
    const store = useSettingsStore();
    assert.equal(await store.initialize(), true);
    const { prefs, update } = useViewPrefs(key, { collapsed: false });

    update({ collapsed: true });
    t.mock.timers.tick(550);
    for (let i = 0; i < 10; i++) await Promise.resolve();
    await nextTick();
    assert.equal(prefs.value.collapsed, true);
    const saved = tauri.current.view_preferences[key];
    assert.ok(saved && typeof saved === "object" && "collapsed" in saved);
    assert.equal(saved.collapsed, true);

    // No update is pending anymore, so a later authoritative install re-seeds.
    tauri.setBackend(
      makeBackend({
        revision: 2,
        view_preferences: { [key]: { collapsed: false } },
      }),
    );
    assert.equal(await store.initialize(true), true);
    await nextTick();
    assert.equal(prefs.value.collapsed, false);
  });

  it("re-seeds after a terminal save failure stops retrying", async (t: MockTimerContext) => {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const key = `shared-terminal-failure-${++keySeq}`;
    const tauri = createFakeTauri(
      makeBackend({ view_preferences: { [key]: { collapsed: false } } }),
    );
    setActivePinia(createPinia());
    const store = useSettingsStore();
    assert.equal(await store.initialize(), true);
    const { prefs, update } = useViewPrefs(key, { collapsed: false });

    tauri.setFailSaves(true);
    update({ collapsed: true });
    // Debounce, then both retries, then the terminal failure settles.
    for (const delay of [550, 500, 1000]) {
      t.mock.timers.tick(delay);
      for (let i = 0; i < 10; i++) await Promise.resolve();
    }
    await nextTick();
    assert.equal(prefs.value.collapsed, true);

    // No save is pending anymore, so a later authoritative install re-seeds.
    tauri.setBackend(
      makeBackend({
        revision: 2,
        view_preferences: { [key]: { collapsed: false } },
      }),
    );
    assert.equal(await store.initialize(true), true);
    await nextTick();
    assert.equal(prefs.value.collapsed, false);
  });

  it("re-seeds after a terminal save failure when an install landed while pending", async (t: MockTimerContext) => {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const key = `shared-terminal-failure-during-pending-${++keySeq}`;
    const tauri = createFakeTauri(
      makeBackend({ view_preferences: { [key]: { collapsed: false } } }),
    );
    setActivePinia(createPinia());
    const store = useSettingsStore();
    assert.equal(await store.initialize(), true);
    const { prefs, update } = useViewPrefs(key, { collapsed: false });

    tauri.setFailSaves(true);
    update({ collapsed: true });
    // An authoritative install lands while the update is still pending; the
    // pending local update keeps precedence until it settles.
    tauri.setBackend(
      makeBackend({
        revision: 2,
        view_preferences: { [key]: { collapsed: false } },
      }),
    );
    assert.equal(await store.initialize(true), true);
    await nextTick();
    assert.equal(prefs.value.collapsed, true);

    // Debounce, then both retries, then the terminal failure settles.
    for (const delay of [550, 500, 1000]) {
      t.mock.timers.tick(delay);
      for (let i = 0; i < 10; i++) await Promise.resolve();
    }
    await nextTick();
    // Nothing is pending anymore, so the install from inside the pending
    // window re-seeds the shared ref.
    assert.equal(prefs.value.collapsed, false);
  });

  it("does not re-seed a later terminal failure after an earlier successful save", async (t: MockTimerContext) => {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const key = `shared-terminal-failure-after-success-${++keySeq}`;
    const tauri = createFakeTauri(
      makeBackend({ view_preferences: { [key]: { collapsed: false } } }),
    );
    setActivePinia(createPinia());
    const store = useSettingsStore();
    assert.equal(await store.initialize(), true);
    const { prefs, update } = useViewPrefs(key, { collapsed: false });

    // First update succeeds; its accepted install lands while it is pending.
    update({ collapsed: true });
    t.mock.timers.tick(550);
    for (let i = 0; i < 10; i++) await Promise.resolve();
    await nextTick();
    assert.equal(prefs.value.collapsed, true);
    const saved = tauri.current.view_preferences[key];
    assert.ok(saved && typeof saved === "object" && "collapsed" in saved);
    assert.equal(saved.collapsed, true);

    // A later update fails terminally with no new authoritative install. The
    // failed local value must remain visible instead of reverting to the
    // earlier saved value.
    tauri.setFailSaves(true);
    update({ collapsed: false });
    for (const delay of [550, 500, 1000]) {
      t.mock.timers.tick(delay);
      for (let i = 0; i < 10; i++) await Promise.resolve();
    }
    await nextTick();
    assert.equal(prefs.value.collapsed, false);
  });

  it("prunes retired view-pref keys on load and drops them from the next write", async () => {
    const untouchedKey = `untouched-${++keySeq}`;
    const newKey = `test-key-${++keySeq}`;
    const tauri = createFakeTauri(
      makeBackend({
        view_preferences: {
          "dashboard.recipe-items-known": { collapsed: true },
          [untouchedKey]: { collapsed: false },
        },
      }),
    );
    setActivePinia(createPinia());
    const store = useSettingsStore();

    assert.equal(await store.initialize(), true);
    assert.equal(
      "dashboard.recipe-items-known" in store.settings.viewPreferences,
      false,
    );
    assert.deepEqual(store.settings.viewPreferences[untouchedKey], {
      collapsed: false,
    });
    // Loading alone does not write; the orphan persists until the next save.
    assert.ok("dashboard.recipe-items-known" in tauri.current.view_preferences);

    const result = await store.updateViewPrefs(newKey, { collapsed: true });
    assert.equal(result.ok, true);
    assert.equal(
      "dashboard.recipe-items-known" in store.settings.viewPreferences,
      false,
    );
    assert.deepEqual(store.settings.viewPreferences[untouchedKey], {
      collapsed: false,
    });
    assert.deepEqual(store.settings.viewPreferences[newKey], {
      collapsed: true,
    });
    assert.equal(
      "dashboard.recipe-items-known" in tauri.current.view_preferences,
      false,
    );
    assert.deepEqual(tauri.current.view_preferences[untouchedKey], {
      collapsed: false,
    });
    assert.deepEqual(tauri.current.view_preferences[newKey], {
      collapsed: true,
    });
  });
});
