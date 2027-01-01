/**
 * Pins for the SQLite-backed timer store: identity-keyed load/save/delete,
 * backend timestamp mapping (running endsAt, paused remaining), presetId
 * carry-over across loads and saves, localStorage write-through cache,
 * failed-invoke state preservation, and identity-change reloads.
 * Run: `node --test src/composables/timerStorePersistence.test.ts`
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
const scope = globalThis as unknown as Record<string, unknown>;
scope.document ??= {
  documentElement: { style: { setProperty() {}, zoom: "" } },
};

const { useTimerStore } = await import("../stores/timerStore.ts");
const { useSettingsStore } = await import("../stores/settingsStore.ts");

function cacheKeyFor(character = "Alice", server = "Dreva"): string {
  return `glogger-user-timers:${encodeURIComponent(character)}@${encodeURIComponent(server)}`;
}

interface StoppableStore {
  stopTicking: () => void;
}

interface BackendCall {
  cmd: string;
  args: Record<string, unknown>;
}

type BackendHandler = (args: Record<string, unknown>) => unknown;

function installBackend(handlers: Record<string, BackendHandler>) {
  const calls: BackendCall[] = [];
  const invoke = async (cmd: string, args?: Record<string, unknown>) => {
    const handler = handlers[cmd];
    if (!handler) throw new Error(`unexpected command: ${cmd}`);
    const resolved = args ?? {};
    calls.push({ cmd, args: resolved });
    return handler(resolved);
  };
  const scope = globalThis as unknown as Record<string, unknown>;
  const existingWindow =
    (scope.window as Record<string, unknown> | undefined) ?? {};
  scope.window = {
    ...existingWindow,
    __TAURI_INTERNALS__: { invoke },
  };
  return { calls };
}

function parseLocalForTest(value: string): number {
  const [datePart, timePart] = value.split(" ");
  const [year, month, day] = datePart.split("-").map(Number);
  const [hour, minute, second] = timePart.split(":").map(Number);
  return new Date(year, month - 1, day, hour, minute, second).getTime();
}

function cachedTimers(character = "Alice", server = "Dreva"): unknown[] {
  const raw = storage.get(cacheKeyFor(character, server));
  return raw ? JSON.parse(raw) : [];
}

const stores: StoppableStore[] = [];

function remember<T extends StoppableStore>(store: T): T {
  stores.push(store);
  return store;
}

async function flush(): Promise<void> {
  for (let i = 0; i < 10; i++) await Promise.resolve();
  await nextTick();
  for (let i = 0; i < 10; i++) await Promise.resolve();
  await nextTick();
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

function settingsWith(
  character: string | null,
  server: string | null = "Dreva",
) {
  setActivePinia(createPinia());
  const settings = useSettingsStore();
  settings.installFromBackend(
    makeBackend({
      active_character_name: character,
      active_server_name: server,
    }),
  );
  return settings;
}

function backendRow(
  overrides: Record<string, unknown> = {},
): Record<string, unknown> {
  return {
    id: 1,
    character_name: "Alice",
    server_name: "Dreva",
    label: "Timer",
    duration_seconds: 60,
    started_at: "2026-12-30 10:00:00",
    paused_at: null,
    area_key: null,
    source: "manual",
    ...overrides,
  };
}

afterEach(() => {
  for (const store of stores.splice(0)) store.stopTicking();
  storage.clear();
});

describe("timerStore SQLite persistence", () => {
  it("loads identity-keyed rows, maps running/paused timestamps, carries presetId, and writes the cache", async () => {
    storage.set(
      cacheKeyFor(),
      JSON.stringify([
        {
          id: "1",
          label: "Old cached",
          durationSecs: 60,
          endsAt: 1,
          pausedRemaining: null,
          presetId: "pudding",
        },
      ]),
    );
    const runningStart = "2026-12-30 10:00:00";
    const backend = installBackend({
      get_user_timers: () => [
        backendRow({
          id: 1,
          label: "Running",
          duration_seconds: 60,
          started_at: runningStart,
          paused_at: null,
        }),
        backendRow({
          id: 2,
          label: "Paused",
          duration_seconds: 60,
          started_at: "2026-12-30 10:00:00",
          paused_at: "2026-12-30 10:00:20",
        }),
      ],
    });
    settingsWith("Alice");
    const store = remember(useTimerStore());
    await flush();

    assert.equal(backend.calls.length, 1);
    assert.equal(backend.calls[0].cmd, "get_user_timers");
    assert.deepEqual(backend.calls[0].args, {
      characterName: "Alice",
      serverName: "Dreva",
    });
    assert.equal(store.timers.length, 2);
    const running = store.timers.find((t) => t.id === "1");
    const paused = store.timers.find((t) => t.id === "2");
    if (!running || !paused) throw new Error("missing mapped timers");
    assert.equal(running.label, "Running");
    assert.equal(running.durationSecs, 60);
    assert.equal(running.endsAt, parseLocalForTest(runningStart) + 60 * 1000);
    assert.equal(running.pausedRemaining, null);
    assert.equal(running.presetId, "pudding", "presetId carries over by id");
    assert.equal(paused.endsAt, null);
    assert.equal(paused.pausedRemaining, 40, "remaining = duration - elapsed");
    assert.equal(paused.presetId, undefined);
    assert.deepEqual(cachedTimers(), store.timers);
  });

  it("persists add/pause/resume/restart/remove via IPC and adopts returned rows", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    const backend = installBackend({
      get_user_timers: () => [],
      save_user_timer: (args) => {
        const input = args.timer as Record<string, unknown>;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
      delete_user_timer: (args) => {
        rows.delete(args.id as number);
        return null;
      },
    });
    settingsWith("Alice");
    const store = remember(useTimerStore());
    await flush();
    backend.calls.length = 0;

    store.addTimer("Break", 60, "pudding");
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].presetId, "pudding");
    await flush();

    assert.equal(backend.calls.length, 1);
    assert.equal(backend.calls[0].cmd, "save_user_timer");
    const addArgs = backend.calls[0].args;
    assert.equal(addArgs.characterName, "Alice");
    assert.equal(addArgs.serverName, "Dreva");
    const addInput = addArgs.timer as Record<string, unknown>;
    assert.equal(addInput.id, null);
    assert.equal(addInput.label, "Break");
    assert.equal(addInput.duration_seconds, 60);
    assert.match(
      String(addInput.started_at),
      /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/,
    );
    assert.equal(addInput.paused_at, null);
    assert.equal(addInput.area_key, null);
    assert.equal(addInput.source, "manual");
    assert.equal("presetId" in addInput, false, "presetId stays local-only");
    assert.equal(store.timers[0].id, "1");
    assert.equal(store.timers[0].presetId, "pudding");

    const beforePause = store.timers[0];
    if (beforePause.endsAt == null) throw new Error("timer should be running");
    const realDateNow = Date.now;
    const fixedNow = realDateNow();
    Date.now = () => fixedNow;
    let expectedRemaining = 0;
    try {
      expectedRemaining = Math.max(
        0,
        Math.ceil((beforePause.endsAt - fixedNow) / 1000),
      );
      store.pauseTimer("1");
      assert.equal(store.timers[0].endsAt, null);
      assert.equal(store.timers[0].pausedRemaining, expectedRemaining);
      await flush();
      const pauseInput = backend.calls.at(-1)?.args.timer as Record<
        string,
        unknown
      >;
      assert.equal(pauseInput.paused_at != null, true);
      const elapsedSecs = Math.round(
        (parseLocalForTest(String(pauseInput.paused_at)) -
          parseLocalForTest(String(pauseInput.started_at))) /
          1000,
      );
      assert.equal(60 - elapsedSecs, expectedRemaining);
      assert.equal(store.timers[0].pausedRemaining, expectedRemaining);
      assert.equal(store.timers[0].presetId, "pudding");
    } finally {
      Date.now = realDateNow;
    }

    store.resumeTimer("1");
    assert.ok(store.timers[0].endsAt != null);
    assert.equal(store.timers[0].pausedRemaining, null);
    await flush();
    const resumeInput = backend.calls.at(-1)?.args.timer as Record<
      string,
      unknown
    >;
    assert.equal(resumeInput.paused_at, null);
    assert.equal(store.timers[0].presetId, "pudding");

    store.restartTimer("1");
    await flush();
    const restartInput = backend.calls.at(-1)?.args.timer as Record<
      string,
      unknown
    >;
    assert.equal(restartInput.paused_at, null);
    assert.ok(store.timers[0].endsAt != null);

    store.removeTimer("1");
    assert.equal(store.timers.length, 0);
    await flush();
    assert.equal(backend.calls.at(-1)?.cmd, "delete_user_timer");
    assert.deepEqual(backend.calls.at(-1)?.args, {
      characterName: "Alice",
      serverName: "Dreva",
      id: 1,
    });
    assert.deepEqual(cachedTimers(), []);
  });

  it("keeps last-known state on failed load/save and restores a timer on failed remove", async () => {
    storage.set(
      cacheKeyFor(),
      JSON.stringify([
        {
          id: "9",
          label: "Cached",
          durationSecs: 30,
          endsAt: null,
          pausedRemaining: 12,
        },
      ]),
    );
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      installBackend({
        get_user_timers: () => {
          throw new Error("db down");
        },
      });
      settingsWith("Alice");
      const store = remember(useTimerStore());
      await flush();
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "9");
      assert.equal(warnings.length, 1);
      assert.match(String(warnings[0][0]), /Failed to load user timers/);
      assert.match(store.error ?? "", /db down/);

      installBackend({
        save_user_timer: () => {
          throw new Error("write failed");
        },
      });
      store.addTimer("Offline", 30);
      await flush();
      assert.equal(store.timers.length, 2);
      assert.equal(cachedTimers().length, 2);
      assert.equal(warnings.length, 2);
      assert.match(String(warnings[1][0]), /Failed to save user timer/);
      assert.match(store.error ?? "", /write failed/);

      installBackend({
        delete_user_timer: () => {
          throw new Error("delete failed");
        },
      });
      store.removeTimer("9");
      assert.equal(store.timers.length, 1);
      await flush();
      assert.equal(store.timers.length, 2);
      assert.equal(store.timers[0].id, "9");
      assert.equal(cachedTimers().length, 2);
      assert.equal(warnings.length, 3);
      assert.match(String(warnings[2][0]), /Failed to delete user timer/);
      assert.match(store.error ?? "", /delete failed/);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("skips backend calls without a full identity and loads that identity's cache when it appears", async () => {
    storage.set(
      cacheKeyFor("Bob", "Dreva"),
      JSON.stringify([
        {
          id: "3",
          label: "Bob cached",
          durationSecs: 30,
          endsAt: null,
          pausedRemaining: 30,
        },
      ]),
    );
    const loadGate = Promise.withResolvers<never[]>();
    const backend = installBackend({
      get_user_timers: () => loadGate.promise,
    });
    const settings = settingsWith(null, null);
    const store = remember(useTimerStore());
    await flush();
    assert.equal(backend.calls.length, 0);
    assert.deepEqual(store.timers, []);

    settings.installFromBackend(
      makeBackend({
        revision: 1,
        active_character_name: "Bob",
        active_server_name: null,
      }),
    );
    await flush();
    assert.equal(backend.calls.length, 0, "serverless identity skips IPC");

    settings.installFromBackend(
      makeBackend({
        revision: 2,
        active_character_name: "Bob",
        active_server_name: "Dreva",
      }),
    );
    // Cache swap happens synchronously before the backend response.
    await nextTick();
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].label, "Bob cached");
    loadGate.resolve([]);
    await flush();
    assert.equal(backend.calls.length, 1);
    assert.deepEqual(backend.calls[0].args, {
      characterName: "Bob",
      serverName: "Dreva",
    });
    assert.deepEqual(store.timers, []);
    assert.deepEqual(cachedTimers("Bob", "Dreva"), []);
  });

  it("isolates identities on switch: no cross-character timers, actions, or delete", async () => {
    storage.set(
      cacheKeyFor("Alice", "Dreva"),
      JSON.stringify([
        {
          id: "1",
          label: "Alice timer",
          durationSecs: 60,
          endsAt: null,
          pausedRemaining: 30,
        },
      ]),
    );
    storage.set(
      cacheKeyFor("Bob", "Dreva"),
      JSON.stringify([
        {
          id: "2",
          label: "Bob timer",
          durationSecs: 45,
          endsAt: null,
          pausedRemaining: 20,
        },
      ]),
    );
    const backend = installBackend({
      get_user_timers: (args) => {
        if (args.characterName === "Bob") throw new Error("bob offline");
        return [
          backendRow({
            id: 1,
            label: "Alice timer",
            duration_seconds: 60,
            started_at: "2026-12-30 10:00:00",
            paused_at: "2026-12-30 10:00:30",
          }),
        ];
      },
      delete_user_timer: () => null,
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      const settings = settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      assert.equal(store.timers[0].id, "1");

      settings.installFromBackend(
        makeBackend({
          revision: 1,
          active_character_name: "Bob",
          active_server_name: "Dreva",
        }),
      );
      await nextTick();
      // Alice's timers vanish immediately; Bob's cache is shown while load fails.
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "2");
      assert.equal(store.timers[0].label, "Bob timer");
      await flush();
      assert.match(store.error ?? "", /bob offline/);
      assert.equal(warnings.length, 1);
      assert.match(String(warnings[0][0]), /Failed to load user timers/);

      store.removeTimer("1");
      store.pauseTimer("1");
      store.restartTimer("1");
      await flush();
      assert.equal(
        backend.calls.filter((c) => c.cmd === "delete_user_timer").length,
        0,
        "stale Alice timer cannot be deleted under Bob",
      );
      assert.equal(
        backend.calls.filter((c) => c.cmd === "save_user_timer").length,
        0,
        "stale Alice timer cannot be mutated under Bob",
      );
      assert.deepEqual(
        store.timers.map((t) => t.id),
        ["2"],
      );
    } finally {
      console.warn = originalWarn;
    }
  });

  it("serializes inserts and adopts the numeric id on retry after a failed insert", async () => {
    let nextId = 1;
    let failSaves = 0;
    const rows = new Map<number, Record<string, unknown>>();
    const saveCalls: Record<string, unknown>[] = [];
    const backend = installBackend({
      get_user_timers: () => [],
      save_user_timer: (args) => {
        const input = args.timer as Record<string, unknown>;
        saveCalls.push({ ...input });
        if (failSaves > 0) {
          failSaves--;
          throw new Error("write failed");
        }
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
      delete_user_timer: () => null,
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice");
      const store = remember(useTimerStore());
      await flush();
      backend.calls.length = 0;

      failSaves = 1;
      store.addTimer("Retry", 60);
      await flush();
      assert.equal(store.timers.length, 1);
      assert.equal(saveCalls.length, 1);
      assert.equal(saveCalls[0].id, null);
      assert.equal(rows.size, 0);
      const tempId = store.timers[0].id;
      assert.match(tempId, /[a-z]/);

      // Retry through restart: must send id:null once, adopt the row id, and
      // leave exactly one persisted row.
      store.restartTimer(tempId);
      await flush();
      assert.equal(store.timers[0].id, "1");
      assert.equal(rows.size, 1);
      const afterRetry = saveCalls.at(-1) as Record<string, unknown>;
      assert.equal(afterRetry.id, null);
      assert.equal(warnings.length, 1, "only the first insert failed");
      assert.match(String(warnings[0][0]), /Failed to save user timer/);

      // Two quick actions serialize: insert first, then update with id 1.
      store.addTimer("Quick", 60);
      await nextTick();
      const quickId = store.timers[1].id;
      store.pauseTimer(quickId);
      await flush();
      const quickCalls = saveCalls.slice(-2);
      assert.equal(quickCalls[0].id, null);
      assert.equal(quickCalls[0].paused_at, null);
      assert.equal(quickCalls[1].id, 2);
      assert.notEqual(quickCalls[1].paused_at, null);
      assert.equal(store.timers[1].id, "2");
      assert.equal(rows.size, 2);
      assert.equal(rows.get(2)?.paused_at, quickCalls[1].paused_at);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("adopts inserted id across an identity roundtrip without orphan delete", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    const saveGate = Promise.withResolvers<void>();
    const deleteCalls: Record<string, unknown>[] = [];
    const savedInputs: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: (args) =>
        [...rows.values()].filter(
          (row) =>
            row.character_name === args.characterName &&
            row.server_name === args.serverName,
        ),
      save_user_timer: async (args) => {
        const input = args.timer as Record<string, unknown>;
        savedInputs.push({ ...input });
        if (savedInputs.length === 1) await saveGate.promise;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
      delete_user_timer: (args) => {
        deleteCalls.push(args);
        rows.delete(args.id as number);
        return null;
      },
    });
    const settings = settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    store.addTimer("Roundtrip", 60, "pudding");
    await flush();
    assert.equal(savedInputs.length, 1);

    settings.installFromBackend(
      makeBackend({
        revision: 1,
        active_character_name: "Bob",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    settings.installFromBackend(
      makeBackend({
        revision: 2,
        active_character_name: "Alice",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].presetId, "pudding");

    saveGate.resolve();
    await flush();
    assert.equal(deleteCalls.length, 0, "no orphan delete after roundtrip");
    assert.equal(rows.size, 1);
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].id, "1");
    assert.equal(store.timers[0].presetId, "pudding");
    const aliceCache = cachedTimers("Alice", "Dreva") as Array<{
      id: string;
      presetId?: string;
    }>;
    assert.equal(aliceCache.length, 1);
    assert.equal(aliceCache[0].id, "1");
    assert.equal(aliceCache[0].presetId, "pudding");

    store.pauseTimer("1");
    await flush();
    assert.equal(savedInputs.length, 2);
    assert.equal(savedInputs[1].id, 1, "follow-up updates the inserted row");
    assert.equal(rows.size, 1);
  });

  it("does not reload away a failed optimistic save raced against a load", async () => {
    const loadGate = Promise.withResolvers<never[]>();
    const saveGate = Promise.withResolvers<Record<string, unknown>>();
    let loadCalls = 0;
    installBackend({
      get_user_timers: () => {
        loadCalls++;
        return loadCalls === 1 ? loadGate.promise : [];
      },
      save_user_timer: () => saveGate.promise,
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Optimistic", 60);
      await flush();
      loadGate.resolve([]);
      await flush();
      saveGate.reject(new Error("save down"));
      await flush();

      assert.equal(loadCalls, 1, "failed save suppresses deferred reload");
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].label, "Optimistic");
      assert.match(store.error ?? "", /save down/);
      assert.equal(warnings.length, 1);
      assert.equal(cachedTimers().length, 1);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("cleans up an inserted row when a temp-id timer is removed in flight", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    const saveGate = Promise.withResolvers<void>();
    const deleteCalls: Record<string, unknown>[] = [];
    const savedInputs: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: () => [...rows.values()],
      save_user_timer: async (args) => {
        const input = args.timer as Record<string, unknown>;
        savedInputs.push({ ...input });
        await saveGate.promise;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
      delete_user_timer: (args) => {
        deleteCalls.push(args);
        rows.delete(args.id as number);
        return null;
      },
    });
    settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    store.addTimer("Gone", 60);
    await flush();
    const tempId = store.timers[0].id;
    store.pauseTimer(tempId);
    store.removeTimer(tempId);
    assert.equal(store.timers.length, 0);
    await flush();
    assert.equal(deleteCalls.length, 0, "no row exists until insert resolves");

    saveGate.resolve();
    await flush();
    assert.equal(savedInputs.length, 1, "queued pause aborts after remove");
    assert.equal(deleteCalls.length, 1, "inserted row cleaned up in queue");
    assert.deepEqual(deleteCalls[0], {
      characterName: "Alice",
      serverName: "Dreva",
      id: 1,
    });
    assert.equal(rows.size, 0);
    assert.equal(store.timers.length, 0);
    assert.deepEqual(cachedTimers(), []);
  });

  it("restores a failed delete into the owning cache after switching away", async () => {
    const deleteGate = Promise.withResolvers<never>();
    const deleteCalls: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: (args) =>
        args.characterName === "Alice"
          ? [
              backendRow({
                id: 1,
                label: "Keep me",
                duration_seconds: 60,
                started_at: "2026-12-30 10:00:00",
                paused_at: "2026-12-30 10:00:30",
              }),
            ]
          : [],
      delete_user_timer: (args) => {
        deleteCalls.push(args);
        return deleteGate.promise;
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      const settings = settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      assert.equal(store.timers.length, 1);

      store.removeTimer("1");
      await flush();
      assert.equal(deleteCalls.length, 1);
      settings.installFromBackend(
        makeBackend({
          revision: 1,
          active_character_name: "Bob",
          active_server_name: "Dreva",
        }),
      );
      await flush();
      deleteGate.reject(new Error("delete offline"));
      await flush();

      assert.equal(store.timers.length, 0, "Bob's list stays clean");
      const aliceCache = cachedTimers("Alice", "Dreva") as Array<{
        id: string;
      }>;
      assert.equal(aliceCache.length, 1);
      assert.equal(aliceCache[0].id, "1");
      assert.equal(warnings.length, 1);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("discards a stale get_user_timers response after identity switch", async () => {
    const aliceGate = Promise.withResolvers<Record<string, unknown>[]>();
    let aliceCalls = 0;
    installBackend({
      get_user_timers: (args) => {
        if (args.characterName === "Alice") {
          aliceCalls++;
          return aliceGate.promise;
        }
        return [
          backendRow({
            id: 7,
            label: "Bob timer",
            character_name: "Bob",
            duration_seconds: 45,
            started_at: "2026-12-30 10:00:00",
            paused_at: "2026-12-30 10:00:10",
          }),
        ];
      },
    });
    const settings = settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();
    assert.equal(aliceCalls, 1);

    settings.installFromBackend(
      makeBackend({
        revision: 1,
        active_character_name: "Bob",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].id, "7");

    aliceGate.resolve([
      backendRow({
        id: 1,
        label: "Alice timer",
        character_name: "Alice",
        duration_seconds: 60,
        started_at: "2026-12-30 10:00:00",
        paused_at: null,
      }),
    ]);
    await flush();
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].id, "7");
    assert.equal(store.timers[0].label, "Bob timer");
    assert.equal(store.error, null);
  });

  it("ignores a stale get_user_timers rejection after identity switch", async () => {
    const aliceGate = Promise.withResolvers<Record<string, unknown>[]>();
    installBackend({
      get_user_timers: (args) => {
        if (args.characterName === "Alice") return aliceGate.promise;
        return [
          backendRow({
            id: 8,
            label: "Bob timer",
            character_name: "Bob",
            duration_seconds: 45,
            started_at: "2026-12-30 10:00:00",
            paused_at: null,
          }),
        ];
      },
    });
    const settings = settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();
    settings.installFromBackend(
      makeBackend({
        revision: 1,
        active_character_name: "Bob",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    assert.equal(store.timers.length, 1);

    aliceGate.reject(new Error("alice offline"));
    await flush();
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].id, "8");
    assert.equal(store.error, null);
  });

  it("keeps optimistic timers and error when failed saves precede a raced load", async () => {
    const loadGate = Promise.withResolvers<never[]>();
    let loadCalls = 0;
    let saveCalls = 0;
    installBackend({
      get_user_timers: () => {
        loadCalls++;
        return loadGate.promise;
      },
      save_user_timer: () => {
        saveCalls++;
        if (saveCalls === 1) throw new Error("first save failed");
        return backendRow({
          id: 2,
          label: "Second",
          duration_seconds: 60,
          started_at: "2026-12-30 10:00:00",
          paused_at: null,
        });
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("First", 60);
      await flush();
      store.addTimer("Second", 60);
      await flush();

      loadGate.resolve([]);
      await flush();
      assert.equal(loadCalls, 1, "failed batch suppresses recursive reload");
      assert.equal(store.timers.length, 2);
      assert.deepEqual(
        store.timers.map((t) => t.label),
        ["First", "Second"],
      );
      assert.match(store.error ?? "", /first save failed/);
      assert.equal(warnings.length, 1);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("keeps newer optimistic state when a queued insert resolves after a pause", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    const firstGate = Promise.withResolvers<void>();
    const savedInputs: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: () => [],
      save_user_timer: async (args) => {
        const input = args.timer as Record<string, unknown>;
        savedInputs.push({ ...input });
        if (savedInputs.length === 1) await firstGate.promise;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
    });
    settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    store.addTimer("Slow", 60);
    await flush();
    store.addTimer("Fast", 60);
    await flush();
    const fastId = store.timers[1].id;
    assert.match(fastId, /[a-z]/);
    store.pauseTimer(fastId);
    await flush();
    assert.equal(savedInputs.length, 1);
    assert.notEqual(store.timers[1].pausedRemaining, null);

    firstGate.resolve();
    await flush();
    assert.equal(savedInputs.length, 3);
    assert.equal(savedInputs[1].id, null);
    assert.equal(savedInputs[1].paused_at, null);
    assert.equal(savedInputs[2].id, 2);
    assert.notEqual(savedInputs[2].paused_at, null);
    assert.equal(store.timers[1].id, "2");
    assert.notEqual(store.timers[1].pausedRemaining, null);
    assert.equal(store.timers[1].endsAt, null);
    assert.equal(rows.size, 2);
    assert.equal(rows.get(2)?.paused_at, savedInputs[2].paused_at);
  });

  it("adopts inserted id into owning cache while another identity is active", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    const saveGate = Promise.withResolvers<void>();
    const savedInputs: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: (args) =>
        [...rows.values()].filter(
          (row) =>
            row.character_name === args.characterName &&
            row.server_name === args.serverName,
        ),
      save_user_timer: async (args) => {
        const input = args.timer as Record<string, unknown>;
        savedInputs.push({ ...input });
        if (savedInputs.length === 1) await saveGate.promise;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
    });
    const settings = settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    store.addTimer("Alice away", 60, "pudding");
    await flush();
    settings.installFromBackend(
      makeBackend({
        revision: 1,
        active_character_name: "Bob",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    saveGate.resolve();
    await flush();

    assert.deepEqual(store.timers, [], "Bob stays clean");
    const aliceCache = cachedTimers("Alice", "Dreva") as Array<{
      id: string;
      presetId?: string;
    }>;
    assert.equal(aliceCache.length, 1);
    assert.equal(aliceCache[0].id, "1");
    assert.equal(aliceCache[0].presetId, "pudding");

    settings.installFromBackend(
      makeBackend({
        revision: 2,
        active_character_name: "Alice",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].id, "1");
    assert.equal(store.timers[0].presetId, "pudding");
    store.pauseTimer("1");
    await flush();
    assert.equal(savedInputs.at(-1)?.id, 1, "pause updates adopted row");
    assert.equal(rows.size, 1);
  });

  it("restores an in-flight removed timer when cleanup delete fails", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    const saveGate = Promise.withResolvers<void>();
    const savedInputs: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: () => [...rows.values()],
      save_user_timer: async (args) => {
        const input = args.timer as Record<string, unknown>;
        savedInputs.push({ ...input });
        if (savedInputs.length === 1) await saveGate.promise;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
      delete_user_timer: () => {
        throw new Error("cleanup failed");
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Removed", 60, "pudding");
      await flush();
      const tempId = store.timers[0].id;
      store.removeTimer(tempId);
      await flush();
      saveGate.resolve();
      await flush();

      assert.equal(rows.size, 1, "row remains after failed cleanup delete");
      assert.equal(store.timers.length, 1, "timer restored");
      assert.equal(store.timers[0].id, "1");
      assert.equal(store.timers[0].presetId, "pudding");
      assert.match(store.error ?? "", /cleanup failed/);
      assert.match(String(warnings[0][0]), /Failed to clean up user timer/);
      const aliceCache = cachedTimers("Alice", "Dreva") as Array<{
        id: string;
      }>;
      assert.equal(aliceCache.length, 1);
      assert.equal(aliceCache[0].id, "1");

      await store.loadUserTimers();
      await flush();
      assert.equal(store.error, null, "cleanup failure token cleared");
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "1");

      store.pauseTimer("1");
      await flush();
      assert.equal(savedInputs.at(-1)?.id, 1, "follow-up updates the row");
      assert.equal(rows.size, 1);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("restores the latest removed snapshot with its adopted id after cleanup failure across an identity roundtrip", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    const saveGate = Promise.withResolvers<void>();
    const savedInputs: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: (args) =>
        args.characterName === "Alice" ? [...rows.values()] : [],
      save_user_timer: async (args) => {
        const input = args.timer as Record<string, unknown>;
        savedInputs.push({ ...input });
        if (savedInputs.length === 1) await saveGate.promise;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
      delete_user_timer: () => {
        throw new Error("cleanup failed");
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      const settings = settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Snapshot", 60, "pudding");
      await flush();
      const tempId = store.timers[0].id;

      // Identity roundtrip reloads timers.value from cache as fresh objects
      // while the temp-id insert is still in flight.
      settings.installFromBackend(
        makeBackend({
          revision: 1,
          active_character_name: "Bob",
          active_server_name: "Dreva",
        }),
      );
      await flush();
      settings.installFromBackend(
        makeBackend({
          revision: 2,
          active_character_name: "Alice",
          active_server_name: "Dreva",
        }),
      );
      await flush();
      assert.equal(store.timers.length, 1);

      // Newer mutation on the round-tripped timer, then remove it: the
      // removedTimerSnapshots entry is the latest paused state while the
      // in-flight add task still holds the older rawTarget object.
      store.pauseTimer(tempId);
      store.removeTimer(tempId);
      assert.equal(store.timers.length, 0);

      saveGate.resolve();
      await flush();

      assert.equal(rows.size, 1);
      assert.equal(
        store.timers.length,
        1,
        "removed timer restored after cleanup failure",
      );
      assert.equal(store.timers[0].id, "1");
      assert.equal(store.timers[0].label, "Snapshot");
      assert.equal(store.timers[0].presetId, "pudding");
      assert.notEqual(
        store.timers[0].pausedRemaining,
        null,
        "latest paused snapshot restored",
      );
      assert.equal(store.timers[0].endsAt, null);
      assert.match(String(warnings[0][0]), /Failed to clean up user timer/);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("clears the failed token when restore cache write throws so next load reconciles", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    const saveGate = Promise.withResolvers<void>();
    const savedInputs: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: () => [...rows.values()],
      save_user_timer: async (args) => {
        const input = args.timer as Record<string, unknown>;
        savedInputs.push({ ...input });
        if (savedInputs.length === 1) await saveGate.promise;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
      delete_user_timer: () => {
        throw new Error("cleanup failed");
      },
    });
    const warnings: unknown[][] = [];
    const restoreWarningFailed: Array<string | undefined> = [];
    const originalWarn = console.warn;
    const failedKey = `${cacheKeyFor()}:failed`;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
      if (/Failed to restore user timer/.test(String(args[0]))) {
        restoreWarningFailed.push(storage.get(failedKey));
      }
    };
    const originalSetItem = localStorage.setItem;
    let failCacheWrite = false;
    localStorage.setItem = (key: string, value: string) => {
      if (failCacheWrite && key === cacheKeyFor()) {
        failCacheWrite = false;
        throw new Error("quota restore");
      }
      originalSetItem(key, value);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Restore", 60, "pudding");
      await flush();
      const tempId = store.timers[0].id;
      store.removeTimer(tempId);
      await flush();

      failCacheWrite = true;
      saveGate.resolve();
      await flush();

      const failedRaw = storage.get(`${cacheKeyFor()}:failed`);
      assert.equal(
        failedRaw === undefined || failedRaw === "[]",
        true,
        "restore cache-write failure clears the failed token",
      );
      assert.ok(
        warnings.some((w) => /Failed to restore user timer/.test(String(w[0]))),
        "restore failure is logged",
      );
      assert.ok(
        restoreWarningFailed.length >= 1,
        "restore cache-write failure reached the warning",
      );
      for (const raw of restoreWarningFailed) {
        assert.equal(
          raw === undefined || raw === "[]",
          true,
          "failed token cleared before the restore-failure warning",
        );
      }

      localStorage.setItem = originalSetItem;
      await store.loadUserTimers();
      await flush();
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "1");
      assert.equal(store.timers[0].label, "Restore");
      assert.equal(store.error, null);
    } finally {
      localStorage.setItem = originalSetItem;
      console.warn = originalWarn;
    }
  });

  it("clears failed token when failed-delete restore cache write throws so next load reconciles", async () => {
    const rows = new Map<number, Record<string, unknown>>();
    rows.set(
      1,
      backendRow({
        id: 1,
        label: "Durable",
        duration_seconds: 60,
        started_at: "2026-12-30 10:00:00",
        paused_at: null,
      }),
    );
    const deleteGate = Promise.withResolvers<never>();
    installBackend({
      get_user_timers: () => [...rows.values()],
      delete_user_timer: () => deleteGate.promise,
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    const originalSetItem = localStorage.setItem;
    let failCacheWrite = false;
    localStorage.setItem = (key: string, value: string) => {
      if (failCacheWrite && key === cacheKeyFor()) {
        failCacheWrite = false;
        throw new Error("quota restore");
      }
      originalSetItem(key, value);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      assert.equal(store.timers.length, 1);

      store.removeTimer("1");
      await flush();
      assert.equal(store.timers.length, 0);
      failCacheWrite = true;
      deleteGate.reject(new Error("delete offline"));
      await flush();

      const failedRaw = storage.get(`${cacheKeyFor()}:failed`);
      assert.equal(
        failedRaw === undefined || failedRaw === "[]",
        true,
        "restore cache-write failure clears the failed token",
      );
      assert.ok(
        warnings.some((w) =>
          /Failed to restore user timer after delete failure/.test(
            String(w[0]),
          ),
        ),
        "restore failure is logged",
      );
      assert.match(store.error ?? "", /delete offline/);

      localStorage.setItem = originalSetItem;
      await store.loadUserTimers();
      await flush();
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "1");
      assert.equal(store.timers[0].label, "Durable");
      assert.equal(store.error, null);
    } finally {
      localStorage.setItem = originalSetItem;
      console.warn = originalWarn;
    }
  });

  it("retries a lost save_user_timer response with the same client_id and adopts the existing row", async () => {
    let nextId = 1;
    const rowsByClient = new Map<string, Record<string, unknown>>();
    const saveCalls: Record<string, unknown>[] = [];
    let rejectFirst = true;
    installBackend({
      get_user_timers: () => [...rowsByClient.values()],
      save_user_timer: (args) => {
        const input = args.timer as Record<string, unknown>;
        saveCalls.push({ ...input });
        const clientId = String(input.client_id ?? "");
        assert.notEqual(clientId, "", "insert must carry a stable client_id");
        let row = rowsByClient.get(clientId);
        if (!row) {
          const id = (input.id as number | null) ?? nextId++;
          row = backendRow({
            id,
            label: input.label,
            duration_seconds: input.duration_seconds,
            started_at: input.started_at,
            paused_at: input.paused_at ?? null,
            area_key: input.area_key ?? null,
            source: input.source ?? "manual",
            character_name: args.characterName,
            server_name: args.serverName,
            client_id: clientId,
          });
          rowsByClient.set(clientId, row);
        }
        if (rejectFirst) {
          rejectFirst = false;
          throw new Error("IPC response lost after commit");
        }
        return row;
      },
      delete_user_timer: () => null,
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Lost", 60, "pudding");
      await flush();

      assert.equal(saveCalls.length, 1);
      assert.equal(
        rowsByClient.size,
        1,
        "row committed before the IPC response was lost",
      );
      const tempId = store.timers[0].id;
      assert.match(tempId, /[a-z]/);
      assert.match(store.error ?? "", /IPC response lost/);

      store.restartTimer(tempId);
      await flush();

      assert.equal(saveCalls.length, 2);
      assert.equal(
        saveCalls[1].client_id,
        saveCalls[0].client_id,
        "retry sends the same client_id",
      );
      assert.equal(rowsByClient.size, 1, "retry must not duplicate the row");
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "1");
      assert.equal(store.timers[0].presetId, "pudding");

      await store.loadUserTimers();
      await flush();
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "1");
      assert.equal(store.error, null);
      assert.equal(warnings.length, 1);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("marks pendingDeletes during cleanup delete and clears it on restore", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    const saveGate = Promise.withResolvers<void>();
    const deleteGate = Promise.withResolvers<null>();
    const savedInputs: Record<string, unknown>[] = [];
    const deleteCalls: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: () => [...rows.values()],
      save_user_timer: async (args) => {
        const input = args.timer as Record<string, unknown>;
        savedInputs.push({ ...input });
        if (savedInputs.length === 1) await saveGate.promise;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
      delete_user_timer: (args) => {
        deleteCalls.push(args);
        return deleteGate.promise;
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Cleanup", 60, "pudding");
      await flush();
      const tempId = store.timers[0].id;
      store.removeTimer(tempId);
      await flush();

      saveGate.resolve();
      await flush();
      assert.equal(deleteCalls.length, 1, "cleanup delete is in flight");
      const pendingDuring = JSON.parse(
        storage.get(`${cacheKeyFor()}:pendingDeletes`) ?? "[]",
      ) as string[];
      assert.ok(pendingDuring.includes("1"));
      assert.ok(pendingDuring.includes(tempId));

      deleteGate.reject(new Error("cleanup offline"));
      await flush();

      const pendingRaw = storage.get(`${cacheKeyFor()}:pendingDeletes`);
      assert.equal(
        pendingRaw === undefined || pendingRaw === "[]",
        true,
        "successful restore clears pending markers",
      );
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "1");
      assert.equal(store.timers[0].presetId, "pudding");
      assert.match(store.error ?? "", /cleanup offline/);
      assert.match(String(warnings[0][0]), /Failed to clean up user timer/);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("keeps optimistic timer when a save fails during a load started after the mutation", async () => {
    const loadGate = Promise.withResolvers<never[]>();
    const saveGate = Promise.withResolvers<Record<string, unknown>>();
    let loadCalls = 0;
    installBackend({
      get_user_timers: () => {
        loadCalls++;
        return loadCalls === 1 ? [] : loadGate.promise;
      },
      save_user_timer: () => saveGate.promise,
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Late fail", 60);
      await flush();

      const pendingLoad = store.loadUserTimers();
      await flush();
      saveGate.reject(new Error("late save fail"));
      await flush();
      loadGate.resolve([]);
      await pendingLoad;
      await flush();

      assert.equal(loadCalls, 2, "no recursive load after failure");
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].label, "Late fail");
      assert.equal(cachedTimers().length, 1);
      assert.match(store.error ?? "", /late save fail/);
      assert.equal(warnings.length, 1);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("updates with adopted id when a queued action spans an identity roundtrip", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    const saveGate = Promise.withResolvers<void>();
    const savedInputs: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: (args) =>
        [...rows.values()].filter(
          (row) =>
            row.character_name === args.characterName &&
            row.server_name === args.serverName,
        ),
      save_user_timer: async (args) => {
        const input = args.timer as Record<string, unknown>;
        savedInputs.push({ ...input });
        if (savedInputs.length === 1) await saveGate.promise;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
    });
    const settings = settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    store.addTimer("Roundtrip queue", 60, "pudding");
    await flush();
    const tempId = store.timers[0].id;
    assert.match(tempId, /[a-z]/);

    settings.installFromBackend(
      makeBackend({
        revision: 1,
        active_character_name: "Bob",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    settings.installFromBackend(
      makeBackend({
        revision: 2,
        active_character_name: "Alice",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].id, tempId);

    store.pauseTimer(tempId);
    await flush();
    settings.installFromBackend(
      makeBackend({
        revision: 3,
        active_character_name: "Bob",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    saveGate.resolve();
    await flush();

    assert.equal(savedInputs.length, 2);
    assert.equal(savedInputs[0].id, null);
    assert.equal(savedInputs[1].id, 1, "queued pause updates adopted row");
    assert.equal(rows.size, 1);
    const aliceCache = cachedTimers("Alice", "Dreva") as Array<{
      id: string;
      presetId?: string;
    }>;
    assert.equal(aliceCache.length, 1, "no duplicate cache entry");
    assert.equal(aliceCache[0].id, "1");

    settings.installFromBackend(
      makeBackend({
        revision: 4,
        active_character_name: "Alice",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].id, "1");
    assert.equal(store.timers[0].presetId, "pudding");
    assert.notEqual(store.timers[0].pausedRemaining, null);
  });

  it("keeps failed optimistic state when a load starts after the failure", async () => {
    let nextId = 1;
    let failSaves = 1;
    const rows = new Map<number, Record<string, unknown>>();
    installBackend({
      get_user_timers: () => [...rows.values()],
      save_user_timer: (args) => {
        const input = args.timer as Record<string, unknown>;
        if (failSaves > 0) {
          failSaves--;
          throw new Error("write broke");
        }
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Sticky", 60);
      await flush();
      assert.match(store.error ?? "", /write broke/);

      await store.loadUserTimers();
      await flush();
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].label, "Sticky");
      assert.equal(cachedTimers().length, 1);
      assert.match(store.error ?? "", /write broke/);

      const tempId = store.timers[0].id;
      assert.match(tempId, /[a-z]/);
      store.restartTimer(tempId);
      await flush();
      assert.equal(store.timers[0].id, "1");
      assert.equal(rows.size, 1);

      await store.loadUserTimers();
      await flush();
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "1");
      assert.equal(store.error, null);
      assert.equal(warnings.length, 1);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("keeps failed optimistic state across store restart", async () => {
    let nextId = 1;
    let failSaves = 0;
    const rows = new Map<number, Record<string, unknown>>();
    installBackend({
      get_user_timers: () => [...rows.values()],
      save_user_timer: (args) => {
        const input = args.timer as Record<string, unknown>;
        if (failSaves > 0) {
          failSaves--;
          throw new Error("save offline");
        }
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store1 = remember(useTimerStore());
      await flush();
      failSaves = 1;
      store1.addTimer("Durable", 60, "pudding");
      await flush();
      assert.match(store1.error ?? "", /save offline/);
      const tempId = store1.timers[0].id;
      assert.match(tempId, /[a-z]/);
      assert.ok(
        storage.get(`${cacheKeyFor()}:failed`)?.includes(tempId),
        "failed temp token persisted",
      );

      // Restart: fresh Pinia/store over preserved localStorage; no DB row yet.
      settingsWith("Alice", "Dreva");
      const store2 = remember(useTimerStore());
      await flush();
      assert.equal(store2.timers.length, 1);
      assert.equal(store2.timers[0].label, "Durable");
      assert.equal(store2.timers[0].presetId, "pudding");

      store2.restartTimer(tempId);
      await flush();
      assert.equal(store2.timers[0].id, "1");
      assert.equal(rows.size, 1);
      assert.equal(storage.get(`${cacheKeyFor()}:failed`), undefined);
      await store2.loadUserTimers();
      await flush();
      assert.equal(store2.timers[0].id, "1");
      assert.equal(store2.error, null);

      // Failed numeric update survives another restart (DB still has running row).
      failSaves = 1;
      store2.pauseTimer("1");
      await flush();
      assert.match(store2.error ?? "", /save offline/);
      assert.notEqual(store2.timers[0].pausedRemaining, null);
      assert.ok(storage.get(`${cacheKeyFor()}:failed`)?.includes('"1"'));

      settingsWith("Alice", "Dreva");
      const store3 = remember(useTimerStore());
      await flush();
      assert.equal(store3.timers.length, 1);
      assert.equal(store3.timers[0].id, "1");
      assert.notEqual(store3.timers[0].pausedRemaining, null);
      assert.equal(store3.timers[0].endsAt, null);

      store3.resumeTimer("1");
      await flush();
      assert.equal(storage.get(`${cacheKeyFor()}:failed`), undefined);
      assert.equal(rows.get(1)?.paused_at, null);
      assert.equal(warnings.length, 2);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("keeps durable alias and migrates the failure token when post-insert cache write throws", async () => {
    let nextId = 1;
    const rows = new Map<number, Record<string, unknown>>();
    installBackend({
      get_user_timers: () => [...rows.values()],
      save_user_timer: (args) => {
        const input = args.timer as Record<string, unknown>;
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    const originalSetItem = localStorage.setItem;
    let failCacheWrite = false;
    localStorage.setItem = (key: string, value: string) => {
      if (failCacheWrite && key === cacheKeyFor()) {
        failCacheWrite = false;
        throw new Error("quota exceeded");
      }
      originalSetItem(key, value);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Post throw", 60, "pudding");
      failCacheWrite = true;
      await flush();
      assert.match(store.error ?? "", /quota exceeded/);
      assert.equal(store.timers[0].id, "1");
      const cached = cachedTimers() as Array<{ id: string }>;
      assert.equal(cached.length, 1);
      const tempId = cached[0].id;
      assert.match(tempId, /[a-z]/);
      assert.ok(storage.get(`${cacheKeyFor()}:aliases`)?.includes('"1"'));
      assert.ok(storage.get(`${cacheKeyFor()}:failed`)?.includes('"1"'));
      assert.equal(warnings.length, 1);

      settingsWith("Alice", "Dreva");
      const store2 = remember(useTimerStore());
      await flush();
      assert.equal(store2.timers.length, 1);
      assert.equal(store2.timers[0].id, tempId);

      store2.restartTimer(tempId);
      await flush();
      assert.equal(rows.size, 1, "retry updates instead of duplicating");
      assert.equal(store2.timers[0].id, "1");
      assert.equal(storage.get(`${cacheKeyFor()}:failed`), undefined);
      await store2.loadUserTimers();
      await flush();
      assert.equal(store2.timers.length, 1);
      assert.equal(store2.timers[0].id, "1");
    } finally {
      localStorage.setItem = originalSetItem;
      console.warn = originalWarn;
    }
  });

  it("keeps in-memory failure state across identity switches when token persistence fails", async () => {
    let nextId = 1;
    let failSaves = 1;
    const rows = new Map<number, Record<string, unknown>>();
    installBackend({
      get_user_timers: (args) =>
        args.characterName === "Alice" ? [...rows.values()] : [],
      save_user_timer: (args) => {
        const input = args.timer as Record<string, unknown>;
        if (failSaves > 0) {
          failSaves--;
          throw new Error("save offline");
        }
        const id = (input.id as number | null) ?? nextId++;
        const row = backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
        });
        rows.set(id, row);
        return row;
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    const originalSetItem = localStorage.setItem;
    const failedKey = `${cacheKeyFor()}:failed`;
    localStorage.setItem = (key: string, value: string) => {
      if (key === failedKey) throw new Error("quota failed");
      originalSetItem(key, value);
    };
    try {
      const settings = settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Memory only", 60, "pudding");
      await flush();
      assert.match(store.error ?? "", /save offline/);
      assert.equal(storage.get(failedKey), undefined);
      const tempId = store.timers[0].id;
      assert.match(tempId, /[a-z]/);

      settings.installFromBackend(
        makeBackend({
          revision: 1,
          active_character_name: "Bob",
          active_server_name: "Dreva",
        }),
      );
      await flush();
      settings.installFromBackend(
        makeBackend({
          revision: 2,
          active_character_name: "Alice",
          active_server_name: "Dreva",
        }),
      );
      await flush();
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].label, "Memory only");
      assert.equal(store.timers[0].presetId, "pudding");

      localStorage.setItem = originalSetItem;
      store.restartTimer(tempId);
      await flush();
      assert.equal(store.timers[0].id, "1");
      assert.equal(rows.size, 1);
      await store.loadUserTimers();
      await flush();
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "1");
      assert.ok(warnings.length >= 1);
    } finally {
      localStorage.setItem = originalSetItem;
      console.warn = originalWarn;
    }
  });

  it("imports the pre-SQLite global timer cache once when backend has no rows for the active identity", async () => {
    storage.set(
      "glogger-user-timers",
      JSON.stringify([
        {
          id: "legacy1",
          label: "Legacy",
          durationSecs: 60,
          endsAt: null,
          pausedRemaining: 30,
          presetId: "pudding",
        },
      ]),
    );
    let nextId = 100;
    const saved: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: () => [],
      save_user_timer: (args) => {
        const input = args.timer as Record<string, unknown>;
        saved.push({ ...input });
        return backendRow({
          id: nextId++,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
        });
      },
    });
    settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].label, "Legacy");
    assert.equal(store.timers[0].pausedRemaining, 30);
    assert.equal(store.timers[0].presetId, "pudding");
    assert.equal(storage.get("glogger-user-timers"), undefined);
    const aliceCache = cachedTimers("Alice", "Dreva") as Array<{
      label: string;
    }>;
    assert.equal(aliceCache.length, 1);
    assert.equal(aliceCache[0].label, "Legacy");
    assert.equal(saved.length, 1);
    assert.equal(saved[0].id, null);
    assert.equal(saved[0].label, "Legacy");
    assert.equal(typeof saved[0].client_id, "string");
  });

  it("drops legacy global timer cache when first identity is not eligible, so later identity cannot claim it", async () => {
    storage.set(
      "glogger-user-timers",
      JSON.stringify([
        {
          id: "legacy1",
          label: "Legacy",
          durationSecs: 60,
          endsAt: null,
          pausedRemaining: 30,
        },
      ]),
    );
    installBackend({
      get_user_timers: (args) => {
        if (args.characterName === "Alice") {
          return [
            backendRow({
              id: 1,
              label: "Alice existing",
              duration_seconds: 60,
              started_at: "2026-12-30 10:00:00",
              paused_at: null,
            }),
          ];
        }
        return [];
      },
    });
    const settings = settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    assert.equal(store.timers[0].label, "Alice existing");
    assert.equal(storage.get("glogger-user-timers"), undefined);

    settings.installFromBackend(
      makeBackend({
        revision: 1,
        active_character_name: "Bob",
        active_server_name: "Dreva",
      }),
    );
    await flush();

    assert.deepEqual(store.timers, []);
    assert.deepEqual(cachedTimers("Bob", "Dreva"), []);
  });

  it("keeps timer error state per identity key across switches", async () => {
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      const aliceGate = Promise.withResolvers<Record<string, unknown>[]>();
      let aliceLoads = 0;
      installBackend({
        get_user_timers: (args) => {
          if (args.characterName === "Bob") return [];
          aliceLoads++;
          if (aliceLoads === 1) throw new Error("alice down");
          return aliceGate.promise;
        },
      });
      const settings = settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      assert.match(store.error ?? "", /alice down/);

      settings.installFromBackend(
        makeBackend({
          revision: 1,
          active_character_name: "Bob",
          active_server_name: "Dreva",
        }),
      );
      await flush();
      assert.equal(store.error, null);

      settings.installFromBackend(
        makeBackend({
          revision: 2,
          active_character_name: "Alice",
          active_server_name: "Dreva",
        }),
      );
      await nextTick();
      // Old single-global code clears this on swap; per-key map must retain it.
      assert.match(store.error ?? "", /alice down/);
      aliceGate.resolve([]);
      await flush();
    } finally {
      console.warn = originalWarn;
    }
  });

  it("restores presetId via alias when backend row replaces a temp-id cached timer", async () => {
    const key = cacheKeyFor("Alice", "Dreva");
    storage.set(
      key,
      JSON.stringify([
        {
          id: "temp1",
          label: "Pudding",
          durationSecs: 10800,
          endsAt: null,
          pausedRemaining: 10800,
          presetId: "pudding",
        },
      ]),
    );
    // Only the durable alias index maps temp1 -> 42; neither the cached timer
    // nor the backend row carries a client id fallback.
    storage.set(key + ":aliases", JSON.stringify({ temp1: "42" }));
    installBackend({
      get_user_timers: () => [
        backendRow({
          id: 42,
          label: "Pudding",
          duration_seconds: 10800,
          started_at: "2026-12-30 10:00:00",
          paused_at: "2026-12-30 10:00:00",
        }),
      ],
    });
    settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].id, "42");
    assert.equal(store.timers[0].presetId, "pudding");
  });

  it("forgetIdentity clears scoped cache, failure, alias, and pending-delete state", async () => {
    const key = cacheKeyFor("Alice", "Dreva");
    storage.set(
      key,
      JSON.stringify([
        {
          id: "1",
          label: "A",
          durationSecs: 1,
          endsAt: null,
          pausedRemaining: 1,
        },
      ]),
    );
    storage.set(key + ":failed", JSON.stringify(["1"]));
    storage.set(key + ":aliases", JSON.stringify({ t: "1" }));
    storage.set(key + ":pendingDeletes", JSON.stringify(["1"]));
    installBackend({ get_user_timers: () => [] });
    settingsWith("Bob", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    store.forgetIdentity("Alice", "Dreva");
    assert.equal(storage.get(key), undefined);
    assert.equal(storage.get(key + ":failed"), undefined);
    assert.equal(storage.get(key + ":aliases"), undefined);
    assert.equal(storage.get(key + ":pendingDeletes"), undefined);
  });

  it("forgetIdentity clears the owner branch and the same identity reloads cleanly from backend", async () => {
    const key = cacheKeyFor("Bob", "Dreva");
    storage.set(
      key,
      JSON.stringify([
        {
          id: "tempB",
          label: "Stale cached",
          durationSecs: 60,
          endsAt: Date.now() + 60000,
          pausedRemaining: null,
          clientId: "tempB",
          presetId: "pudding",
        },
      ]),
    );
    storage.set(key + ":failed", JSON.stringify(["tempB"]));
    storage.set(key + ":aliases", JSON.stringify({ tempB: "42" }));
    storage.set(key + ":pendingDeletes", JSON.stringify(["tempB"]));
    let deleteCalls = 0;
    let nextId = 43;
    installBackend({
      get_user_timers: (args) =>
        args.characterName === "Bob"
          ? [
              backendRow({
                id: 42,
                label: "Server timer",
                duration_seconds: 60,
                started_at: "2026-12-30 10:00:00",
                paused_at: null,
                character_name: "Bob",
                server_name: "Dreva",
                client_id: "tempB",
              }),
            ]
          : [],
      save_user_timer: (args) => {
        const input = args.timer as Record<string, unknown>;
        const id = (input.id as number | null) ?? nextId++;
        return backendRow({
          id,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          area_key: input.area_key ?? null,
          source: input.source ?? "manual",
          character_name: args.characterName,
          server_name: args.serverName,
          client_id: (input.client_id as string | null) ?? null,
        });
      },
      delete_user_timer: () => {
        deleteCalls++;
        throw new Error("delete busy");
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    const started: number[] = [];
    const cleared: number[] = [];
    const realSetInterval = globalThis.setInterval;
    const realClearInterval = globalThis.clearInterval;
    globalThis.setInterval = ((...args: Parameters<typeof setInterval>) => {
      const id = realSetInterval(...args);
      started.push(id as unknown as number);
      return id;
    }) as typeof setInterval;
    globalThis.clearInterval = ((id: number) => {
      cleared.push(id);
      (realClearInterval as (handle: number) => void)(id);
    }) as typeof clearInterval;
    try {
      settingsWith("Bob", "Dreva");
      const store = remember(useTimerStore());
      await flush();

      assert.equal(store.timers.length, 1);
      assert.equal(store.hasActiveTimers, true);
      assert.match(store.error ?? "", /delete busy/);
      assert.equal(deleteCalls, 1);
      assert.ok(started.length >= 1, "active timer starts ticking");

      store.forgetIdentity("Bob", "Dreva");
      assert.deepEqual(store.timers, []);
      assert.equal(store.error, null);
      assert.equal(store.hasActiveTimers, false);
      assert.ok(cleared.length >= 1, "owner forget stops ticking");
      assert.equal(storage.get(key), undefined);
      assert.equal(storage.get(key + ":failed"), undefined);
      assert.equal(storage.get(key + ":aliases"), undefined);
      assert.equal(storage.get(key + ":pendingDeletes"), undefined);

      // A save for the same identity after forget exposes leaked in-memory
      // maps: stale alias or failed entries would be re-persisted here.
      store.addTimer("After forget", 60);
      await flush();
      assert.ok(store.timers.some((t) => t.id === "43"));
      const aliasMap = JSON.parse(
        storage.get(key + ":aliases") ?? "{}",
      ) as Record<string, string>;
      assert.equal(
        Object.prototype.hasOwnProperty.call(aliasMap, "tempB"),
        false,
        "tempIdAliasesByKey was dropped by forgetIdentity",
      );
      assert.ok(
        Object.values(aliasMap).includes("43"),
        "post-forget save wrote its own alias",
      );
      const failedAfterSave = storage.get(key + ":failed");
      assert.equal(
        failedAfterSave === undefined || failedAfterSave === "[]",
        true,
        "failedTimersByKey was dropped by forgetIdentity",
      );

      await store.loadUserTimers();
      await flush();
      assert.equal(
        deleteCalls,
        1,
        "pending marker dropped: reconcile must not delete the backend row",
      );
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "42");
      assert.equal(store.timers[0].label, "Server timer");
      assert.equal(store.error, null);
      assert.ok(warnings.length >= 1);
    } finally {
      globalThis.setInterval = realSetInterval;
      globalThis.clearInterval = realClearInterval;
      for (const store of stores.splice(0)) store.stopTicking();
      console.warn = originalWarn;
    }
  });

  it("reconciles durable pending-delete markers so removed timers do not resurrect after crash", async () => {
    const key = cacheKeyFor("Alice", "Dreva");
    storage.set(key + ":pendingDeletes", JSON.stringify(["temp1"]));
    const deleted: number[] = [];
    installBackend({
      get_user_timers: () => [
        backendRow({
          id: 77,
          label: "Ghost",
          duration_seconds: 60,
          started_at: "2026-12-30 10:00:00",
          paused_at: null,
          client_id: "temp1",
        }),
      ],
      delete_user_timer: (args) => {
        deleted.push(args.id as number);
        return null;
      },
    });
    settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    assert.deepEqual(store.timers, []);
    assert.deepEqual(deleted, [77]);
    const pendingRaw = storage.get(key + ":pendingDeletes");
    assert.equal(pendingRaw === undefined || pendingRaw === "[]", true);
  });

  it("keeps temp-id pending-delete marker durable until a no-row reconcile sweeps it", async () => {
    const key = cacheKeyFor("Alice", "Dreva");
    const saveGate = Promise.withResolvers<never>();
    installBackend({
      get_user_timers: () => [],
      save_user_timer: () => saveGate.promise,
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Vanishing", 60);
      await flush();
      const tempId = store.timers[0].id;
      store.removeTimer(tempId);
      await flush();
      assert.deepEqual(store.timers, []);
      const pendingAfterRemove = JSON.parse(
        storage.get(key + ":pendingDeletes") ?? "[]",
      ) as string[];
      assert.ok(
        pendingAfterRemove.includes(tempId),
        "temp-id removal keeps pending-delete marker",
      );

      saveGate.reject(new Error("save lost"));
      await flush();
      const pendingAfterFailure = JSON.parse(
        storage.get(key + ":pendingDeletes") ?? "[]",
      ) as string[];
      assert.ok(
        pendingAfterFailure.includes(tempId),
        "marker survives queued save failure",
      );

      // Restart: no backend row matches id/client_id/alias -> reconcile sweeps.
      settingsWith("Alice", "Dreva");
      const store2 = remember(useTimerStore());
      await flush();
      assert.deepEqual(store2.timers, []);
      const pendingRaw = storage.get(key + ":pendingDeletes");
      assert.equal(pendingRaw === undefined || pendingRaw === "[]", true);
      assert.match(String(warnings[0][0]), /Failed to save user timer/);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("does not resurrect a cleared failure token after a failed token-write on identity switch", async () => {
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    const originalSetItem = localStorage.setItem.bind(localStorage);
    const originalRemoveItem = localStorage.removeItem.bind(localStorage);
    try {
      let failSaves = 1;
      let failDelete = false;
      let failFailedWrite = false;
      let nextId = 1;
      const rows = new Map<number, Record<string, unknown>>();
      installBackend({
        get_user_timers: (args) => {
          if (args.characterName === "Bob") return [];
          return [...rows.values()].filter(
            (row) =>
              row.character_name === args.characterName &&
              row.server_name === args.serverName,
          );
        },
        save_user_timer: (args) => {
          const input = args.timer as Record<string, unknown>;
          if (failSaves > 0) {
            failSaves--;
            throw new Error("write failed");
          }
          const id = (input.id as number | null) ?? nextId++;
          const row = backendRow({
            id,
            label: input.label,
            duration_seconds: input.duration_seconds,
            started_at: input.started_at,
            paused_at: input.paused_at ?? null,
            character_name: args.characterName,
            server_name: args.serverName,
          });
          rows.set(id, row);
          return row;
        },
        delete_user_timer: () => {
          if (failDelete) throw new Error("delete failed");
          return null;
        },
      });
      localStorage.setItem = (k: string, v: string) => {
        if (failFailedWrite && k.includes(":failed")) throw new Error("quota");
        return originalSetItem(k, v);
      };
      localStorage.removeItem = (k: string) => {
        if (failFailedWrite && k.includes(":failed")) throw new Error("quota");
        return originalRemoveItem(k);
      };
      const settings = settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();

      // 1) Fail save -> markFailed(tempId).
      store.addTimer("Sticky", 60);
      await flush();
      const tempId = store.timers[0].id;

      // 2) Succeed save -> records alias tempId->1 and clearFailed(tempId).
      failSaves = 0;
      store.restartTimer(tempId);
      await flush();
      assert.equal(store.timers[0].id, "1");

      // 3) Fail delete -> markFailed("1") (numeric) while alias tempId->1 exists.
      failDelete = true;
      store.removeTimer("1");
      await flush();
      failDelete = false;
      assert.equal(store.timers.length, 1);

      // 4) Succeed save; fail failed-token persistence so stale tokens remain on disk.
      //    clearFailed("1") must sweep alias tempId too (in-memory).
      const key = cacheKeyFor("Alice", "Dreva");
      originalSetItem(key + ":failed", JSON.stringify([tempId, "1"]));
      failFailedWrite = true;
      store.restartTimer("1");
      await flush();
      failFailedWrite = false;

      assert.deepEqual(
        JSON.parse(storage.get(key + ":failed") ?? "[]").sort(),
        ["1", tempId].sort(),
      );

      // Cache still holds the adopted timer (id "1", clientId tempId, label "Sticky").
      // Backend differs. If stale failed tokens were resurrected, prune would keep them
      // (cached timer is live) and hasFailed would block apply, leaving "Sticky".
      rows.set(
        1,
        backendRow({
          id: 1,
          label: "From backend",
          duration_seconds: 60,
          started_at: "2026-12-30 10:00:00",
          paused_at: null,
          character_name: "Alice",
          server_name: "Dreva",
        }),
      );

      settings.installFromBackend(
        makeBackend({
          revision: 1,
          active_character_name: "Bob",
          active_server_name: "Dreva",
        }),
      );
      await flush();
      settings.installFromBackend(
        makeBackend({
          revision: 2,
          active_character_name: "Alice",
          active_server_name: "Dreva",
        }),
      );
      await flush();

      // Reconciles (not blocked by resurrected stale token) and applies backend row.
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].label, "From backend");
    } finally {
      localStorage.setItem = originalSetItem;
      localStorage.removeItem = originalRemoveItem;
      console.warn = originalWarn;
    }
  });

  it("clearFailed sweeps alias and numeric failed tokens and keeps empty set authoritative", async () => {
    const key = cacheKeyFor("Alice", "Dreva");
    const tempId = "temp1";
    // Restarted-store state: adopted timer in cache, alias temp->numeric, both failed tokens on disk.
    storage.set(
      key,
      JSON.stringify([
        {
          id: "1",
          label: "Sticky",
          durationSecs: 60,
          endsAt: null,
          pausedRemaining: 30,
          clientId: tempId,
        },
      ]),
    );
    storage.set(key + ":aliases", JSON.stringify({ [tempId]: "1" }));
    storage.set(key + ":failed", JSON.stringify([tempId, "1"]));

    const originalSetItem = localStorage.setItem.bind(localStorage);
    const originalRemoveItem = localStorage.removeItem.bind(localStorage);
    let failFailedWrite = false;
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      localStorage.setItem = (k: string, v: string) => {
        if (failFailedWrite && k.includes(":failed")) throw new Error("quota");
        return originalSetItem(k, v);
      };
      localStorage.removeItem = (k: string) => {
        if (failFailedWrite && k.includes(":failed")) throw new Error("quota");
        return originalRemoveItem(k);
      };

      const rows = new Map<number, Record<string, unknown>>();
      installBackend({
        get_user_timers: (args) => {
          if (args.characterName !== "Alice" || args.serverName !== "Dreva") {
            return [];
          }
          return [...rows.values()];
        },
        save_user_timer: (args) => {
          const input = args.timer as Record<string, unknown>;
          const row = backendRow({
            id: 1,
            label: input.label,
            duration_seconds: input.duration_seconds,
            started_at: input.started_at,
            paused_at: input.paused_at ?? null,
            character_name: args.characterName,
            server_name: args.serverName,
          });
          rows.set(1, row);
          return row;
        },
      });

      const settings = settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      assert.equal(store.timers[0].id, "1");

      // Successful save clears failed token; write/remove failure leaves stale disk tokens.
      failFailedWrite = true;
      store.restartTimer("1");
      await flush();
      failFailedWrite = false;
      assert.deepEqual(
        JSON.parse(storage.get(key + ":failed") ?? "[]").sort(),
        ["1", tempId].sort(),
      );

      // When writes succeed, clearFailed removes the failed-token key.
      store.restartTimer("1");
      await flush();
      assert.equal(storage.get(key + ":failed"), undefined);

      // Re-seed stale disk tokens after the successful clear: the switch-back
      // must kill the mergePersistedFailures union revert (the in-memory empty
      // set stays authoritative and must not re-read these tokens).
      originalSetItem(key + ":failed", JSON.stringify([tempId, "1"]));
      assert.deepEqual(
        JSON.parse(storage.get(key + ":failed") ?? "[]").sort(),
        ["1", tempId].sort(),
      );

      // Make backend differ so resurrected-token block is observable (cached "Sticky" would remain).
      rows.set(
        1,
        backendRow({
          id: 1,
          label: "From backend",
          duration_seconds: 60,
          started_at: "2026-12-30 10:00:00",
          paused_at: null,
          character_name: "Alice",
          server_name: "Dreva",
        }),
      );

      // Switch away/back: in-memory empty set must stay authoritative (no union resurrection).
      settings.installFromBackend(
        makeBackend({
          revision: 1,
          active_character_name: "Bob",
          active_server_name: "Dreva",
        }),
      );
      await flush();
      settings.installFromBackend(
        makeBackend({
          revision: 2,
          active_character_name: "Alice",
          active_server_name: "Dreva",
        }),
      );
      await flush();

      // Reconciles and applies backend row (not blocked by resurrected stale tokens).
      assert.equal(store.timers.length, 1);
      assert.equal(store.timers[0].id, "1");
      assert.equal(store.timers[0].label, "From backend");
    } finally {
      localStorage.setItem = originalSetItem;
      localStorage.removeItem = originalRemoveItem;
      console.warn = originalWarn;
    }
  });

  it("keeps pending-delete marker when reconciliation delete fails and retries next load", async () => {
    const key = cacheKeyFor("Alice", "Dreva");
    storage.set(key + ":pendingDeletes", JSON.stringify(["temp1"]));
    let deleteAttempts = 0;
    installBackend({
      get_user_timers: () => [
        backendRow({
          id: 77,
          label: "Ghost",
          duration_seconds: 60,
          started_at: "2026-12-30 10:00:00",
          paused_at: null,
          client_id: "temp1",
        }),
      ],
      delete_user_timer: () => {
        deleteAttempts++;
        if (deleteAttempts === 1) throw new Error("delete busy");
        return null;
      },
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();

      // Row hidden locally but durable marker remains for retry.
      assert.deepEqual(store.timers, []);
      assert.equal(deleteAttempts, 1);
      assert.deepEqual(
        JSON.parse(storage.get(key + ":pendingDeletes") ?? "[]"),
        ["temp1"],
      );
      assert.match(store.error ?? "", /delete busy/);

      await store.loadUserTimers();
      await flush();
      assert.equal(deleteAttempts, 2);
      assert.deepEqual(store.timers, []);
      const pendingRaw = storage.get(key + ":pendingDeletes");
      assert.equal(pendingRaw === undefined || pendingRaw === "[]", true);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("prunes a crash-leaked temp failure token before hasFailed gate so load can reconcile", async () => {
    const key = cacheKeyFor("Alice", "Dreva");
    // Crash leaked a failed token with no matching cached timer and no pending delete.
    storage.set(key + ":failed", JSON.stringify(["orphan-temp"]));
    installBackend({
      get_user_timers: () => [
        backendRow({
          id: 5,
          label: "Server timer",
          duration_seconds: 60,
          started_at: "2026-12-30 10:00:00",
          paused_at: null,
        }),
      ],
    });
    settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].label, "Server timer");
    const failedRaw = storage.get(key + ":failed");
    assert.equal(failedRaw === undefined || failedRaw === "[]", true);
  });

  it("prunes failed token after pending-delete reconcile clears the matching temp marker (crash/restart)", async () => {
    const key = cacheKeyFor("Alice", "Dreva");
    // Simulate crash/restart state: timer was removed locally, save failure left
    // a durable failed token, and a durable pending-delete marker remained.
    storage.set(key, JSON.stringify([]));
    storage.set(key + ":failed", JSON.stringify(["temp1"]));
    storage.set(key + ":pendingDeletes", JSON.stringify(["temp1"]));
    // Backend never got the temp insert (no matching row) so reconcile clears marker.
    installBackend({
      get_user_timers: () => [
        backendRow({
          id: 10,
          label: "Server",
          duration_seconds: 60,
          started_at: "2026-12-30 10:00:00",
          paused_at: null,
        }),
      ],
    });
    settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();

    // Pending marker cleared by reconcile, failed token pruned, backend row applied.
    const pendingRaw = storage.get(key + ":pendingDeletes");
    assert.equal(pendingRaw === undefined || pendingRaw === "[]", true);
    const failedRaw = storage.get(key + ":failed");
    assert.equal(failedRaw === undefined || failedRaw === "[]", true);
    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].label, "Server");
  });

  it("forgetIdentity prevents a late in-flight load from recreating scoped timer state", async () => {
    const key = cacheKeyFor("Alice", "Dreva");
    const gate = Promise.withResolvers<Record<string, unknown>[]>();
    installBackend({
      get_user_timers: () => gate.promise,
    });
    settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();
    // load is in flight
    store.forgetIdentity("Alice", "Dreva");
    gate.resolve([
      backendRow({
        id: 9,
        label: "Stale",
        duration_seconds: 60,
        started_at: "2026-12-30 10:00:00",
        paused_at: null,
      }),
    ]);
    await flush();

    assert.deepEqual(store.timers, []);
    assert.equal(storage.get(key), undefined);
    assert.equal(storage.get(key + ":failed"), undefined);
    assert.equal(storage.get(key + ":aliases"), undefined);
    assert.equal(storage.get(key + ":pendingDeletes"), undefined);
  });

  it("records inactive-identity mutation failure without clobbering active error, then restores on switch back", async () => {
    const saveGate = Promise.withResolvers<Record<string, unknown>>();
    installBackend({
      get_user_timers: () => [],
      save_user_timer: () => saveGate.promise,
    });
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };
    try {
      const settings = settingsWith("Alice", "Dreva");
      const store = remember(useTimerStore());
      await flush();
      store.addTimer("Alice timer", 60);
      await flush(); // save in flight

      settings.installFromBackend(
        makeBackend({
          revision: 1,
          active_character_name: "Bob",
          active_server_name: "Dreva",
        }),
      );
      await flush();
      assert.equal(store.error, null);

      saveGate.reject(new Error("alice save failed"));
      await flush();

      // Active identity (Bob) must not show Alice's failure.
      assert.equal(store.error, null);
      assert.match(
        String(warnings.at(-1)?.[0] ?? ""),
        /Failed to save user timer/,
      );

      settings.installFromBackend(
        makeBackend({
          revision: 2,
          active_character_name: "Alice",
          active_server_name: "Dreva",
        }),
      );
      await flush();
      assert.match(store.error ?? "", /alice save failed/);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("forgetIdentity prevents a late in-flight save from recreating scoped timer state", async () => {
    const key = cacheKeyFor("Alice", "Dreva");
    const saveGate = Promise.withResolvers<Record<string, unknown>>();
    installBackend({
      get_user_timers: () => [],
      save_user_timer: () => saveGate.promise,
    });
    settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();
    store.addTimer("Leaked?", 60);
    await flush(); // save in flight
    store.forgetIdentity("Alice", "Dreva");
    saveGate.resolve(
      backendRow({
        id: 99,
        label: "Leaked?",
        duration_seconds: 60,
        started_at: "2026-12-30 10:00:00",
        paused_at: null,
        character_name: "Alice",
        server_name: "Dreva",
      }),
    );
    await flush();

    assert.deepEqual(store.timers, []);
    assert.equal(storage.get(key), undefined);
    assert.equal(storage.get(key + ":aliases"), undefined);
    assert.equal(storage.get(key + ":failed"), undefined);
    assert.equal(storage.get(key + ":pendingDeletes"), undefined);
  });

  it("forgetIdentity for another identity does not cancel an in-flight load for the active identity", async () => {
    const keyB = cacheKeyFor("Bob", "Dreva");
    storage.set(
      keyB,
      JSON.stringify([
        {
          id: "b1",
          label: "Bob",
          durationSecs: 60,
          endsAt: null,
          pausedRemaining: 10,
        },
      ]),
    );
    const gate = Promise.withResolvers<Record<string, unknown>[]>();
    let aliceLoads = 0;
    installBackend({
      get_user_timers: (args) => {
        if (args.characterName === "Alice") {
          aliceLoads++;
          return gate.promise;
        }
        return [];
      },
    });
    settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();
    assert.equal(aliceLoads, 1);

    // Forget a different identity while Alice's load is in flight.
    store.forgetIdentity("Bob", "Dreva");
    gate.resolve([
      backendRow({
        id: 1,
        label: "Alice timer",
        duration_seconds: 60,
        started_at: "2026-12-30 10:00:00",
        paused_at: "2026-12-30 10:00:30",
      }),
    ]);
    await flush();

    assert.equal(store.timers.length, 1);
    assert.equal(store.timers[0].label, "Alice timer");
    // Bob's scoped state was still cleared.
    assert.equal(storage.get(keyB), undefined);
  });

  it("clears remove tombstones when forgetIdentity races an in-flight delete", async () => {
    const aliceKey = cacheKeyFor("Alice", "Dreva");
    const deleteGate = Promise.withResolvers<null>();
    const saveCalls: Record<string, unknown>[] = [];
    installBackend({
      get_user_timers: (args) => {
        if (args.characterName === "Alice2") {
          return [
            backendRow({
              id: 1,
              label: "Renamed",
              duration_seconds: 60,
              started_at: "2026-12-30 10:00:00",
              paused_at: null,
              character_name: "Alice2",
              server_name: "Dreva",
            }),
          ];
        }
        return [
          backendRow({
            id: 1,
            label: "A",
            duration_seconds: 60,
            started_at: "2026-12-30 10:00:00",
            paused_at: null,
          }),
        ];
      },
      delete_user_timer: () => deleteGate.promise,
      save_user_timer: (args) => {
        const input = args.timer as Record<string, unknown>;
        saveCalls.push({ ...input });
        return backendRow({
          id: 1,
          label: input.label,
          duration_seconds: input.duration_seconds,
          started_at: input.started_at,
          paused_at: input.paused_at ?? null,
          character_name: args.characterName,
          server_name: args.serverName,
        });
      },
    });
    const settings = settingsWith("Alice", "Dreva");
    const store = remember(useTimerStore());
    await flush();
    assert.equal(store.timers.length, 1);

    store.removeTimer("1");
    await flush(); // delete in flight
    store.forgetIdentity("Alice", "Dreva");
    deleteGate.resolve(null);
    await flush();

    // Forgotten identity state stays absent.
    assert.deepEqual(store.timers, []);
    assert.equal(storage.get(aliceKey), undefined);

    // Renamed identity loads same numeric id and can update it (no stale tombstone).
    settings.installFromBackend(
      makeBackend({
        revision: 1,
        active_character_name: "Alice2",
        active_server_name: "Dreva",
      }),
    );
    await flush();
    assert.equal(store.timers[0].id, "1");
    store.pauseTimer("1");
    await flush();
    assert.equal(saveCalls.length, 1);
    assert.equal(saveCalls[0].id, 1);
  });
});
