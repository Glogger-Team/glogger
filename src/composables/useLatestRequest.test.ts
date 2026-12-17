/**
 * Regression pins for useLatestRequest: supersession, guarded
 * install/catch/finally, owned loading/error state, independent controllers,
 * invalidate() semantics, and error surfacing.
 * Run: `node --test src/composables/useLatestRequest.test.ts`
 */
// @ts-ignore: no @types/node on purpose (see src/composables/useZoneKeys.test.ts)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { ref } from "vue";
import { useLatestRequest, type RequestGuard } from "./useLatestRequest.ts";

function deferred<T>() {
  const { promise, resolve, reject } = Promise.withResolvers<T>();
  return { promise, resolve, reject };
}

describe("useLatestRequest", () => {
  it("installs the payload and clears loading on success", async () => {
    const request = useLatestRequest();
    const target = ref("initial");
    let guard!: RequestGuard;
    let loadingDuringTask = false;
    let installed = false;

    const runPromise = request.run(async (req) => {
      guard = req;
      loadingDuringTask = request.loading.value;
      assert.equal(req.isCurrent(), true);
      await Promise.resolve();
      installed = req.install(target, "loaded");
    });

    assert.equal(request.loading.value, true);
    await runPromise;

    assert.equal(loadingDuringTask, true);
    assert.equal(installed, true);
    assert.equal(target.value, "loaded");
    assert.equal(request.loading.value, false);
    assert.equal(request.error.value, "");
    assert.equal(guard.isCurrent(), true);
  });

  it("supersedes an earlier request: stale payload and loading state are ignored", async () => {
    const request = useLatestRequest();
    const target = ref("initial");
    const first = deferred<string>();
    const second = deferred<string>();
    let firstGuard!: RequestGuard;
    let secondGuard!: RequestGuard;
    let staleInstallResult: boolean | undefined;

    const firstRun = request.run(async (req) => {
      firstGuard = req;
      const value = await first.promise;
      staleInstallResult = req.install(target, value);
    });
    const secondRun = request.run(async (req) => {
      secondGuard = req;
      const value = await second.promise;
      req.install(target, value);
    });

    assert.equal(firstGuard.isCurrent(), false);
    assert.equal(secondGuard.isCurrent(), true);

    first.resolve("stale");
    await firstRun;
    assert.equal(staleInstallResult, false);
    assert.equal(target.value, "initial", "stale payload must not install");
    assert.equal(
      request.loading.value,
      true,
      "stale finally must not clear a newer request's loading",
    );

    second.resolve("latest");
    await secondRun;
    assert.equal(target.value, "latest");
    assert.equal(request.loading.value, false);
  });

  it("keeps a newer request's clean state when an older request succeeds or fails late", async () => {
    const request = useLatestRequest();
    const target = ref("initial");
    const first = deferred<string>();
    const second = deferred<void>();
    const onErrorCalls: unknown[] = [];

    const firstRun = request.run(
      async (req) => {
        const value = await first.promise;
        req.install(target, value);
      },
      {
        errorPrefix: "First failed",
        onError: (err) => onErrorCalls.push(err),
      },
    );
    const secondRun = request.run(async () => {
      await second.promise;
    });

    second.resolve();
    await secondRun;
    assert.equal(request.error.value, "");
    assert.equal(request.loading.value, false);

    first.reject(new Error("late failure"));
    await firstRun;
    assert.equal(
      request.error.value,
      "",
      "stale rejection must not overwrite the newer request's clean state",
    );
    assert.equal(request.loading.value, false);
    assert.deepEqual(onErrorCalls, []);
  });

  it("a stale rejection does not surface an error, call onError, or clear loading", async () => {
    const request = useLatestRequest();
    const first = deferred<void>();
    const second = deferred<void>();
    const onErrorCalls: unknown[] = [];
    const warnings: unknown[][] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };

    try {
      const firstRun = request.run(
        async () => {
          await first.promise;
        },
        {
          logLabel: "First failed:",
          errorPrefix: "First failed",
          onError: (err) => onErrorCalls.push(err),
        },
      );
      const secondRun = request.run(
        async () => {
          await second.promise;
        },
        { errorPrefix: "Second failed" },
      );

      first.reject(new Error("stale boom"));
      await firstRun;
      assert.equal(request.error.value, "");
      assert.equal(
        request.loading.value,
        true,
        "stale finally must not clear newer loading",
      );
      assert.deepEqual(onErrorCalls, []);
      assert.equal(warnings.length, 1);
      assert.equal(warnings[0][0], "First failed:");
      assert.ok(warnings[0][1] instanceof Error);

      second.reject(new Error("current boom"));
      await secondRun;
      assert.equal(request.error.value, "Second failed: current boom");
      assert.equal(request.loading.value, false);
      assert.deepEqual(onErrorCalls, []);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("a stale success cannot clear an error set by the newer request", async () => {
    const request = useLatestRequest();
    const target = ref("initial");
    const first = deferred<void>();

    const firstRun = request.run(async (req) => {
      await first.promise;
      req.install(target, "stale");
    });

    await request.run(
      async () => {
        throw new Error("newer failure");
      },
      { errorPrefix: "Latest failed" },
    );
    assert.equal(request.error.value, "Latest failed: newer failure");

    first.resolve();
    await firstRun;
    assert.equal(target.value, "initial");
    assert.equal(
      request.error.value,
      "Latest failed: newer failure",
      "stale success must not clear the newer request's error",
    );
    assert.equal(request.loading.value, false);
  });

  it("formats failures with the default message, prefix, and non-Error values", async () => {
    const request = useLatestRequest();

    await request.run(async () => {
      throw new Error("boom");
    });
    assert.equal(request.error.value, "Request failed: boom");
    assert.equal(request.loading.value, false);

    await request.run(
      async () => {
        throw "missing";
      },
      { errorPrefix: "Could not load" },
    );
    assert.equal(request.error.value, "Could not load: missing");

    const target = ref("");
    await request.run(async (req) => {
      req.install(target, "ok");
    });
    assert.equal(request.error.value, "", "a later success clears the error");
    assert.equal(target.value, "ok");
  });

  it("starting a new request clears a prior error", async () => {
    const request = useLatestRequest();

    await request.run(async () => {
      throw new Error("first failure");
    });
    assert.equal(request.error.value, "Request failed: first failure");

    const gate = deferred<void>();
    const rerun = request.run(async () => {
      await gate.promise;
    });
    assert.equal(request.error.value, "", "new run must clear the prior error");
    assert.equal(request.loading.value, true);

    gate.resolve();
    await rerun;
    assert.equal(request.error.value, "");
    assert.equal(request.loading.value, false);
  });

  it("surfaces failures through logLabel, formatError, and onError", async () => {
    const request = useLatestRequest();
    const boom = new Error("boom");
    const warnings: unknown[][] = [];
    const onErrorCalls: unknown[] = [];
    const originalWarn = console.warn;
    console.warn = (...args: unknown[]) => {
      warnings.push(args);
    };

    try {
      await request.run(
        async () => {
          throw boom;
        },
        {
          logLabel: "Load failed:",
          formatError: (err) => `custom:${String(err)}`,
          onError: (err) => onErrorCalls.push(err),
        },
      );
      assert.equal(request.error.value, "custom:Error: boom");
      assert.equal(request.loading.value, false);
      assert.deepEqual(onErrorCalls, [boom]);
      assert.equal(warnings.length, 1);
      assert.equal(warnings[0][0], "Load failed:");
      assert.equal(warnings[0][1], boom);
    } finally {
      console.warn = originalWarn;
    }
  });

  it("invalidate supersedes in-flight requests and clears loading and error", async () => {
    const request = useLatestRequest();
    const target = ref("keep");
    const gate = deferred<string>();
    let guard!: RequestGuard;

    const runPromise = request.run(async (req) => {
      guard = req;
      const value = await gate.promise;
      req.install(target, value);
    });
    assert.equal(request.loading.value, true);
    assert.equal(guard.isCurrent(), true);

    request.invalidate();
    assert.equal(request.loading.value, false);
    assert.equal(request.error.value, "");
    assert.equal(guard.isCurrent(), false);

    gate.resolve("late");
    await runPromise;
    assert.equal(target.value, "keep");
    assert.equal(request.loading.value, false);
    assert.equal(request.error.value, "");

    await request.run(async () => {
      throw new Error("broken");
    });
    assert.equal(request.error.value, "Request failed: broken");
    request.invalidate();
    assert.equal(request.error.value, "");
    assert.equal(request.loading.value, false);
  });

  it("invalidate({ clearLoading: false }) keeps loading but clears errors and stale writes", async () => {
    const request = useLatestRequest();
    const target = ref("keep");
    const gate = deferred<void>();
    let guard!: RequestGuard;

    const runPromise = request.run(async (req) => {
      guard = req;
      await gate.promise;
      req.install(target, "late");
    });
    assert.equal(request.loading.value, true);

    request.invalidate({ clearLoading: false });
    assert.equal(request.loading.value, true);
    assert.equal(request.error.value, "");
    assert.equal(guard.isCurrent(), false);

    gate.resolve();
    await runPromise;
    assert.equal(target.value, "keep");
    assert.equal(
      request.loading.value,
      true,
      "stale finally must not clear loading kept by clearLoading: false",
    );

    await request.run(async () => {});
    assert.equal(request.loading.value, false);
  });

  it("own independent request streams do not supersede each other", async () => {
    const firstController = useLatestRequest();
    const secondController = useLatestRequest();
    const targetA = ref("");
    const targetB = ref("");
    const gateA = deferred<string>();
    const gateB = deferred<string>();
    let guardA!: RequestGuard;
    let guardB!: RequestGuard;

    const runA = firstController.run(async (req) => {
      guardA = req;
      const value = await gateA.promise;
      req.install(targetA, value);
    });
    const runB = secondController.run(async (req) => {
      guardB = req;
      const value = await gateB.promise;
      req.install(targetB, value);
    });

    assert.equal(firstController.loading.value, true);
    assert.equal(secondController.loading.value, true);
    assert.equal(guardA.isCurrent(), true);
    assert.equal(guardB.isCurrent(), true);

    firstController.invalidate();
    assert.equal(firstController.loading.value, false);
    assert.equal(secondController.loading.value, true);
    assert.equal(guardB.isCurrent(), true);

    gateB.resolve("B");
    await runB;
    assert.equal(targetB.value, "B");
    assert.equal(secondController.loading.value, false);

    gateA.resolve("A");
    await runA;
    assert.equal(targetA.value, "");
    assert.equal(firstController.error.value, "");
    assert.equal(secondController.error.value, "");
  });

  it("run supports synchronous tasks with guarded installs", async () => {
    const request = useLatestRequest();
    const target = ref("");
    let loadingDuringTask = false;

    await request.run((req) => {
      loadingDuringTask = request.loading.value;
      req.install(target, "sync");
    });

    assert.equal(loadingDuringTask, true);
    assert.equal(target.value, "sync");
    assert.equal(request.loading.value, false);
    assert.equal(request.error.value, "");
  });
});
