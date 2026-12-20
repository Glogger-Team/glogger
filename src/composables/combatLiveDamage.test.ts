/**
 * Pins for the live-only incoming damage view: session accumulation, buffer
 * cap, Reset session and character-switch clears, no saved-history/restart carryover,
 * and the honest empty/scope copy. Run: `node --test src/composables/combatLiveDamage.test.ts`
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
import {
  formatDamageAmount,
  liveDamageEmptyMessage,
  LIVE_DAMAGE_SCOPE_NOTE,
} from "./combatLiveDamage.ts";

// The store modules use bundler-style extensionless relative imports; the
// native node test runner needs the .ts suffix for this harness only.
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

// Dynamic imports are required because registerHooks must run before the
// store graph's extensionless specifiers are resolved by the node loader.
const { useCombatStore, MAX_LIVE_DAMAGE_ENTRIES } =
  await import("../stores/combatStore.ts");

const EMPTY_TOTALS = { hits: 0, health: 0, armor: 0, crits: 0 };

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

describe("combat store live damage buffer", () => {
  it("accumulates incoming damage newest-first with session totals and start", () => {
    setActivePinia(createPinia());
    const store = useCombatStore();
    assert.deepEqual(store.damageLog, []);
    assert.deepEqual(store.damageTotals, EMPTY_TOTALS);
    assert.equal(store.startedAt, null);

    store.handleDamageOnPlayer(
      hit({
        timestamp: "2026-11-17 12:00:01",
        health_damage: 120,
        armor_damage: 30,
      }),
    );
    store.handleDamageOnPlayer(
      hit({
        timestamp: "2026-11-17 12:00:02",
        ability_name: "Bite",
        health_damage: 80,
        armor_damage: 0,
        is_crit: true,
      }),
    );

    assert.equal(store.startedAt, "2026-11-17 12:00:01");
    assert.deepEqual(
      store.damageLog.map((entry) => entry.timestamp),
      ["2026-11-17 12:00:02", "2026-11-17 12:00:01"],
    );
    assert.deepEqual(store.damageTotals, {
      hits: 2,
      health: 200,
      armor: 30,
      crits: 1,
    });
  });

  it("caps recent damage while session totals count every hit", () => {
    setActivePinia(createPinia());
    const store = useCombatStore();
    const total = MAX_LIVE_DAMAGE_ENTRIES + 5;
    for (let i = 0; i < total; i++) {
      store.handleDamageOnPlayer(
        hit({
          ability_name: `Hit ${i}`,
          health_damage: 1,
          armor_damage: 2,
          is_crit: i % 2 === 0,
        }),
      );
    }

    assert.equal(store.damageLog.length, MAX_LIVE_DAMAGE_ENTRIES);
    assert.equal(store.damageLog[0].ability_name, `Hit ${total - 1}`);
    assert.equal(
      store.damageLog[store.damageLog.length - 1].ability_name,
      `Hit ${total - MAX_LIVE_DAMAGE_ENTRIES}`,
    );
    assert.deepEqual(store.damageTotals, {
      hits: total,
      health: total,
      armor: total * 2,
      crits: Math.ceil(total / 2),
    });
  });

  it("clears live damage and the session start on Reset session", () => {
    setActivePinia(createPinia());
    const store = useCombatStore();
    store.handleDamageOnPlayer(hit());

    store.reset();

    assert.deepEqual(store.damageLog, []);
    assert.deepEqual(store.damageTotals, EMPTY_TOTALS);
    assert.equal(store.startedAt, null);

    store.handleDamageOnPlayer(
      hit({ timestamp: "2026-11-17 12:05:00", ability_name: "Fresh Hit" }),
    );
    assert.equal(store.damageLog.length, 1);
    assert.equal(store.damageLog[0].ability_name, "Fresh Hit");
    assert.equal(store.startedAt, "2026-11-17 12:05:00");
  });

  it("clears live damage on character-switch reset and starts empty after restart", () => {
    setActivePinia(createPinia());
    const store = useCombatStore();
    store.handleDamageOnPlayer(hit());

    store.resetForCharacter();
    assert.deepEqual(store.damageLog, []);
    assert.deepEqual(store.damageTotals, EMPTY_TOTALS);
    assert.equal(store.startedAt, null);

    store.handleDamageOnPlayer(hit());
    setActivePinia(createPinia());
    const restarted = useCombatStore();
    assert.deepEqual(restarted.damageLog, []);
    assert.deepEqual(restarted.damageTotals, EMPTY_TOTALS);
    assert.equal(restarted.startedAt, null);
  });

  it("records live damage without invoking a persistence command", async () => {
    const scope = globalThis as unknown as Record<string, unknown>;
    const previousWindow = scope.window;
    let invokes = 0;
    scope.window = {
      ...(previousWindow as Record<string, unknown> | undefined),
      __TAURI_INTERNALS__: {
        invoke: async () => {
          invokes++;
          return null;
        },
      },
    };
    try {
      setActivePinia(createPinia());
      const store = useCombatStore();
      store.handleDamageOnPlayer(hit());
      await Promise.resolve();
      assert.equal(invokes, 0);
      assert.equal(store.damageLog.length, 1);
    } finally {
      scope.window = previousWindow;
    }
  });

  it("formats kill event-log details through the shared damage formatter", () => {
    setActivePinia(createPinia());
    const store = useCombatStore();
    store.handleEnemyKilled({
      timestamp: "2026-11-17 12:00:01",
      enemy_name: "Rat",
      enemy_entity_id: "1",
      killing_ability: "Sword Strike",
      health_damage: 120,
      armor_damage: 20,
    });
    store.handleEnemyKilled({
      timestamp: "2026-11-17 12:00:02",
      enemy_name: "Boar",
      enemy_entity_id: "2",
      killing_ability: "Charge",
      health_damage: 500,
      armor_damage: 0,
    });
    store.handleEnemyKilled({
      timestamp: "2026-11-17 12:00:03",
      enemy_name: "Troll",
      enemy_entity_id: "3",
      killing_ability: "Bash",
      health_damage: 3790,
      armor_damage: 1741,
    });
    assert.deepEqual(
      store.log.map((entry) => entry.detail),
      [
        `Bash · ${(3790).toLocaleString()} health, ${(1741).toLocaleString()} armor`,
        "Charge · 500 health",
        "Sword Strike · 120 health, 20 armor",
      ],
    );
  });
});

describe("combat live damage display helpers", () => {
  it("formats health/armor damage without dropping either component", () => {
    assert.equal(formatDamageAmount(171, 171), "171 health, 171 armor");
    assert.equal(formatDamageAmount(144, 0), "144 health");
    assert.equal(formatDamageAmount(0, 12), "12 armor");
    assert.equal(formatDamageAmount(0, 0), "0 damage");
  });

  it("distinguishes a quiet live session from a not-yet-started stream", () => {
    const notStarted = liveDamageEmptyMessage(false);
    const quiet = liveDamageEmptyMessage(true);
    assert.notEqual(notStarted, quiet);
    assert.ok(
      quiet.includes("a quiet chat log is not proof of no damage"),
      "a quiet log must not be read as no damage",
    );
    assert.ok(notStarted.includes("while chat log watching is on"));
    assert.ok(
      notStarted.toLowerCase().includes("damage taken is not saved to history"),
    );
    assert.ok(
      !notStarted.toLowerCase().includes("saved history"),
      "must not imply saved history exists",
    );
    assert.ok(
      !notStarted.toLowerCase().includes("not loaded"),
      "must not describe saved history as simply not loaded",
    );
    assert.ok(!notStarted.includes("turn on chat log watching"));
    assert.ok(!notStarted.includes("past hits are not loaded"));
  });

  it("labels the scope as live-only non-fatal incoming player damage", () => {
    assert.ok(LIVE_DAMAGE_SCOPE_NOTE.includes("Non-fatal hits on you only"));
    assert.ok(LIVE_DAMAGE_SCOPE_NOTE.includes("Not saved"));
    assert.ok(
      LIVE_DAMAGE_SCOPE_NOTE.includes(
        "cleared on Reset session, character switch, or restart",
      ),
    );
    assert.ok(
      LIVE_DAMAGE_SCOPE_NOTE.includes(
        "Damage you deal is shown only as the killing blow in the event log",
      ),
    );
    assert.ok(
      !LIVE_DAMAGE_SCOPE_NOTE.includes(
        "Damage you deal to enemies is not tracked",
      ),
    );
  });

  it("qualifies the window as since chat log watching started, not app start", () => {
    assert.ok(
      LIVE_DAMAGE_SCOPE_NOTE.includes("since chat log watching started"),
    );
    assert.ok(
      LIVE_DAMAGE_SCOPE_NOTE.includes(
        "earlier combat lines from today may appear",
      ),
    );
    const copy = [
      LIVE_DAMAGE_SCOPE_NOTE,
      liveDamageEmptyMessage(true),
      liveDamageEmptyMessage(false),
    ];
    for (const text of copy) {
      assert.ok(!text.includes("since app start"));
      assert.ok(!text.includes("app start"));
    }
  });

  it("labels the panel as non-fatal and points fatal blows to Recent deaths", () => {
    const quiet = liveDamageEmptyMessage(true);
    const notStarted = liveDamageEmptyMessage(false);
    assert.ok(LIVE_DAMAGE_SCOPE_NOTE.includes("Non-fatal hits"));
    assert.ok(
      LIVE_DAMAGE_SCOPE_NOTE.includes(
        "Fatal blows are listed under Recent deaths, not here",
      ),
    );
    assert.ok(quiet.includes("non-fatal"));
    assert.ok(quiet.includes("Fatal blows are listed under Recent deaths"));
    assert.ok(notStarted.includes("non-fatal"));
  });

  it("keeps developer jargon out of exported UI copy", () => {
    const copy = [
      LIVE_DAMAGE_SCOPE_NOTE,
      liveDamageEmptyMessage(true),
      liveDamageEmptyMessage(false),
    ]
      .join("\n")
      .toLowerCase();
    const banned = [
      "receipt",
      "attribution",
      "attributed",
      "lootless",
      "veto",
      "vetoed",
      "corpse",
      "identity",
      "window",
      "backfill",
      "backfilled",
      "persisted",
      "parsed",
      "chat.log",
      "tailing",
    ];
    for (const term of banned) {
      assert.ok(
        !copy.includes(term),
        `visible copy must not contain "${term}"`,
      );
    }
  });
});
