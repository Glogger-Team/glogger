/**
 * Regression pins for per-identity cache eviction: ability-history backfill
 * remembers a bounded set of character/server identities, and the death
 * damage-source cache resets on identity transition and evicts oldest entries.
 * Run: `node --test src/composables/identityCacheEviction.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { createPinia, setActivePinia } from "pinia";
import {
  ensureAbilityHistory,
  lastError,
  MAX_REMEMBERED_IDENTITIES,
  scanning,
} from "./useAbilityHistoryBackfill.ts";
import {
  MAX_DAMAGE_SOURCE_CACHE_ENTRIES,
  useDeathStore,
  type DeathDamageSource,
} from "../stores/deathStore.ts";

type Invoke = (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;

const scope = globalThis as unknown as Record<string, unknown>;

function installFakeInvoke(invoke: Invoke) {
  const existingWindow = (scope.window as Record<string, unknown>) ?? {};
  scope.window = {
    ...existingWindow,
    __TAURI_INTERNALS__: { invoke },
  };
}

const BACKFILL_RESULT = {
  files_scanned: 1,
  files_skipped: 0,
  poops_recorded: 0,
  self_milks_recorded: 0,
  milked_by_recorded: 0,
};

function makeDamageSource(deathId: number, id: number): DeathDamageSource {
  return {
    id,
    death_id: deathId,
    event_order: 0,
    timestamp: "2026-01-01 00:00:00",
    attacker_name: "Killer",
    attacker_entity_id: null,
    ability_name: "Smash",
    health_damage: 10,
    armor_damage: 0,
    is_crit: false,
  };
}

describe("ability history backfill identity cache", () => {
  it("caps settled state when every remembered slot is in flight", async () => {
    const releases: Array<() => void> = [];
    let invokeCount = 0;
    let gateCalls = true;
    installFakeInvoke(async (cmd) => {
      assert.equal(cmd, "backfill_ability_history");
      invokeCount++;
      if (gateCalls) {
        const { promise, resolve } = Promise.withResolvers<void>();
        releases.push(resolve);
        await promise;
      }
      return BACKFILL_RESULT;
    });
    lastError.value = null;
    const identity = (index: number) => `Concurrent${index}`;

    const scans: Promise<void>[] = [];
    for (let i = 0; i < MAX_REMEMBERED_IDENTITIES; i++) {
      scans.push(ensureAbilityHistory(identity(i), "Server"));
    }
    // Every scan is in flight; a repeat request for one identity is dropped.
    const repeat = ensureAbilityHistory(identity(0), "Server");
    assert.equal(invokeCount, MAX_REMEMBERED_IDENTITIES);
    // A distinct identity beyond the cap starts without overflowing active work.
    const overflow = ensureAbilityHistory(
      identity(MAX_REMEMBERED_IDENTITIES),
      "Server",
    );
    assert.equal(invokeCount, MAX_REMEMBERED_IDENTITIES + 1);

    gateCalls = false;
    for (let i = 0; i < MAX_REMEMBERED_IDENTITIES; i++) {
      releases[i]();
      await scans[i];
    }
    releases[MAX_REMEMBERED_IDENTITIES]();
    await Promise.all([repeat, overflow]);

    // Settled states are capped to the newest MAX identities: the oldest is
    // evicted, while the newest and in-flight guards remain intact.
    const before = invokeCount;
    await ensureAbilityHistory(identity(0), "Server");
    assert.equal(
      invokeCount,
      before + 1,
      "the oldest settled identity should restart after eviction",
    );
    await ensureAbilityHistory(identity(MAX_REMEMBERED_IDENTITIES), "Server");
    assert.equal(
      invokeCount,
      before + 1,
      "the newest settled identity stays remembered",
    );
  });

  it("preserves the one-retry-then-success semantics for a failing identity", async () => {
    // preservation lock: a failure retries once and success stops rescans.
    let invokeCount = 0;
    let shouldFail = true;
    installFakeInvoke(async (cmd) => {
      assert.equal(cmd, "backfill_ability_history");
      invokeCount++;
      if (shouldFail) throw new Error("archive unavailable");
      return BACKFILL_RESULT;
    });
    lastError.value = null;

    await ensureAbilityHistory("RetryChar", "RetryServer");
    assert.equal(invokeCount, 1);
    assert.match(String(lastError.value), /archive unavailable/);
    assert.equal(scanning.value, false);

    shouldFail = false;
    await ensureAbilityHistory("RetryChar", "RetryServer");
    assert.equal(invokeCount, 2);
    assert.equal(lastError.value, null);

    await ensureAbilityHistory("RetryChar", "RetryServer");
    assert.equal(invokeCount, 2, "a completed identity must not rescan");
  });

  it("caps a persistently failing identity at two attempts", async () => {
    // mutant-killing: relaxing the attempt cap lets a third trigger rescan a
    // persistently failing identity.
    let invokeCount = 0;
    installFakeInvoke(async (cmd) => {
      assert.equal(cmd, "backfill_ability_history");
      invokeCount++;
      throw new Error("archive unavailable");
    });
    lastError.value = null;

    await ensureAbilityHistory("FailTwice", "FailServer");
    await ensureAbilityHistory("FailTwice", "FailServer");
    assert.equal(invokeCount, 2);
    assert.match(String(lastError.value), /archive unavailable/);
    assert.equal(scanning.value, false);

    await ensureAbilityHistory("FailTwice", "FailServer");
    assert.equal(
      invokeCount,
      2,
      "a persistently failing identity must stop after MAX_ATTEMPTS",
    );
    assert.match(String(lastError.value), /archive unavailable/);
  });

  it("evicts the least-recently-used identity once the bound is full", async () => {
    let invokeCount = 0;
    installFakeInvoke(async () => {
      invokeCount++;
      return BACKFILL_RESULT;
    });
    lastError.value = null;

    await ensureAbilityHistory("LRUOld", "Server");
    assert.equal(invokeCount, 1);
    for (let i = 0; i < MAX_REMEMBERED_IDENTITIES - 1; i++) {
      await ensureAbilityHistory(`LRUFill${i}`, "Server");
    }
    // Cache is full with LRUOld as the oldest entry; touching it keeps it.
    await ensureAbilityHistory("LRUOld", "Server");
    const countBeforeOverflow = invokeCount;
    assert.equal(
      countBeforeOverflow,
      MAX_REMEMBERED_IDENTITIES,
      "cache hits must not rescan",
    );

    await ensureAbilityHistory("LRUNew", "Server");
    assert.equal(invokeCount, countBeforeOverflow + 1);
    // LRUOld was refreshed, so the next-oldest identity is evicted instead.
    await ensureAbilityHistory("LRUOld", "Server");
    assert.equal(invokeCount, countBeforeOverflow + 1);
    await ensureAbilityHistory("LRUFill0", "Server");
    assert.equal(
      invokeCount,
      countBeforeOverflow + 2,
      "the oldest inactive identity should be rescanned after eviction",
    );
    await ensureAbilityHistory("LRUNew", "Server");
    assert.equal(
      invokeCount,
      countBeforeOverflow + 2,
      "the newest identity stays remembered",
    );
  });
});

describe("death damage-source cache", () => {
  it("clears cached damage sources and rows on per-character reset", async () => {
    let invokeCount = 0;
    installFakeInvoke(async (cmd, args) => {
      assert.equal(cmd, "get_death_damage_sources");
      invokeCount++;
      return [makeDamageSource(Number(args?.deathId), invokeCount)];
    });
    setActivePinia(createPinia());
    const store = useDeathStore();

    await store.loadDamageSources(7);
    assert.equal(invokeCount, 1);
    const cached = await store.loadDamageSources(7);
    assert.equal(cached.length, 1);
    assert.equal(invokeCount, 1);
    store.loaded = true;
    const generationBefore = store.deathsGeneration;

    store.resetForCharacter();
    assert.deepEqual(store.damageSourcesCache, {});
    assert.deepEqual(store.deaths, []);
    assert.equal(store.loaded, false);
    assert.equal(store.deathsGeneration, generationBefore + 1);

    await store.loadDamageSources(7);
    assert.equal(invokeCount, 2);
  });

  it("does not repopulate the cache or return rows from an in-flight load after reset", async () => {
    // mutant-killing: skipping the generation guard on return (cache-only
    // check) lets the previous character's rows reach the caller.
    const { promise: gate, resolve: release } = Promise.withResolvers<void>();
    let invokeCount = 0;
    installFakeInvoke(async (cmd, args) => {
      assert.equal(cmd, "get_death_damage_sources");
      invokeCount++;
      await gate;
      return [makeDamageSource(Number(args?.deathId), invokeCount)];
    });
    setActivePinia(createPinia());
    const store = useDeathStore();

    const pending = store.loadDamageSources(9);
    assert.equal(invokeCount, 1);
    store.resetForCharacter();
    release();
    const rows = await pending;
    assert.deepEqual(rows, []);
    assert.deepEqual(store.damageSourcesCache, {});

    const fresh = await store.loadDamageSources(9);
    assert.equal(invokeCount, 2);
    assert.equal(fresh.length, 1);
  });

  it("drops an in-flight load that resolves after the new identity loaded the same death", async () => {
    // mutant-killing: removing the generation guard on return/cache lets the
    // previous character's late response overwrite the new identity's rows.
    const { promise: gate, resolve: release } = Promise.withResolvers<void>();
    let invokeCount = 0;
    installFakeInvoke(async (cmd, args) => {
      assert.equal(cmd, "get_death_damage_sources");
      const call = ++invokeCount;
      if (call === 1) {
        await gate;
      }
      return [makeDamageSource(Number(args?.deathId), call)];
    });
    setActivePinia(createPinia());
    const store = useDeathStore();

    const stalePending = store.loadDamageSources(5);
    store.resetForCharacter();
    const fresh = await store.loadDamageSources(5);
    assert.equal(fresh.length, 1);
    assert.equal(fresh[0].id, 2);
    assert.equal(store.damageSourcesCache[5][0].id, 2);

    release();
    const stale = await stalePending;
    assert.deepEqual(stale, []);
    assert.equal(store.damageSourcesCache[5][0].id, 2);
  });

  it("evicts the least-recently-used death once the cache is full", async () => {
    let invokeCount = 0;
    installFakeInvoke(async (cmd, args) => {
      assert.equal(cmd, "get_death_damage_sources");
      invokeCount++;
      return [makeDamageSource(Number(args?.deathId), invokeCount)];
    });
    setActivePinia(createPinia());
    const store = useDeathStore();

    for (
      let deathId = 1;
      deathId <= MAX_DAMAGE_SOURCE_CACHE_ENTRIES;
      deathId++
    ) {
      await store.loadDamageSources(deathId);
    }
    assert.equal(
      Object.keys(store.damageSourcesCache).length,
      MAX_DAMAGE_SOURCE_CACHE_ENTRIES,
    );

    // Refresh death 1 so death 2 becomes the oldest cached entry.
    await store.loadDamageSources(1);
    assert.equal(invokeCount, MAX_DAMAGE_SOURCE_CACHE_ENTRIES);

    await store.loadDamageSources(MAX_DAMAGE_SOURCE_CACHE_ENTRIES + 1);
    assert.equal(invokeCount, MAX_DAMAGE_SOURCE_CACHE_ENTRIES + 1);
    assert.equal(1 in store.damageSourcesCache, true);
    assert.equal(2 in store.damageSourcesCache, false);
    assert.equal(
      Object.keys(store.damageSourcesCache).length,
      MAX_DAMAGE_SOURCE_CACHE_ENTRIES,
    );
  });
});
