/**
 * Store-level pins for the survey tracker: command dispatch, busy guards,
 * error refs, open-detail coordination, cache refreshes, and event handlers.
 * Run: `node --test src/composables/surveyTrackerStore.test.ts`
 */
// @ts-ignore: no @types/node on purpose (matches the other .test.ts files)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose
import assert from "node:assert/strict";
import { createPinia, setActivePinia } from "pinia";
import { installBackend, type BackendHandler } from "./storeTestHarness.ts";
import type {
  SurveyAnalytics,
  SurveySession,
  SurveySessionDetail,
} from "../stores/surveyTrackerStore.ts";

const { useSurveyTrackerStore } =
  await import("../stores/surveyTrackerStore.ts");

function session(over: Partial<SurveySession> = {}): SurveySession {
  return {
    id: 1,
    character_name: "Alice",
    server_name: "Dreva",
    started_at: "2026-01-01 10:00:00",
    ended_at: null,
    start_trigger: "manual",
    crafted_count: null,
    consumed_count: 0,
    notes: null,
    name: null,
    user_started_at: null,
    user_ended_at: null,
    first_craft_at: null,
    last_craft_at: null,
    first_loot_at: null,
    last_loot_at: null,
    ...over,
  };
}

function analytics(): SurveyAnalytics {
  return {
    zones: [],
    survey_types: [],
    items: [],
    total_sessions: 0,
    total_uses: 0,
    total_basic_uses: 0,
    basic_uses_with_bonus: 0,
    bonus_items_total: 0,
  };
}

function detail(sessionId = 1): SurveySessionDetail {
  return {
    session: session({ id: sessionId }),
    uses: [],
    loot_summary: [],
    economics: {
      cost_total: 0,
      revenue_total: 0,
      bonus_revenue_total: 0,
      profit_total: 0,
      items_priced: 0,
      items_unpriced: 0,
    },
    craft_materials: [],
  };
}

function baseHandlers(
  over: Record<string, BackendHandler> = {},
): Record<string, BackendHandler> {
  return {
    survey_tracker_status: () => ({
      active_session: session({ id: 9 }),
      open_multihit_nodes: [
        {
          node_entity_id: 1,
          survey_use_id: 2,
          map_display_name: "Map",
          opened_at: "2026-01-01 10:00:00",
          last_hit_at: "2026-01-01 10:01:00",
          loot_qty: 1,
        },
      ],
    }),
    survey_tracker_recent_sessions: () => [session()],
    survey_tracker_historical_sessions: () => [],
    survey_tracker_analytics: () => analytics(),
    survey_tracker_session_detail: (args) => detail(Number(args.sessionId)),
    ...over,
  };
}

function freshStore() {
  setActivePinia(createPinia());
  return useSurveyTrackerStore();
}

function cmds(calls: { cmd: string }[]): string[] {
  return calls.map((c) => c.cmd);
}

