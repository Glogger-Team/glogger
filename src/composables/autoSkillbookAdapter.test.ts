/**
 * Regression pins for the auto-skillbook adapter (mapping + listener/retry
 * wiring around the pure scheduler).
 * Run: node --test src/composables/autoSkillbookAdapter.test.ts
 */
// @ts-ignore: no @types/node on purpose (see statehelmPlannerLogic.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose (see statehelmPlannerLogic.test.ts)
import assert from "node:assert/strict";
import {
  clearListenerRetryTimer,
  collectSkillWatchInputs,
  createSkillsListenerAdapter,
  dispatchSchedulerInput,
  enabledRuleConditionValues,
  isSkillsDomainUpdate,
  loadKnownAbilityKeys,
  loadOwnedItemNames,
  loadTrainedSkillInputs,
  mapAbilityKeys,
  mapFutureSkills,
  mapTrainedSkills,
  type AutoWatchTimerDeps,
  type AutoWatchTimerState,
} from "./autoSkillbookAdapter.ts";
import {
  createSchedulerState,
  REBUILD_DEBOUNCE_MS,
  type SchedulerAction,
} from "./autoSkillbookScheduler.ts";
import type { WatchRule } from "../types/database";

function scheduleDelay(action: SchedulerAction | undefined): number {
  assert.equal(action?.type, "schedule");
  if (action?.type !== "schedule") throw new Error("expected schedule action");
  return action.delayMs;
}

function createInvoke(handler: (cmd: string, args?: unknown) => unknown) {
  const calls: Array<{ cmd: string; args?: unknown }> = [];
  async function invoke<T>(cmd: string, args?: unknown): Promise<T> {
    calls.push({ cmd, args });
    return (await handler(cmd, args)) as T;
  }
  return { calls, invoke };
}

function createTimerHarness() {
  let now = 0;
  let nextId = 1;
  const timers = new Map<number, { cb: () => void; at: number }>();
  const scheduled: Array<{ id: number; delayMs: number; at: number }> = [];
  const cleared: number[] = [];
  const rebuildFires: boolean[] = [];
  let onListenerTimer: () => void = () => {};

  const deps: AutoWatchTimerDeps = {
    setTimeoutFn: (cb, delayMs) => {
      const id = nextId++;
      const at = now + delayMs;
      timers.set(id, { cb, at });
      scheduled.push({ id, delayMs, at });
      return id;
    },
    clearTimeoutFn: (handle) => {
      if (handle === undefined) return;
      if (timers.delete(handle)) cleared.push(handle);
    },
    onRebuildTimer: (fromBackoff) => {
      rebuildFires.push(fromBackoff);
    },
    onListenerRetryTimer: () => {
      onListenerTimer();
    },
  };

  return {
    deps,
    scheduled,
    cleared,
    rebuildFires,
    now: () => now,
    setListenerTimerHandler(fn: () => void) {
      onListenerTimer = fn;
    },
    fireNext() {
      let targetId: number | undefined;
      let target: { cb: () => void; at: number } | undefined;
      for (const [id, timer] of timers) {
        if (!target || timer.at < target.at) {
          targetId = id;
          target = timer;
        }
      }
      if (targetId === undefined || !target) return false;
      timers.delete(targetId);
      now = target.at;
      target.cb();
      return true;
    },
  };
}

async function flushMicrotasks() {
  for (let i = 0; i < 6; i++) await Promise.resolve();
}

