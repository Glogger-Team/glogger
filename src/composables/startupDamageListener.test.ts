/**
 * Narrow pin for the startupStore `damage-on-player` wiring: the listener is
 * registered on the exact event name and forwards the payload immediately even
 * while `startupComplete` is false (live hits processed in the post-catch-up
 * polling window before Task 4 must not be dropped). Catch-up never emits this
 * stream, so no replay guard belongs on it.
 * Run: `node --test src/composables/startupDamageListener.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
// @ts-ignore: no @types/node on purpose
import { registerHooks } from "node:module";
// @ts-ignore: no @types/node on purpose
import { existsSync } from "node:fs";
// @ts-ignore: no @types/node on purpose
import { fileURLToPath } from "node:url";
import { createPinia, setActivePinia } from "pinia";
import type { DamageOnPlayerPayload } from "../types/combat.ts";

type EventHandler = (event: { payload: unknown }) => void;

const listenCalls: string[] = [];
const listeners = new Map<string, EventHandler[]>();

const scope = globalThis as unknown as Record<string, unknown>;
scope.__startupTestListen = (
  event: string,
  handler: EventHandler,
): Promise<() => void> => {
  listenCalls.push(event);
  const handlers = listeners.get(event) ?? [];
  handlers.push(handler);
  listeners.set(event, handlers);
  return Promise.resolve(() => {});
};

const EVENT_MOCK = `export function listen(event, handler) {
  return globalThis.__startupTestListen(event, handler);
}`;
const AUTO_WATCH_MOCK = `export function useAutoSkillbookWatch() {
  return { initAutoWatch: async () => {} };
}`;
const STALL_TRACKER_MOCK = `export function useStallTrackerStore() {
  return { loadStats: async () => {}, loadFilterOptions: async () => {} };
}`;

// The store modules use bundler-style extensionless relative imports and pull
// Tauri's event listener; the native node test runner needs the .ts suffix and
// a mocked `listen` so the test can drive the registered callbacks directly.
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
      return {
        format: "module",
        source: AUTO_WATCH_MOCK,
        shortCircuit: true,
      };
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

// Dynamic imports are required because registerHooks must run before the
// store graph's extensionless specifiers are resolved by the node loader.
const { useStartupStore } = await import("../stores/startupStore.ts");
const { useSettingsStore } = await import("../stores/settingsStore.ts");
const { useGameDataStore } = await import("../stores/gameDataStore.ts");
const { useGameStateStore } = await import("../stores/gameStateStore.ts");
const { useCharacterStore } = await import("../stores/characterStore.ts");
const { useCoordinatorStore } = await import("../stores/coordinatorStore.ts");
const { useMarketStore } = await import("../stores/marketStore.ts");
const { useCombatStore } = await import("../stores/combatStore.ts");

function stubDom() {
  const invoke = async (cmd: string) => {
    switch (cmd) {
      case "get_cache_status":
        return { item_count: 0 };
      case "get_all_npcs":
      case "get_all_quests":
      case "get_all_achievements":
        return [];
      case "get_coordinator_status":
        return {
          player_log_active: false,
          chat_log_active: false,
          active_character: null,
          current_chat_log: null,
        };
      default:
        return null;
    }
  };
  scope.window = {
    __TAURI_INTERNALS__: { invoke },
    addEventListener() {},
  };
  scope.document = {
    visibilityState: "visible",
    documentElement: { style: { setProperty() {}, zoom: "" } },
    addEventListener() {},
  };
}

function hit(
  overrides: Partial<DamageOnPlayerPayload> = {},
): DamageOnPlayerPayload {
  return {
    kind: "DamageOnPlayer",
    timestamp: "2026-11-17 12:00:01",
    attacker_name: "Demon Scout",
    attacker_entity_id: "6937326",
    ability_name: "Demon Bolt",
    health_damage: 120,
    armor_damage: 30,
    is_crit: false,
    ...overrides,
  };
}

describe("startupStore damage-on-player listener", () => {
  it("forwards live damage before startupComplete and after", async () => {
    stubDom();
    setActivePinia(createPinia());

    // gameStateStore starts a 1s clock interval on creation; capture and
    // clear it so the node test process can exit.
    const createdIntervals: number[] = [];
    const realSetInterval = globalThis.setInterval;
    globalThis.setInterval = ((
      ...args: Parameters<typeof setInterval>
    ): number => {
      const id = realSetInterval(...args);
      createdIntervals.push(id);
      return id;
    }) as typeof setInterval;

    try {
      const startup = useStartupStore();
      const settings = useSettingsStore();
      const gameData = useGameDataStore();
      const gameState = useGameStateStore();
      const character = useCharacterStore();
      const coordinator = useCoordinatorStore();
      const market = useMarketStore();
      const combat = useCombatStore();

      gameData.status = "ready";
      settings.initialize = async () => true;
      coordinator.startPlayerTailing = async () => {};
      coordinator.startChatTailing = async () => {};
      character.initForActiveCharacter = async () => {};
      character.startReportWatching = () => {};
      gameState.loadAll = async () => true;
      gameState.refreshDomain = async () => {};
      gameState.loadStorageVaults = async () => {};
      market.loadAll = async () => {};

      const earlyHit = hit({ ability_name: "Early Live Hit" });
      let startupCompleteDuringPolling: boolean | null = null;
      coordinator.startPolling = async () => {
        startupCompleteDuringPolling = gameState.startupComplete;
        const handlers = listeners.get("damage-on-player") ?? [];
        assert.equal(
          handlers.length,
          1,
          "damage-on-player must be registered once before live polling starts",
        );
        handlers[handlers.length - 1]({ payload: earlyHit });
      };

      await startup.runStartupTasks();

      assert.ok(
        listenCalls.includes("damage-on-player"),
        "listener must subscribe to the exact damage-on-player event name",
      );
      assert.equal(
        startupCompleteDuringPolling,
        false,
        "guard mutant check: the hit is driven before startupComplete flips",
      );
      assert.equal(combat.damageLog.length, 1);
      assert.deepEqual(combat.damageLog[0], earlyHit);
      assert.equal(combat.damageLog[0].kind, "DamageOnPlayer");
      assert.deepEqual(combat.damageTotals, {
        hits: 1,
        health: 120,
        armor: 30,
        crits: 0,
      });

      // Once startup is complete the same listener still forwards normally.
      const lateHit = hit({
        timestamp: "2026-11-17 12:00:05",
        ability_name: "Late Live Hit",
      });
      const handlers = listeners.get("damage-on-player") ?? [];
      handlers[handlers.length - 1]({ payload: lateHit });
      assert.equal(combat.damageLog.length, 2);
      assert.equal(combat.damageLog[0].ability_name, "Late Live Hit");
    } finally {
      globalThis.setInterval = realSetInterval;
      for (const id of createdIntervals) clearInterval(id);
    }
  });
});