describe("surveyTrackerStore command caches", () => {
  it("init loads status, recent sessions, and historical rows and derives computed state", async () => {
    const backend = installBackend(baseHandlers());
    const store = freshStore();
    await store.init();

    assert.equal(store.activeSession?.id, 9);
    assert.equal(store.hasActiveSession, true);
    assert.equal(store.openMultihitNodes.length, 1);
    assert.equal(store.recentSessions.length, 1);
    assert.deepEqual(cmds(backend.calls).sort(), [
      "survey_tracker_historical_sessions",
      "survey_tracker_recent_sessions",
      "survey_tracker_status",
    ]);
    const recent = backend.calls.find(
      (c) => c.cmd === "survey_tracker_recent_sessions",
    );
    assert.deepEqual(recent?.args, { limit: 20 });
    const historical = backend.calls.find(
      (c) => c.cmd === "survey_tracker_historical_sessions",
    );
    assert.deepEqual(historical?.args, { limit: 50 });
  });

  it("startSession guards re-entry, dispatches, refreshes, and reports failures", async () => {
    let fail = false;
    const backend = installBackend(
      baseHandlers({
        survey_tracker_start_session: () => {
          if (fail) throw new Error("boom");
          return 7;
        },
      }),
    );
    const store = freshStore();

    store.isBusy = true;
    assert.equal(await store.startSession(), null);
    assert.equal(
      backend.calls.filter((c) => c.cmd === "survey_tracker_start_session")
        .length,
      0,
    );
    store.isBusy = false;

    assert.equal(await store.startSession(), 7);
    assert.equal(store.isBusy, false);
    assert.equal(store.sessionError, null);
    assert.deepEqual(cmds(backend.calls).sort(), [
      "survey_tracker_historical_sessions",
      "survey_tracker_recent_sessions",
      "survey_tracker_start_session",
      "survey_tracker_status",
    ]);

    fail = true;
    backend.calls.length = 0;
    assert.equal(await store.startSession(), null);
    assert.equal(store.sessionError, "Error: boom");
    assert.equal(store.isBusy, false);
    assert.deepEqual(cmds(backend.calls), ["survey_tracker_start_session"]);
  });

  it("endSession refreshes open detail and sets sessionError on failure", async () => {
    let fail = false;
    const backend = installBackend(
      baseHandlers({
        survey_tracker_end_session: () => {
          if (fail) throw new Error("end failed");
          return 9;
        },
      }),
    );
    const store = freshStore();
    store.openDetailSessionId = 9;
    store.openDetail = detail(9);

    assert.equal(await store.endSession(), 9);
    assert.equal(store.isBusy, false);
    assert.equal(store.sessionError, null);
    assert.equal(
      backend.calls.find((c) => c.cmd === "survey_tracker_session_detail")?.args
        .sessionId,
      9,
    );

    fail = true;
    backend.calls.length = 0;
    assert.equal(await store.endSession(), null);
    assert.equal(store.sessionError, "Error: end failed");
    assert.equal(store.isBusy, false);
    assert.deepEqual(cmds(backend.calls), ["survey_tracker_end_session"]);
  });
});

describe("surveyTrackerStore recordUse and detail", () => {
  it("recordUse refreshes caches, analytics when loaded, and matching open detail", async () => {
    const backend = installBackend(
      baseHandlers({
        survey_tracker_record_use: () => ({ use_id: 11, session_id: 2 }),
      }),
    );
    const store = freshStore();
    store.analytics = analytics();
    store.openDetailSessionId = 2;
    store.openDetail = detail(2);

    const res = await store.recordUse("AreaSerbuleMap", "basic");
    assert.deepEqual(res, { use_id: 11, session_id: 2 });
    assert.equal(store.isBusy, false);
    assert.equal(store.recordError, null);
    const recordCall = backend.calls.find(
      (c) => c.cmd === "survey_tracker_record_use",
    );
    assert.deepEqual(recordCall?.args, {
      mapInternalName: "AreaSerbuleMap",
      kind: "basic",
    });
    assert.ok(cmds(backend.calls).includes("survey_tracker_analytics"));
    assert.equal(
      backend.calls.find((c) => c.cmd === "survey_tracker_session_detail")?.args
        .sessionId,
      2,
    );
  });

  it("recordUse defaults kind to null, skips non-matching detail refresh, and records errors", async () => {
    let fail = false;
    const backend = installBackend(
      baseHandlers({
        survey_tracker_record_use: () => {
          if (fail) throw new Error("record failed");
          return { use_id: 12, session_id: 5 };
        },
      }),
    );
    const store = freshStore();
    store.openDetailSessionId = 2;

    const ok = await store.recordUse("MapType");
    assert.equal(ok?.use_id, 12);
    const call = backend.calls.find(
      (c) => c.cmd === "survey_tracker_record_use",
    );
    assert.equal(call?.args.kind, null);
    assert.equal(
      cmds(backend.calls).includes("survey_tracker_session_detail"),
      false,
    );
    assert.equal(
      cmds(backend.calls).includes("survey_tracker_analytics"),
      false,
    );

    fail = true;
    store.analytics = analytics();
    backend.calls.length = 0;
    assert.equal(await store.recordUse("MapType"), null);
    assert.equal(store.recordError, "Error: record failed");
    assert.equal(store.isBusy, false);
    assert.equal(
      cmds(backend.calls).includes("survey_tracker_analytics"),
      false,
    );
    assert.equal(
      cmds(backend.calls).includes("survey_tracker_recent_sessions"),
      true,
    );
  });

  it("loadSessionDetail installs or clears state and clearOpenDetail resets", async () => {
    let fail = false;
    installBackend(
      baseHandlers({
        survey_tracker_session_detail: (args) => {
          if (fail) throw new Error("detail failed");
          return detail(Number(args.sessionId));
        },
      }),
    );
    const store = freshStore();
    const loaded = await store.loadSessionDetail(4);
    assert.equal(loaded?.session.id, 4);
    assert.equal(store.openDetailSessionId, 4);
    assert.equal(store.openDetail?.session.id, 4);

    fail = true;
    assert.equal(await store.loadSessionDetail(5), null);
    assert.equal(store.openDetailSessionId, null);
    assert.equal(store.openDetail, null);

    store.openDetailSessionId = 1;
    store.openDetail = detail(1);
    store.clearOpenDetail();
    assert.equal(store.openDetailSessionId, null);
    assert.equal(store.openDetail, null);
  });
});

