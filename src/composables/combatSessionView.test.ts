/**
 * Pins for the pure Combat session-view helpers and the session reset path:
 * level-up formatting, filter-specific event-log empty copy, both-store
 * reset delegation (mutant-killing: dropping either call fails), and the
 * gameStateStore Combat Wisdom / session-skills resets.
 * Run: `node --test src/composables/combatSessionView.test.ts`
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
import type { SkillSessionData } from "../stores/gameStateStore.ts";
import {
  eventLogEmptyMessage,
  formatLevelUps,
  resetCombatSession,
} from "./combatSessionView.ts";

const EVENT_MOCK = `export function listen() {
  return Promise.resolve(() => {});
}`;

// The store modules use bundler-style extensionless relative imports and pull
// Tauri's event listener; the native node test runner needs the .ts suffix and
// a mocked `listen` so importing gameStateStore stays side-effect free.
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
});

// Dynamic import is required because registerHooks must run before the store
// graph's extensionless imports resolve.
const { useGameStateStore } = await import("../stores/gameStateStore.ts");

interface GameStateSessionSurface {
  combatWisdomSession: {
    total: number;
    earns: Array<{
      name: string | null;
      amount: number;
      verb: string;
      zone: string | null;
      atMs: number;
    }>;
  };
  prodigySessionCount: number;
  sessionSkills: Record<string, SkillSessionData>;
  resetCombatWisdomSession(): void;
  resetSessionSkills(): void;
}

function withGameStateStore(
  fn: (gameState: GameStateSessionSurface) => void,
): void {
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
    setActivePinia(createPinia());
    fn(useGameStateStore() as unknown as GameStateSessionSurface);
  } finally {
    for (const id of createdIntervals) clearInterval(id);
    globalThis.setInterval = realSetInterval;
  }
}

describe("combat session view helpers", () => {
  it("formats level ups with -- at zero and level transitions when known", () => {
    assert.equal(formatLevelUps(0, 42), "--");
    assert.equal(formatLevelUps(0, null), "--");
    assert.equal(formatLevelUps(2, 42), "2 → Lv 42");
    assert.equal(formatLevelUps(1, 0), "1 → Lv 0");
    assert.equal(formatLevelUps(3, null), "3");
  });

  it("maps every event-log filter to its own empty message", () => {
    assert.equal(
      eventLogEmptyMessage("all"),
      "No events yet — fight something with chat log watching on.",
    );
    assert.equal(eventLogEmptyMessage("kill"), "No kills logged this session.");
    assert.equal(
      eventLogEmptyMessage("death"),
      "No deaths logged this session.",
    );
    assert.equal(
      eventLogEmptyMessage("level"),
      "No level-ups logged this session.",
    );
    assert.equal(
      eventLogEmptyMessage("wisdom"),
      "No Combat Wisdom earned this session.",
    );
  });

  it("resets both the combat session and Combat Wisdom", () => {
    let combatResets = 0;
    let wisdomResets = 0;
    resetCombatSession(
      {
        reset: () => {
          combatResets += 1;
        },
      },
      {
        resetCombatWisdomSession: () => {
          wisdomResets += 1;
        },
      },
    );
    assert.equal(combatResets, 1, "combat.reset() must be called once");
    assert.equal(
      wisdomResets,
      1,
      "gameState.resetCombatWisdomSession() must be called once",
    );
  });
});

describe("gameStateStore Combat Wisdom session resets", () => {
  it("resetCombatWisdomSession zeroes total and earns", () => {
    withGameStateStore((gameState) => {
      gameState.combatWisdomSession.total = 75;
      gameState.combatWisdomSession.earns.push(
        { name: null, amount: 25, verb: "Defeated", zone: null, atMs: 1 },
        { name: "Rat", amount: 50, verb: "Killed", zone: "Hallow", atMs: 2 },
      );
      assert.equal(gameState.prodigySessionCount, 1);

      gameState.resetCombatWisdomSession();

      assert.deepEqual(gameState.combatWisdomSession, {
        total: 0,
        earns: [],
      });
      assert.equal(gameState.prodigySessionCount, 0);
    });
  });

  it("resetSessionSkills clears session skills and delegates to Combat Wisdom reset", () => {
    withGameStateStore((gameState) => {
      gameState.sessionSkills["Swords"] = {
        skillType: "Swords",
        currentLevel: 10,
        tnl: 500,
        xpGained: 42,
        levelsGained: 1,
        firstTimestamp: "2026-11-17 12:00:00",
        lastTimestamp: "2026-11-17 12:00:10",
        firstXp: 0,
      };
      gameState.combatWisdomSession.total = 75;
      gameState.combatWisdomSession.earns.push({
        name: "Rat",
        amount: 75,
        verb: "Killed",
        zone: "Hallow",
        atMs: 1,
      });

      gameState.resetSessionSkills();

      assert.deepEqual(gameState.sessionSkills, {});
      assert.deepEqual(gameState.combatWisdomSession, {
        total: 0,
        earns: [],
      });
    });
  });
});