function createAdapterHarness() {
  const timers = createTimerHarness();
  const state: AutoWatchTimerState = {
    scheduler: createSchedulerState(),
    rebuildTimerFromBackoff: false,
  };
  const install = { listenerInstalled: false, listenerAttaching: false };
  let watchersInstalled = false;
  let failAttempts = 0;
  let deferNext = false;
  let listenCalls = 0;
  let listenEvent = "";
  let scheduleRebuildCalls = 0;
  const handlers: Array<(event: { payload: string[] }) => void> = [];
  const deferred: Array<() => void> = [];
  const errors: string[] = [];

  async function listen<T>(
    event: string,
    handler: (event: { payload: T }) => void,
  ): Promise<void> {
    listenCalls++;
    listenEvent = event;
    const register = () => {
      if (failAttempts > 0) {
        failAttempts--;
        throw new Error("attach failed");
      }
      // Test fake: the adapter attaches with payload T = string[].
      handlers.push(
        handler as unknown as (event: { payload: string[] }) => void,
      );
    };
    if (deferNext) {
      deferNext = false;
      const { promise, resolve, reject } = Promise.withResolvers<void>();
      deferred.push(() => {
        try {
          register();
          resolve();
        } catch (e) {
          reject(e);
        }
      });
      return promise;
    }
    await Promise.resolve();
    register();
  }

  const controller = createSkillsListenerAdapter(install, {
    listen,
    dispatch: (input) => dispatchSchedulerInput(state, input, timers.deps),
    scheduleRebuild: () => {
      scheduleRebuildCalls++;
    },
    isLateAttach: () => watchersInstalled,
    clearListenerRetryTimer: () => clearListenerRetryTimer(state, timers.deps),
    logError: (message, error) => {
      errors.push(`${message} ${String(error)}`);
    },
    now: () => timers.now(),
  });
  timers.setListenerTimerHandler(() => {
    void controller.ensureSkillsListener();
  });

  return {
    controller,
    state,
    install,
    timers,
    handlers,
    errors,
    scheduled: timers.scheduled,
    cleared: timers.cleared,
    rebuildFires: timers.rebuildFires,
    get listenCalls() {
      return listenCalls;
    },
    get listenEvent() {
      return listenEvent;
    },
    get scheduleRebuildCalls() {
      return scheduleRebuildCalls;
    },
    setWatchersInstalled(value: boolean) {
      watchersInstalled = value;
    },
    setFailAttempts(value: number) {
      failAttempts = value;
    },
    deferNextListen() {
      deferNext = true;
    },
    completeDeferredListen() {
      const fn = deferred.shift();
      if (fn) fn();
    },
  };
}

const identity = { characterName: "Tester", serverName: "Aldebaran" };