describe("surveyTrackerStore session updates", () => {
  it("updates notes/name/times, refreshes history, and reloads matching open detail", async () => {
    const backend = installBackend(
      baseHandlers({
        survey_tracker_update_session_notes: () => null,
        survey_tracker_update_session_name: () => null,
        survey_tracker_update_session_times: () => null,
      }),
    );
    const store = freshStore();
    store.openDetailSessionId = 3;

    assert.equal(await store.updateSessionNotes(3, "notes"), true);
    assert.deepEqual(
      backend.calls.find((c) => c.cmd === "survey_tracker_update_session_notes")
        ?.args,
      { sessionId: 3, notes: "notes" },
    );
    assert.equal(
      backend.calls.filter(
        (c) => c.cmd === "survey_tracker_historical_sessions",
      ).length,
      1,
    );
    assert.equal(
      backend.calls.find((c) => c.cmd === "survey_tracker_session_detail")?.args
        .sessionId,
      3,
    );

    backend.calls.length = 0;
    assert.equal(await store.updateSessionName(4, "Run 4"), true);
    assert.deepEqual(
      backend.calls.find((c) => c.cmd === "survey_tracker_update_session_name")
        ?.args,
      { sessionId: 4, name: "Run 4" },
    );
    // Non-matching session: history refresh only, no detail reload.
    assert.equal(
      cmds(backend.calls).includes("survey_tracker_session_detail"),
      false,
    );

    backend.calls.length = 0;
    assert.equal(
      await store.updateSessionTimes(3, "2026-01-01 11:00:00", null),
      true,
    );
    assert.deepEqual(
      backend.calls.find((c) => c.cmd === "survey_tracker_update_session_times")
        ?.args,
      {
        sessionId: 3,
        userStartedAt: "2026-01-01 11:00:00",
        userEndedAt: null,
      },
    );
    assert.equal(
      backend.calls.find((c) => c.cmd === "survey_tracker_session_detail")?.args
        .sessionId,
      3,
    );
  });

  it("updateSessionNotes/Name/Times return false on failure and deleteSession clears matching detail", async () => {
    const backend = installBackend(
      baseHandlers({
        survey_tracker_update_session_notes: () => {
          throw new Error("nope");
        },
        survey_tracker_update_session_name: () => {
          throw new Error("nope");
        },
        survey_tracker_update_session_times: () => {
          throw new Error("nope");
        },
        survey_tracker_delete_session: () => null,
      }),
    );
    const store = freshStore();
    assert.equal(await store.updateSessionNotes(1, "x"), false);
    assert.equal(await store.updateSessionName(1, "x"), false);
    assert.equal(await store.updateSessionTimes(1, null, null), false);

    store.openDetailSessionId = 8;
    store.openDetail = detail(8);
    assert.equal(await store.deleteSession(8), true);
    assert.equal(store.openDetailSessionId, null);
    assert.equal(store.openDetail, null);
    assert.deepEqual(cmds(backend.calls).sort(), [
      "survey_tracker_analytics",
      "survey_tracker_delete_session",
      "survey_tracker_historical_sessions",
      "survey_tracker_recent_sessions",
      "survey_tracker_status",
      "survey_tracker_update_session_name",
      "survey_tracker_update_session_notes",
      "survey_tracker_update_session_times",
    ]);
  });

  it("deleteSession preserves an unrelated open detail and returns false on failure", async () => {
    let fail = false;
    installBackend(
      baseHandlers({
        survey_tracker_delete_session: () => {
          if (fail) throw new Error("delete failed");
          return null;
        },
      }),
    );
    const store = freshStore();
    store.openDetailSessionId = 2;
    store.openDetail = detail(2);
    assert.equal(await store.deleteSession(3), true);
    assert.equal(store.openDetailSessionId, 2);

    fail = true;
    assert.equal(await store.deleteSession(3), false);
    assert.equal(store.openDetailSessionId, 2);
  });
});

