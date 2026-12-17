/**
 * Regression pins for the settings per-key write pipeline: same-key writes
 * serialize, a newer generation supersedes the older response (without
 * installing its stale snapshot), and baseline-equal reversals still win.
 * Run: `node --test src/composables/settingsWrite.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { createPinia, setActivePinia } from "pinia";
import { watch } from "vue";
import {
  autoPurgeToggleSettings,
  revertAutoPurgeSettings,
  shouldReconcileSettingsSideEffects,
  shouldSyncSettingsInputsAfterSave,
  useSettingsStore,
  type BackendSettings,
  type SettingsSaveResult,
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

function deferred<T = void>() {
  return Promise.withResolvers<T>();
}

type PatchCall = {
  patch: Record<string, unknown>;
  expectedRevision: number;
};

function createFakeTauri(initial: BackendSettings) {
  let current = structuredClone(initial);
  const calls: PatchCall[] = [];
  let onPatch:
    ((call: PatchCall, index: number) => Promise<void> | void) | undefined;

  async function invoke(cmd: string, args?: Record<string, unknown>) {
    if (cmd === "load_settings") return structuredClone(current);
    if (cmd === "get_settings_file_path") return "/tmp/settings.json";
    if (cmd === "save_settings_patch") {
      const call: PatchCall = {
        patch: args?.patch as Record<string, unknown>,
        expectedRevision: args?.expectedRevision as number,
      };
      const index = calls.length;
      calls.push(call);
      if (onPatch) await onPatch(call, index);
      if (call.expectedRevision !== current.revision) {
        throw JSON.stringify({
          kind: "stale_revision",
          current: structuredClone(current),
        });
      }
      let changed = false;
      const next = { ...current } as unknown as Record<string, unknown>;
      for (const [key, value] of Object.entries(call.patch)) {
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
  const existingWindow = (scope.window as Record<string, unknown>) ?? {};
  scope.window = {
    ...existingWindow,
    __TAURI_INTERNALS__: { invoke },
  };
  scope.document ??= {
    documentElement: { style: { setProperty() {} } },
  };
  return {
    get current() {
      return current;
    },
    calls,
    setOnPatch(fn: (call: PatchCall, index: number) => Promise<void> | void) {
      onPatch = fn;
    },
    applyExternal(patch: Partial<BackendSettings>) {
      current = {
        ...current,
        ...patch,
        revision: current.revision + 1,
      };
    },
  };
}

async function setup(initial: BackendSettings) {
  const tauri = createFakeTauri(initial);
  setActivePinia(createPinia());
  const store = useSettingsStore();
  assert.equal(await store.initialize(), true);
  return { tauri, store };
}

describe("settings per-key write pipeline", () => {
  it("saves without Promise.withResolvers on older WebKit runtimes", async () => {
    const original = Promise.withResolvers;
    Object.defineProperty(Promise, "withResolvers", {
      value: undefined,
      configurable: true,
      writable: true,
    });
    try {
      const { tauri, store } = await setup(
        makeBackend({ auto_tail_chat: false }),
      );
      const result = await store.updateSettings({ autoTailChat: true });
      assert.equal(result.ok, true);
      assert.equal(tauri.calls.length, 1);
      assert.equal(store.settings.autoTailChat, true);
    } finally {
      Object.defineProperty(Promise, "withResolvers", {
        value: original,
        configurable: true,
        writable: true,
      });
    }
  });

  it("a baseline-equal reversal supersedes an in-flight write and wins", async () => {
    const { tauri, store } = await setup(
      makeBackend({ auto_tail_chat: false }),
    );
    const firstStarted = deferred();
    const releaseFirst = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) {
        firstStarted.resolve();
        await releaseFirst.promise;
      }
    });
    const observed: boolean[] = [];
    const stop = watch(
      () => store.settings.autoTailChat,
      (value) => observed.push(value),
      { flush: "sync" },
    );
    const first = store.updateSettings({ autoTailChat: true });
    await firstStarted.promise;
    const second = store.updateSettings({ autoTailChat: false });
    releaseFirst.resolve();
    const [firstResult, secondResult] = await Promise.all([first, second]);
    stop();

    assert.equal(firstResult.ok, false);
    if (!firstResult.ok) assert.equal(firstResult.superseded, true);
    assert.equal(secondResult.ok, true);
    assert.equal(tauri.current.auto_tail_chat, false);
    assert.equal(store.settings.autoTailChat, false);
    assert.deepEqual(observed, []);
    assert.equal(tauri.calls.length, 2);
    assert.deepEqual(tauri.calls[1].patch, { auto_tail_chat: false });
    assert.equal(tauri.calls[1].expectedRevision, 1);
  });

  it("an empty-patch path reversal waits for the in-flight write and restores the baseline", async () => {
    const basePath = "/game/Player.log";
    const { tauri, store } = await setup(
      makeBackend({ log_file_path: basePath }),
    );
    const firstStarted = deferred();
    const releaseFirst = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) {
        firstStarted.resolve();
        await releaseFirst.promise;
      }
    });
    const first = store.updateLogFilePath("/new/Player.log");
    await firstStarted.promise;
    const second = store.updateLogFilePath(basePath);
    releaseFirst.resolve();
    const [firstResult, secondResult] = await Promise.all([first, second]);

    assert.equal(firstResult.ok, false);
    if (!firstResult.ok) assert.equal(firstResult.superseded, true);
    assert.equal(secondResult.ok, true);
    assert.equal(tauri.current.log_file_path, basePath);
    assert.equal(store.settings.logFilePath, basePath);
    assert.equal(tauri.calls.length, 2);
    assert.deepEqual(tauri.calls[1].patch, { log_file_path: basePath });
    assert.equal(tauri.calls[1].expectedRevision, 1);
  });

  it("a viewPrefs value-form reversal supersedes an in-flight write", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        view_preferences: { screen: { collapsed: false } },
      }),
    );
    const firstStarted = deferred();
    const releaseFirst = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) {
        firstStarted.resolve();
        await releaseFirst.promise;
      }
    });
    const first = store.updateViewPrefs("screen", { collapsed: true });
    await firstStarted.promise;
    const second = store.updateViewPrefs("screen", { collapsed: false });
    releaseFirst.resolve();
    const [firstResult, secondResult] = await Promise.all([first, second]);

    assert.equal(firstResult.ok, false);
    if (!firstResult.ok) assert.equal(firstResult.superseded, true);
    assert.equal(secondResult.ok, true);
    assert.equal(tauri.current.view_preferences.screen.collapsed, false);
    assert.equal(store.settings.viewPreferences.screen.collapsed, false);
    assert.equal(tauri.calls.length, 2);
    assert.equal(tauri.calls[1].expectedRevision, 1);
  });

  it("in-place aliased viewPrefs array writes still persist", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        view_preferences: {
          referenceShelf: { pins: [], collapsed: false },
        },
      }),
    );
    const shelf = store.settings.viewPreferences.referenceShelf;
    const pins = shelf.pins;
    if (!Array.isArray(pins)) throw new Error("expected pins array");
    pins.push({ type: "npc", reference: "npc-1", label: "NPC One" });
    const result = await store.updateViewPrefs("referenceShelf", {
      pins,
      collapsed: shelf.collapsed,
    });

    assert.equal(result.ok, true);
    assert.equal(tauri.calls.length, 1);
    assert.deepEqual(tauri.calls[0].patch.view_preferences, {
      referenceShelf: {
        pins: [{ type: "npc", reference: "npc-1", label: "NPC One" }],
        collapsed: false,
      },
    });
    assert.deepEqual(tauri.current.view_preferences.referenceShelf, {
      pins: [{ type: "npc", reference: "npc-1", label: "NPC One" }],
      collapsed: false,
    });
  });

  it("re-applies superseded value-form predecessor fields", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        view_preferences: {
          screen: { a: false, b: false, c: false, z: false },
        },
      }),
    );
    const blockerStarted = deferred();
    const releaseBlocker = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) {
        blockerStarted.resolve();
        await releaseBlocker.promise;
      }
    });
    const blocker = store.updateViewPrefs("screen", {
      a: false,
      b: false,
      c: false,
      z: true,
    });
    await blockerStarted.promise;
    const first = store.updateViewPrefs("screen", {
      a: true,
      b: false,
      c: false,
      z: true,
    });
    const second = store.updateViewPrefs("screen", {
      a: true,
      b: true,
      c: false,
      z: true,
    });
    const third = store.updateViewPrefs("screen", {
      a: true,
      b: true,
      c: true,
      z: true,
    });
    releaseBlocker.resolve();
    const [blockerResult, firstResult, secondResult, thirdResult] =
      await Promise.all([blocker, first, second, third]);

    assert.equal(blockerResult.ok, false);
    if (!blockerResult.ok) assert.equal(blockerResult.superseded, true);
    assert.equal(firstResult.ok, false);
    if (!firstResult.ok) assert.equal(firstResult.superseded, true);
    assert.equal(secondResult.ok, false);
    if (!secondResult.ok) assert.equal(secondResult.superseded, true);
    assert.equal(thirdResult.ok, true);
    assert.equal(tauri.calls.length, 2);
    assert.deepEqual(tauri.current.view_preferences.screen, {
      a: true,
      b: true,
      c: true,
      z: true,
    });
    assert.deepEqual(store.settings.viewPreferences.screen, {
      a: true,
      b: true,
      c: true,
      z: true,
    });
  });

  it("installs the accepted superseding snapshot when the later write fails", async () => {
    const { tauri, store } = await setup(
      makeBackend({ log_file_path: "/old/Player.log" }),
    );
    const firstStarted = deferred();
    const releaseFirst = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) {
        firstStarted.resolve();
        await releaseFirst.promise;
        return;
      }
      if (index === 1) throw new Error("disk full");
    });
    const first = store.updateLogFilePath("/A/Player.log");
    await firstStarted.promise;
    const second = store.updateLogFilePath("/B/Player.log");
    releaseFirst.resolve();
    const [firstResult, secondResult] = await Promise.all([first, second]);

    assert.equal(firstResult.ok, false);
    if (!firstResult.ok) assert.equal(firstResult.superseded, true);
    assert.equal(secondResult.ok, false);
    if (!secondResult.ok) {
      assert.equal(secondResult.superseded, false);
      if (!secondResult.superseded) {
        assert.equal(secondResult.error, "disk full");
      }
    }
    assert.equal(tauri.current.log_file_path, "/A/Player.log");
    assert.equal(tauri.calls.length, 2);
    assert.equal(store.settings.logFilePath, "/A/Player.log");
    assert.notEqual(store.saveErrors.logFilePath, undefined);

    // The installed baseline is A, so retrying the already-committed value is
    // a no-op instead of diffing from a stale pre-A snapshot; no backend write
    // occurred, so the prior failure stays visible.
    const retrySame = await store.updateLogFilePath("/A/Player.log");
    assert.equal(retrySame.ok, true);
    assert.equal(tauri.calls.length, 2);
    assert.notEqual(store.saveErrors.logFilePath, undefined);

    // A real retry that writes a new value clears the keyed error.
    const retry = await store.updateLogFilePath("/B/Player.log");
    assert.equal(retry.ok, true);
    assert.equal(tauri.calls.length, 3);
    assert.equal(store.settings.logFilePath, "/B/Player.log");
    assert.equal(store.saveErrors.logFilePath, undefined);
  });

  it("installs the accepted viewPrefs snapshot when the later write fails", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        view_preferences: { screen: { a: false, b: false } },
      }),
    );
    const firstStarted = deferred();
    const releaseFirst = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) {
        firstStarted.resolve();
        await releaseFirst.promise;
        return;
      }
      if (index === 1) throw new Error("disk full");
    });
    const first = store.updateViewPrefs("screen", { a: true, b: false });
    await firstStarted.promise;
    const second = store.updateViewPrefs("screen", { a: true, b: true });
    releaseFirst.resolve();
    const [firstResult, secondResult] = await Promise.all([first, second]);

    assert.equal(firstResult.ok, false);
    if (!firstResult.ok) assert.equal(firstResult.superseded, true);
    assert.equal(secondResult.ok, false);
    if (!secondResult.ok) {
      assert.equal(secondResult.superseded, false);
      if (!secondResult.superseded) {
        assert.equal(secondResult.error, "disk full");
      }
    }
    assert.deepEqual(tauri.current.view_preferences.screen, {
      a: true,
      b: false,
    });
    assert.deepEqual(store.settings.viewPreferences.screen, {
      a: true,
      b: false,
    });
    assert.notEqual(store.saveErrors["viewPrefs:screen"], undefined);

    const retry = await store.updateViewPrefs("screen", { a: true, b: true });
    assert.equal(retry.ok, true);
    assert.equal(tauri.calls.length, 3);
    assert.deepEqual(tauri.current.view_preferences.screen, {
      a: true,
      b: true,
    });
    assert.deepEqual(store.settings.viewPreferences.screen, {
      a: true,
      b: true,
    });
    assert.equal(store.saveErrors["viewPrefs:screen"], undefined);
  });

  it("concurrent Player.log save does not supersede a failing game-data save", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        game_data_path: "/old/game",
        log_file_path: "/old/game/Player.log",
      }),
    );
    tauri.setOnPatch((_call, index) => {
      if (index === 0) throw new Error("disk full");
    });
    const game = store.updateGameDataPath("/new/game");
    const log = store.updateLogFilePath("/custom/Player.log");
    const [gameResult, logResult] = await Promise.all([game, log]);

    assert.equal(gameResult.ok, false);
    if (!gameResult.ok) {
      assert.equal(gameResult.superseded, false);
      if (!gameResult.superseded) {
        assert.equal(gameResult.error, "disk full");
      }
    }
    assert.equal(logResult.ok, true);
    assert.equal(store.settings.gameDataPath, "/old/game");
    assert.equal(store.settings.logFilePath, "/custom/Player.log");
    assert.deepEqual(
      {
        game: store.saveErrors.gameDataPath !== undefined,
        log: store.saveErrors.logFilePath !== undefined,
      },
      { game: true, log: false },
    );
  });

  it("a game-data save updates a derived Player.log path inside one patch", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        game_data_path: "/old/game",
        log_file_path: "/old/game/Player.log",
      }),
    );
    const result = await store.updateGameDataPath("/new/game");
    assert.equal(result.ok, true);
    assert.equal(tauri.calls.length, 1);
    assert.deepEqual(tauri.calls[0].patch, {
      game_data_path: "/new/game",
      log_file_path: "/new/game/Player.log",
    });
    assert.equal(store.settings.gameDataPath, "/new/game");
    assert.equal(store.settings.logFilePath, "/new/game/Player.log");
  });

  it("a baseline-equal blocked-skills reverse keeps the keyed failure error", async () => {
    const { tauri, store } = await setup(
      makeBackend({ auto_skillbook_blocked_skills: [] }),
    );
    tauri.setOnPatch((_call, index) => {
      if (index === 0) throw new Error("disk full");
    });
    const failed = await store.updateSettings({
      autoSkillbookBlockedSkills: ["Blocked"],
    });
    assert.equal(failed.ok, false);
    if (!failed.ok) {
      assert.equal(failed.superseded, false);
      if (!failed.superseded) assert.equal(failed.error, "disk full");
    }
    assert.notEqual(store.saveErrors.autoSkillbookBlockedSkills, undefined);

    // Programmatic failure revert re-issued the baseline-equal list.
    const reverted = await store.updateSettings({
      autoSkillbookBlockedSkills: [],
    });
    assert.equal(reverted.ok, true);
    assert.equal(tauri.calls.length, 1);
    assert.notEqual(store.saveErrors.autoSkillbookBlockedSkills, undefined);

    const retried = await store.updateSettings({
      autoSkillbookBlockedSkills: ["Blocked"],
    });
    assert.equal(retried.ok, true);
    assert.equal(tauri.calls.length, 2);
    assert.equal(store.saveErrors.autoSkillbookBlockedSkills, undefined);
  });

  it("game-data patch failure does not attribute error to a skipped log key", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        game_data_path: "/old/game",
        log_file_path: "/old/game/Player.log",
      }),
    );
    const logStarted = deferred();
    const releaseLog = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) {
        logStarted.resolve();
        await releaseLog.promise;
        return;
      }
      if (index === 1) throw new Error("disk full");
    });
    const log = store.updateLogFilePath("/custom/Player.log");
    await logStarted.promise;
    const game = store.updateGameDataPath("/new/game");
    releaseLog.resolve();
    const [logResult, gameResult] = await Promise.all([log, game]);

    assert.equal(logResult.ok, true);
    assert.equal(gameResult.ok, false);
    if (!gameResult.ok) {
      assert.equal(gameResult.superseded, false);
      if (!gameResult.superseded) assert.equal(gameResult.error, "disk full");
    }
    assert.equal(store.settings.gameDataPath, "/old/game");
    assert.equal(store.settings.logFilePath, "/custom/Player.log");
    assert.notEqual(store.saveErrors.gameDataPath, undefined);
    assert.equal(store.saveErrors.logFilePath, undefined);

    const retry = await store.updateGameDataPath("/new/game");
    assert.equal(retry.ok, true);
    assert.equal(store.saveErrors.gameDataPath, undefined);
    assert.equal(store.saveErrors.logFilePath, undefined);
  });

  it("game success after a stale rebase clears only attempted patch keys", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        game_data_path: "/old/game",
        log_file_path: "/old/game/Player.log",
      }),
    );
    const gameStarted = deferred();
    const releaseGame = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) throw new Error("disk full");
      if (index === 1) {
        gameStarted.resolve();
        await releaseGame.promise;
      }
    });
    const failedLog = await store.updateLogFilePath("/custom-bad/Player.log");
    assert.equal(failedLog.ok, false);
    assert.notEqual(store.saveErrors.logFilePath, undefined);

    const game = store.updateGameDataPath("/new/game");
    await gameStarted.promise;
    tauri.applyExternal({ log_file_path: "/custom/Player.log" });
    releaseGame.resolve();
    const gameResult = await game;

    assert.equal(gameResult.ok, true);
    assert.equal(tauri.calls.length, 3);
    assert.deepEqual(tauri.calls[2].patch, { game_data_path: "/new/game" });
    assert.equal(store.settings.gameDataPath, "/new/game");
    assert.equal(store.settings.logFilePath, "/custom/Player.log");
    assert.equal(store.saveErrors.gameDataPath, undefined);
    assert.notEqual(store.saveErrors.logFilePath, undefined);

    const retryLog = await store.updateLogFilePath("/other/Player.log");
    assert.equal(retryLog.ok, true);
    assert.equal(store.saveErrors.logFilePath, undefined);
  });

  it("a stale rebase updates a Player.log path that became derived in flight", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        game_data_path: "/old/game",
        log_file_path: "/custom/Player.log",
      }),
    );
    const logStarted = deferred();
    const releaseLog = deferred();
    const gameStarted = deferred();
    const releaseGame = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) {
        logStarted.resolve();
        await releaseLog.promise;
        return;
      }
      if (index === 1) {
        gameStarted.resolve();
        await releaseGame.promise;
      }
    });
    const log = store.updateLogFilePath("/old/game/Player.log");
    await logStarted.promise;
    const game = store.updateGameDataPath("/new/game");
    await gameStarted.promise;
    releaseLog.resolve();
    const logResult = await log;
    assert.equal(logResult.ok, true);
    assert.equal(tauri.current.log_file_path, "/old/game/Player.log");

    releaseGame.resolve();
    const gameResult = await game;
    assert.equal(gameResult.ok, true);
    assert.equal(tauri.calls.length, 3);
    assert.equal(tauri.calls[2].expectedRevision, 1);
    assert.deepEqual(tauri.calls[2].patch, {
      game_data_path: "/new/game",
      log_file_path: "/new/game/Player.log",
    });
    assert.equal(store.settings.gameDataPath, "/new/game");
    assert.equal(store.settings.logFilePath, "/new/game/Player.log");
    assert.equal(tauri.current.log_file_path, "/new/game/Player.log");
  });

  it("auto-purge toggle failure reverts only the attempted enabled field", async () => {
    const { tauri, store } = await setup(
      makeBackend({ auto_purge_enabled: false, auto_purge_days: 90 }),
    );
    const toggleStarted = deferred();
    const releaseToggle = deferred();
    const daysStarted = deferred();
    const releaseDays = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) {
        toggleStarted.resolve();
        await releaseToggle.promise;
        throw new Error("disk full");
      }
      if (index === 1) {
        daysStarted.resolve();
        await releaseDays.promise;
      }
    });
    const payload = autoPurgeToggleSettings(
      true,
      store.settings.autoPurgeDays,
      90,
    );
    assert.deepEqual(payload, { autoPurgeEnabled: true });
    const toggle = store.updateSettings(payload);
    await toggleStarted.promise;
    const days = store.updateSettings({ autoPurgeDays: 30 });
    await daysStarted.promise;
    releaseToggle.resolve();
    const toggleResult = await toggle;
    assert.equal(toggleResult.ok, false);
    if (!toggleResult.ok) {
      assert.equal(toggleResult.superseded, false);
      if (!toggleResult.superseded) {
        assert.equal(toggleResult.error, "disk full");
      }
    }
    assert.equal(store.settings.autoPurgeDays, 90);
    assert.notEqual(store.saveErrors.autoPurgeEnabled, undefined);

    const revert = revertAutoPurgeSettings(payload, store.settings);
    assert.deepEqual(revert, { autoPurgeEnabled: false });
    assert.equal("autoPurgeDays" in revert, false);

    releaseDays.resolve();
    const daysResult = await days;
    assert.equal(daysResult.ok, true);
    assert.equal(store.settings.autoPurgeDays, 30);
    assert.equal(store.saveErrors.autoPurgeDays, undefined);
    assert.notEqual(store.saveErrors.autoPurgeEnabled, undefined);

    const enabling = autoPurgeToggleSettings(true, 0, 45);
    assert.deepEqual(enabling, {
      autoPurgeEnabled: true,
      autoPurgeDays: 45,
    });
    assert.deepEqual(
      revertAutoPurgeSettings(enabling, {
        autoPurgeEnabled: false,
        autoPurgeDays: 30,
      }),
      { autoPurgeEnabled: false, autoPurgeDays: 30 },
    );
  });

  it("reconciles side effects on success and real failure, not supersession", async () => {
    const { store } = await setup(makeBackend());
    assert.equal(
      shouldReconcileSettingsSideEffects({
        ok: true,
        settings: store.settings,
      }),
      true,
    );
    assert.equal(
      shouldReconcileSettingsSideEffects({
        ok: false,
        superseded: false,
        error: "disk full",
      }),
      true,
    );
    assert.equal(
      shouldReconcileSettingsSideEffects({ ok: false, superseded: true }),
      false,
    );
  });

  it("keeps unsaved inputs on success and syncs them only after real failure", async () => {
    const { store } = await setup(makeBackend());
    assert.equal(
      shouldSyncSettingsInputsAfterSave({
        ok: true,
        settings: store.settings,
      }),
      false,
    );
    assert.equal(
      shouldSyncSettingsInputsAfterSave({
        ok: false,
        superseded: false,
        error: "disk full",
      }),
      true,
    );
    assert.equal(
      shouldSyncSettingsInputsAfterSave({ ok: false, superseded: true }),
      false,
    );
  });

  it("reports superseded when a newer gameDataPath write supersedes only the primary key", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        game_data_path: "/old/game",
        log_file_path: "/old/game/Player.log",
      }),
    );
    const newer = deferred<Promise<SettingsSaveResult>>();
    tauri.setOnPatch((_call, index) => {
      if (index === 0) {
        newer.resolve(store.updateGameDataPath("/newer/game"));
        tauri.applyExternal({});
      }
    });
    const first = await store.updateGameDataPath("/first/game");

    assert.equal(first.ok, false);
    if (!first.ok) assert.equal(first.superseded, true);
    const second = await await newer.promise;
    assert.equal(second.ok, true);
    assert.equal(tauri.calls.length, 2);
    assert.equal(tauri.calls[1].expectedRevision, 1);
    assert.deepEqual(tauri.calls[1].patch, {
      game_data_path: "/newer/game",
      log_file_path: "/newer/game/Player.log",
    });
    assert.equal(store.settings.gameDataPath, "/newer/game");
    assert.equal(store.settings.logFilePath, "/newer/game/Player.log");
  });

  it("reports superseded when a newer gameDataPath write starts during an accepted patch", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        game_data_path: "/old/game",
        log_file_path: "/old/game/Player.log",
      }),
    );
    const firstStarted = deferred();
    const releaseFirst = deferred();
    tauri.setOnPatch(async (_call, index) => {
      if (index === 0) {
        firstStarted.resolve();
        await releaseFirst.promise;
      }
    });
    const first = store.updateGameDataPath("/first/game");
    await firstStarted.promise;
    const second = store.updateGameDataPath("/newer/game");
    releaseFirst.resolve();
    const [firstResult, secondResult] = await Promise.all([first, second]);

    assert.equal(firstResult.ok, false);
    if (!firstResult.ok) assert.equal(firstResult.superseded, true);
    assert.equal(secondResult.ok, true);
    assert.equal(tauri.current.game_data_path, "/newer/game");
    assert.equal(tauri.current.log_file_path, "/newer/game/Player.log");
    assert.equal(store.settings.gameDataPath, "/newer/game");
    assert.equal(store.settings.logFilePath, "/newer/game/Player.log");
  });

  it("game-data derive commits both paths when a newer log write fails", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        game_data_path: "/old/game",
        log_file_path: "/old/game/Player.log",
      }),
    );
    tauri.setOnPatch((_call, index) => {
      if (index === 1) throw new Error("disk full");
    });
    const game = store.updateGameDataPath("/new/game");
    const log = store.updateLogFilePath("/custom/Player.log");
    const [gameResult, logResult] = await Promise.all([game, log]);

    assert.equal(gameResult.ok, true);
    assert.equal(logResult.ok, false);
    if (!logResult.ok) {
      assert.equal(logResult.superseded, false);
      if (!logResult.superseded) assert.equal(logResult.error, "disk full");
    }
    assert.deepEqual(tauri.calls[0].patch, {
      game_data_path: "/new/game",
      log_file_path: "/new/game/Player.log",
    });
    assert.equal(tauri.current.game_data_path, "/new/game");
    assert.equal(tauri.current.log_file_path, "/new/game/Player.log");
    assert.equal(store.settings.gameDataPath, "/new/game");
    assert.equal(store.settings.logFilePath, "/new/game/Player.log");
  });

  it("game-data derive commits both paths and a newer log write still overrides", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        game_data_path: "/old/game",
        log_file_path: "/old/game/Player.log",
      }),
    );
    const game = store.updateGameDataPath("/new/game");
    const log = store.updateLogFilePath("/custom/Player.log");
    const [gameResult, logResult] = await Promise.all([game, log]);

    assert.equal(gameResult.ok, true);
    assert.equal(logResult.ok, true);
    assert.deepEqual(tauri.calls[0].patch, {
      game_data_path: "/new/game",
      log_file_path: "/new/game/Player.log",
    });
    assert.deepEqual(tauri.calls[1].patch, {
      log_file_path: "/custom/Player.log",
    });
    assert.equal(store.settings.gameDataPath, "/new/game");
    assert.equal(store.settings.logFilePath, "/custom/Player.log");
  });

  it("game-data update leaves a custom Player.log path untouched", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        game_data_path: "/old/game",
        log_file_path: "/custom/Player.log",
      }),
    );
    const game = store.updateGameDataPath("/new/game");
    const log = store.updateLogFilePath("/other/Player.log");
    const [gameResult, logResult] = await Promise.all([game, log]);

    assert.equal(gameResult.ok, true);
    assert.equal(logResult.ok, true);
    assert.deepEqual(tauri.calls[0].patch, { game_data_path: "/new/game" });
    assert.deepEqual(tauri.calls[1].patch, {
      log_file_path: "/other/Player.log",
    });
    assert.equal(store.settings.gameDataPath, "/new/game");
    assert.equal(store.settings.logFilePath, "/other/Player.log");
  });

  it("a failed viewPrefs save clears failed desired state for retry", async () => {
    const { tauri, store } = await setup(
      makeBackend({
        view_preferences: { screen: { collapsed: false } },
      }),
    );
    tauri.setOnPatch((_call, index) => {
      if (index === 0) throw new Error("disk full");
    });
    const first = await store.updateViewPrefs("screen", { collapsed: true });
    assert.equal(first.ok, false);
    if (!first.ok) assert.equal(first.superseded, false);

    const second = await store.updateViewPrefs("screen", { collapsed: true });
    assert.equal(second.ok, true);
    assert.equal(tauri.current.view_preferences.screen.collapsed, true);
    assert.equal(store.settings.viewPreferences.screen.collapsed, true);
    assert.equal(store.saveErrors["viewPrefs:screen"], undefined);
  });
});