describe("auto-skillbook adapter mappings", () => {
  it("maps live skills with their current level as non-future inputs", () => {
    const mapped = mapTrainedSkills([
      {
        skill_id: 1,
        skill_name: "Cooking",
        level: 12,
        base_level: 4,
        bonus_levels: 8,
        xp: 0,
        tnl: 100,
        max_level: 80,
        last_confirmed_at: "",
        source: "log",
      },
      {
        skill_id: 2,
        skill_name: "Fishing",
        level: 0,
        base_level: 0,
        bonus_levels: 0,
        xp: 0,
        tnl: 100,
        max_level: 80,
        last_confirmed_at: "",
        source: "snapshot",
      },
    ]);
    assert.deepEqual(mapped, [
      { skill: "Cooking", level: 12, explicit_future: false },
      { skill: "Fishing", level: 0, explicit_future: false },
    ]);
  });

  it("maps future picks at level 0 with explicit_future true", () => {
    assert.deepEqual(mapFutureSkills(["Cooking", "Swordsmanship"]), [
      { skill: "Cooking", level: 0, explicit_future: true },
      { skill: "Swordsmanship", level: 0, explicit_future: true },
    ]);
    assert.deepEqual(mapFutureSkills([]), []);
  });

  it("loadTrainedSkillInputs skips IPC without identity and maps live invoke rows", async () => {
    const { calls, invoke } = createInvoke((cmd) => {
      assert.equal(cmd, "get_game_state_skills");
      return [
        {
          skill_id: 1,
          skill_name: "Cooking",
          level: 12,
          base_level: 4,
          bonus_levels: 8,
          xp: 0,
          tnl: 100,
          max_level: 80,
          last_confirmed_at: "",
          source: "log",
        },
      ];
    });
    assert.deepEqual(await loadTrainedSkillInputs(null, invoke), []);
    assert.deepEqual(calls, []);

    assert.deepEqual(await loadTrainedSkillInputs(identity, invoke), [
      { skill: "Cooking", level: 12, explicit_future: false },
    ]);
    assert.deepEqual(calls, [{ cmd: "get_game_state_skills", args: identity }]);
  });

  it("collectSkillWatchInputs feeds trained skills then future picks at level 0", async () => {
    const { calls, invoke } = createInvoke((cmd) => {
      assert.equal(cmd, "get_game_state_skills");
      return [
        {
          skill_id: 1,
          skill_name: "Cooking",
          level: 12,
          base_level: 4,
          bonus_levels: 8,
          xp: 0,
          tnl: 100,
          max_level: 80,
          last_confirmed_at: "",
          source: "log",
        },
      ];
    });

    assert.deepEqual(
      await collectSkillWatchInputs(identity, invoke, [
        "Fishing",
        "Swordsmanship",
      ]),
      [
        { skill: "Cooking", level: 12, explicit_future: false },
        { skill: "Fishing", level: 0, explicit_future: true },
        { skill: "Swordsmanship", level: 0, explicit_future: true },
      ],
    );
    assert.deepEqual(calls, [{ cmd: "get_game_state_skills", args: identity }]);

    const noIdentity = createInvoke(() => {
      throw new Error("must not call IPC without identity");
    });
    assert.deepEqual(
      await collectSkillWatchInputs(null, noIdentity.invoke, ["Fishing"]),
      [{ skill: "Fishing", level: 0, explicit_future: true }],
    );
    assert.deepEqual(noIdentity.calls, []);
  });

  it("loadKnownAbilityKeys uses the latest snapshot (index 0, not max id)", async () => {
    const { calls, invoke } = createInvoke((cmd, args) => {
      if (cmd === "get_character_snapshots") {
        return [
          { id: 2, timestamp: "2026-12-02T00:00:00Z" },
          { id: 99, timestamp: "2026-12-01T00:00:00Z" },
        ];
      }
      if (cmd === "get_snapshot_skill_abilities") {
        assert.deepEqual(args, { snapshotId: 2 });
        return [
          { skill_name: "Cooking", ability_key: "Cooking_Stew" },
          { skill_name: "Cooking", ability_key: "Cooking_Bread" },
        ];
      }
      throw new Error(`unexpected command ${cmd}`);
    });

    assert.deepEqual(await loadKnownAbilityKeys(null, invoke), []);
    assert.deepEqual(calls, []);

    assert.deepEqual(await loadKnownAbilityKeys(identity, invoke), [
      "Cooking_Stew",
      "Cooking_Bread",
    ]);
    assert.deepEqual(calls, [
      {
        cmd: "get_character_snapshots",
        args: { characterName: "Tester", serverName: "Aldebaran" },
      },
      { cmd: "get_snapshot_skill_abilities", args: { snapshotId: 2 } },
    ]);
  });

  it("loadKnownAbilityKeys returns empty without fetching abilities when no report exists", async () => {
    const { calls, invoke } = createInvoke(() => []);
    assert.deepEqual(await loadKnownAbilityKeys(identity, invoke), []);
    assert.deepEqual(
      calls.map((c) => c.cmd),
      ["get_character_snapshots"],
    );
  });

  it("loadOwnedItemNames concatenates inventory then storage names", async () => {
    const { calls, invoke } = createInvoke((cmd) => {
      if (cmd === "get_game_state_inventory") {
        return [{ item_name: "Stew Book" }, { item_name: "Ring of Hope" }];
      }
      if (cmd === "get_game_state_storage") {
        return [{ item_name: "Stew Book" }, { item_name: "Bread Book" }];
      }
      throw new Error(`unexpected command ${cmd}`);
    });

    assert.deepEqual(await loadOwnedItemNames(null, invoke), []);
    assert.deepEqual(calls, []);

    assert.deepEqual(await loadOwnedItemNames(identity, invoke), [
      "Stew Book",
      "Ring of Hope",
      "Stew Book",
      "Bread Book",
    ]);
    assert.deepEqual(calls, [
      { cmd: "get_game_state_inventory", args: identity },
      { cmd: "get_game_state_storage", args: identity },
    ]);
    assert.deepEqual(calls[0].args, {
      characterName: "Tester",
      serverName: "Aldebaran",
    });
    assert.deepEqual(calls[1].args, {
      characterName: "Tester",
      serverName: "Aldebaran",
    });
  });

  it("maps ability keys directly", () => {
    assert.deepEqual(
      mapAbilityKeys([
        { skill_name: "A", ability_key: "A_One" },
        { skill_name: "B", ability_key: "B_Two" },
      ]),
      ["A_One", "B_Two"],
    );
  });

  it("existingNames dedupe includes only enabled rules' condition values", () => {
    const rules: WatchRule[] = [
      {
        id: 1,
        name: "enabled",
        enabled: true,
        channels: null,
        match_mode: "All",
        conditions: [
          { type: "ContainsText", value: "Book A" },
          { type: "ContainsItemLink", value: "Book B" },
        ],
        notify: { sound: false, toast: false, highlight: false },
        source: null,
      },
      {
        id: 2,
        name: "disabled",
        enabled: false,
        channels: null,
        match_mode: "All",
        conditions: [{ type: "ContainsText", value: "Disabled Book" }],
        notify: { sound: false, toast: false, highlight: false },
        source: null,
      },
    ];
    assert.deepEqual(enabledRuleConditionValues(rules), ["Book A", "Book B"]);
  });

  it("isSkillsDomainUpdate matches only the exact skills domain", () => {
    assert.equal(isSkillsDomainUpdate(["skills"]), true);
    assert.equal(isSkillsDomainUpdate(["inventory", "skills"]), true);
    assert.equal(isSkillsDomainUpdate(["skill"]), false);
    assert.equal(isSkillsDomainUpdate(["inventory"]), false);
    assert.equal(isSkillsDomainUpdate([]), false);
  });
});