describe("surveyTrackerStore event handlers", () => {
  it("refresh the caches each event could have changed", async () => {
    const backend = installBackend(baseHandlers());
    const store = freshStore();
    store.openDetailSessionId = 2;
    store.openDetail = detail(2);
    store.analytics = analytics();

    await store.handleSessionStarted({
      session_id: 3,
      trigger: "manual",
    });
    assert.deepEqual(cmds(backend.calls).sort(), [
      "survey_tracker_historical_sessions",
      "survey_tracker_recent_sessions",
      "survey_tracker_status",
    ]);

    backend.calls.length = 0;
    await store.handleSessionEnded({ session_id: 2, reason: "manual" });
    assert.deepEqual(cmds(backend.calls).sort(), [
      "survey_tracker_analytics",
      "survey_tracker_historical_sessions",
      "survey_tracker_recent_sessions",
      "survey_tracker_session_detail",
      "survey_tracker_status",
    ]);
    assert.equal(
      backend.calls.find((c) => c.cmd === "survey_tracker_session_detail")?.args
        .sessionId,
      2,
    );

    backend.calls.length = 0;
    await store.handleUseRecorded({
      use_id: 4,
      session_id: 2,
      map_internal_name: "Map",
      kind: "basic",
    });
    assert.deepEqual(cmds(backend.calls).sort(), [
      "survey_tracker_analytics",
      "survey_tracker_historical_sessions",
      "survey_tracker_session_detail",
      "survey_tracker_status",
    ]);
    assert.equal(
      backend.calls.find((c) => c.cmd === "survey_tracker_session_detail")?.args
        .sessionId,
      2,
    );

    // A recorded use in another session refreshes history/analytics but not
    // the open detail.
    backend.calls.length = 0;
    await store.handleUseRecorded({
      use_id: 5,
      session_id: 99,
      map_internal_name: "Map",
      kind: "basic",
    });
    assert.deepEqual(cmds(backend.calls).sort(), [
      "survey_tracker_analytics",
      "survey_tracker_historical_sessions",
      "survey_tracker_status",
    ]);

    backend.calls.length = 0;
    await store.handleUseCompleted(4);
    assert.deepEqual(cmds(backend.calls).sort(), [
      "survey_tracker_analytics",
      "survey_tracker_historical_sessions",
      "survey_tracker_session_detail",
    ]);
    assert.equal(
      backend.calls.find((c) => c.cmd === "survey_tracker_session_detail")?.args
        .sessionId,
      2,
    );

    backend.calls.length = 0;
    await store.handleMultihitOpened({
      use_id: 4,
      node_entity_id: 9,
    });
    assert.deepEqual(cmds(backend.calls), ["survey_tracker_status"]);

    backend.calls.length = 0;
    await store.handleMultihitClosed({
      use_id: 4,
      node_entity_id: 9,
    });
    assert.deepEqual(cmds(backend.calls).sort(), [
      "survey_tracker_session_detail",
      "survey_tracker_status",
    ]);
    assert.equal(
      backend.calls.find((c) => c.cmd === "survey_tracker_session_detail")?.args
        .sessionId,
      2,
    );
  });
});