describe("auto-skillbook scheduler timer wiring", () => {
  it("reschedules an armed rebuild timer by clearing the prior handle and returns actions", () => {
    const timers = createTimerHarness();
    const state: AutoWatchTimerState = {
      scheduler: createSchedulerState(),
      rebuildTimerFromBackoff: false,
    };

    const first = dispatchSchedulerInput(
      state,
      { type: "tick", now: 1000 },
      timers.deps,
    );
    assert.equal(scheduleDelay(first[0]), REBUILD_DEBOUNCE_MS);
    const firstHandle = state.rebuildTimer;
    assert.notEqual(firstHandle, undefined);

    const second = dispatchSchedulerInput(
      state,
      { type: "tick", now: 1100 },
      timers.deps,
    );
    assert.equal(scheduleDelay(second[0]), REBUILD_DEBOUNCE_MS);
    assert.equal(timers.scheduled.length, 2);
    assert.equal(timers.cleared.includes(firstHandle as number), true);
    assert.equal(state.rebuildTimer, timers.scheduled[1].id);
  });

  it("reschedules an armed listener retry timer by clearing the prior handle", () => {
    const timers = createTimerHarness();
    const state: AutoWatchTimerState = {
      scheduler: createSchedulerState(),
      rebuildTimerFromBackoff: false,
    };

    const first = dispatchSchedulerInput(
      state,
      { type: "listenerAttachResult", ok: false, lateAttach: false, now: 1000 },
      timers.deps,
    );
    assert.equal(scheduleDelay(first[0]), 1000);
    const firstHandle = state.listenerRetryTimer;
    assert.notEqual(firstHandle, undefined);

    const second = dispatchSchedulerInput(
      state,
      { type: "listenerAttachResult", ok: false, lateAttach: false, now: 2000 },
      timers.deps,
    );
    assert.equal(scheduleDelay(second[0]), 2000);
    assert.equal(timers.scheduled.length, 2);
    assert.equal(timers.cleared.includes(firstHandle as number), true);
    assert.equal(state.listenerRetryTimer, timers.scheduled[1].id);
  });

  it("carries failure backoff fromBackoff=true through the rebuild timer", () => {
    const timers = createTimerHarness();
    const state: AutoWatchTimerState = {
      scheduler: createSchedulerState(),
      rebuildTimerFromBackoff: false,
    };

    const started = dispatchSchedulerInput(
      state,
      { type: "rebuildStart", now: 1000 },
      timers.deps,
    );
    assert.deepEqual(started, [{ type: "rebuild" }]);

    const failed = dispatchSchedulerInput(
      state,
      { type: "rebuildFailure", now: 1100 },
      timers.deps,
    );
    assert.equal(scheduleDelay(failed[0]), REBUILD_DEBOUNCE_MS);
    assert.equal(state.rebuildTimerFromBackoff, true);
    assert.notEqual(state.rebuildTimer, undefined);

    assert.equal(timers.fireNext(), true);
    assert.deepEqual(timers.rebuildFires, [true]);
    assert.equal(state.rebuildTimerFromBackoff, false);
    assert.equal(state.rebuildTimer, undefined);
  });
});

describe("auto-skillbook listener and retry wiring", () => {
  it("unwraps game-state-updated payloads and rebuilds only for the skills domain", async () => {
    const h = createAdapterHarness();
    await h.controller.ensureSkillsListener();

    assert.equal(h.listenCalls, 1);
    assert.equal(h.listenEvent, "game-state-updated");
    assert.equal(h.install.listenerInstalled, true);
    assert.equal(h.install.listenerAttaching, false);
    assert.equal(h.handlers.length, 1);
    assert.equal(h.scheduled.length, 0, "normal attach schedules no timer");

    h.handlers[0]({ payload: ["inventory"] });
    h.handlers[0]({ payload: ["skill"] });
    assert.equal(h.scheduleRebuildCalls, 0);

    h.handlers[0]({ payload: ["skills", "inventory"] });
    assert.equal(h.scheduleRebuildCalls, 1);
  });

  it("does not attach a second listener while attaching or after installed", async () => {
    const h = createAdapterHarness();
    h.deferNextListen();

    const first = h.controller.ensureSkillsListener();
    await Promise.resolve();
    assert.equal(h.install.listenerAttaching, true);
    assert.equal(h.listenCalls, 1);

    await h.controller.ensureSkillsListener();
    assert.equal(h.listenCalls, 1, "in-flight attach must block a duplicate");

    h.completeDeferredListen();
    await first;
    assert.equal(h.install.listenerInstalled, true);
    assert.equal(h.handlers.length, 1);

    await h.controller.ensureSkillsListener();
    assert.equal(h.listenCalls, 1, "installed listener must not re-attach");
    assert.equal(h.handlers.length, 1);
  });

  it("failed attach schedules bounded listener retries that re-attempt attach", async () => {
    const h = createAdapterHarness();
    h.setFailAttempts(10);
    await h.controller.ensureSkillsListener();

    assert.equal(h.install.listenerInstalled, false);
    assert.equal(h.install.listenerAttaching, false);
    assert.equal(h.scheduled.length, 1);
    assert.equal(h.scheduled[0].delayMs, 1000);
    assert.notEqual(h.state.listenerRetryTimer, undefined);
    assert.equal(h.errors.length, 1);

    for (let i = 0; i < 3; i++) {
      assert.equal(h.timers.fireNext(), true);
      await flushMicrotasks();
    }

    assert.equal(h.listenCalls, 4, "initial attempt plus three retries");
    assert.deepEqual(
      h.scheduled.map((s) => s.delayMs),
      [1000, 2000, 4000],
    );
    assert.equal(h.state.listenerRetryTimer, undefined);
    assert.equal(h.state.scheduler.listenerRetryCount, 3);
    assert.equal(h.errors.length, 4);

    assert.equal(h.timers.fireNext(), false, "no timer after cap");
  });

  it("late attach success clears an armed retry timer and schedules a catch-up rebuild", async () => {
    const h = createAdapterHarness();
    h.setFailAttempts(1);
    await h.controller.ensureSkillsListener();
    assert.equal(h.state.scheduler.listenerRetryCount, 1);
    assert.equal(h.scheduled.length, 1);
    const retryTimer = h.state.listenerRetryTimer;
    assert.notEqual(retryTimer, undefined);

    h.setWatchersInstalled(true);
    await h.controller.ensureSkillsListener();

    assert.equal(h.install.listenerInstalled, true);
    assert.equal(h.handlers.length, 1);
    assert.equal(h.state.listenerRetryTimer, undefined);
    assert.equal(
      h.cleared.includes(retryTimer as number),
      true,
      "success must clear the armed retry timer",
    );
    const rebuildTimer = h.state.rebuildTimer;
    assert.notEqual(rebuildTimer, undefined);
    const lastScheduled = h.scheduled[h.scheduled.length - 1];
    assert.equal(lastScheduled.delayMs, REBUILD_DEBOUNCE_MS);

    assert.equal(h.timers.fireNext(), true);
    assert.deepEqual(h.rebuildFires, [false]);
    assert.equal(h.state.rebuildTimer, undefined);
  });
});
