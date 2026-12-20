/**
 * Composable-level pins for useGearImportFlow: the synthetic-skip watcher's
 * loadingFull dependency, the unmount guard around confirmSelections' pending
 * apply, and the store-owned skip report's remount/identity lifecycle. Run:
 * `node --test src/composables/useGearImportFlow.test.ts`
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
import { createRenderer, nextTick } from "vue";
import { createPinia, setActivePinia } from "pinia";
import type {
  BuildPreset,
  BuildPresetFull,
  BuildPresetSlotItem,
  EquippedCandidatesResult,
  EquippedSelection,
} from "../types/buildPlanner.ts";
import type { GearImportFlow } from "./useGearImportFlow.ts";
import type { BackendSettings } from "../stores/settingsStore.ts";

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
const { useGearImportFlow } = await import("./useGearImportFlow.ts");
const { useBuildPlannerStore } = await import("../stores/buildPlannerStore.ts");
const { useSettingsStore } = await import("../stores/settingsStore.ts");

interface TestNode {
  tag?: string;
}

const renderer = createRenderer<TestNode, TestNode>({
  patchProp() {},
  insert() {},
  remove() {},
  createElement: (tag: string | symbol) => ({ tag: String(tag) }),
  createText: (text: string) => ({ tag: `#text:${text}` }),
  createComment: (text: string) => ({ tag: `#comment:${text}` }),
  setText() {},
  setElementText() {},
  parentNode: () => null,
  nextSibling: () => null,
  setScopeId() {},
  cloneNode: (node: TestNode) => ({ ...node }),
  insertStaticContent: () => [{ tag: "static" }, { tag: "static-anchor" }],
});

const PRESET: BuildPreset = {
  id: 1,
  character_id: "Alice@Dreva",
  name: "Test",
  skill_primary: null,
  skill_secondary: null,
  target_level: 90,
  target_rarity: "Epic",
  notes: null,
  created_at: "",
  updated_at: "",
};

const EDITED_SLOT_ITEM: BuildPresetSlotItem = {
  preset_id: 1,
  equip_slot: "Head",
  item_id: 42,
  item_name: "Helmet",
  slot_level: 10,
  slot_rarity: "Common",
  is_crafted: false,
  is_masterwork: false,
  slot_skill_primary: null,
  slot_skill_secondary: null,
};

function backendSettings(character: string): BackendSettings {
  return {
    revision: 0,
    log_file_path: "",
    game_data_path: "",
    auto_purge_enabled: false,
    auto_purge_days: 90,
    active_character_name: character,
    active_server_name: "Dreva",
  } as unknown as BackendSettings;
}

const SELECTION: EquippedSelection = {
  equip_slot: "Head",
  item: {
    item_id: 42,
    item_name: "Helmet",
    slot_level: 10,
    slot_rarity: "Common",
    is_crafted: false,
    is_worn: true,
    is_attuned: true,
    mods: [],
    augment_uncertain: false,
    augment_ambiguous: false,
  },
};

type BackendCommands = Record<
  string,
  (args: Record<string, unknown>) => unknown
>;

function createBackend(): BackendCommands {
  const full = (slot_items: BuildPresetSlotItem[]): BuildPresetFull => ({
    preset: PRESET,
    mods: [],
    slot_items,
    abilities: [],
    cp_recipes: [],
  });
  const commands: BackendCommands = {
    resolve_build_planner_character_identity: () => ({
      character_name: "Alice",
      server_name: "Dreva",
      character_id: "Alice@Dreva",
      source: "latest_snapshot",
    }),
    create_build_preset: () => PRESET.id,
    get_build_presets: () => [PRESET],
    get_combat_skills: () => [],
    get_build_preset_full: () => full([]),
    apply_remembered_gear: () => ({
      applied: 0,
      skipped: [{ slot: "", reason: "apply-failed" }],
    }),
    get_equipped_gear_candidates: () => [
      { equip_slot: "Head", candidates: [SELECTION.item] },
    ],
    get_remembered_build_gear: () => [],
    remember_build_gear: () => null,
  };
  async function invoke(cmd: string, args?: Record<string, unknown>) {
    const handler = commands[cmd];
    if (!handler) throw new Error(`unexpected command: ${cmd}`);
    return handler(args ?? {});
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
  return commands;
}

async function flush() {
  for (let i = 0; i < 10; i++) await Promise.resolve();
  await nextTick();
}

function mountFlowOnCurrentStore() {
  let flow!: GearImportFlow;
  const App = {
    setup() {
      flow = useGearImportFlow();
      return () => null;
    },
  };
  const app = renderer.createApp(App);
  app.mount({ tag: "root" });
  let unmounted = false;
  return {
    flow,
    unmount() {
      if (unmounted) return;
      unmounted = true;
      app.unmount();
    },
  };
}

async function setupFlow() {
  const commands = createBackend();
  setActivePinia(createPinia());
  const settings = useSettingsStore();
  settings.installFromBackend(backendSettings("Alice"));
  const store = useBuildPlannerStore();
  // Seed an active build so createPreset takes its select/apply path.
  store.activePreset = PRESET;

  const mounted = mountFlowOnCurrentStore();
  const flow = mounted.flow;
  await nextTick();

  // Create a preset whose auto-apply reports a synthetic apply-failed skip;
  // the pending-prompt watcher opens the picker with the notice session armed.
  await store.createPreset("Test");
  for (let i = 0; i < 20 && !flow.showPicker.value; i++) await flush();
  for (let i = 0; i < 20 && store.pendingGearPrompt; i++) await flush();
  assert.equal(flow.showPicker.value, true, "prompt picker opened");
  assert.notEqual(flow.notice.value, "", "synthetic skip notice is active");
  assert.equal(store.pendingGearPrompt, null, "prompt consumed");

  return {
    store,
    flow,
    commands,
    unmount: mounted.unmount,
    async remount() {
      const next = mountFlowOnCurrentStore();
      await nextTick();
      return next;
    },
  };
}

describe("useGearImportFlow synthetic-skip watcher", () => {
  it("re-evaluates when loadingFull clears after a slot edit during a reload", async () => {
    const { store, flow, unmount } = await setupFlow();
    try {
      // An edit lands while a same-preset reload is in flight.
      store.loadingFull = true;
      store.slotItems = [EDITED_SLOT_ITEM];
      await nextTick();
      assert.notEqual(
        flow.notice.value,
        "",
        "the latch waits for the reload to finish",
      );

      // Completion of the reload must trigger a re-evaluation of the same
      // unchanged slotItems signature.
      store.loadingFull = false;
      await nextTick();
      assert.equal(
        flow.notice.value,
        "",
        "clearing loadingFull must latch the synthetic skip",
      );
    } finally {
      unmount();
    }
  });

  it("latches a slot edit made while no reload is in flight", async () => {
    const { store, flow, unmount } = await setupFlow();
    try {
      store.slotItems = [EDITED_SLOT_ITEM];
      await nextTick();
      assert.equal(flow.notice.value, "");
    } finally {
      unmount();
    }
  });
});

describe("useGearImportFlow confirmSelections unmount guard", () => {
  interface TimerContext {
    mock: {
      timers: {
        enable(options: { apis: string[] }): void;
      };
    };
  }

  it("ignores a pending apply resolve after unmount", async (t: TimerContext) => {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const { store, flow, unmount } = await setupFlow();
    const pending = Promise.withResolvers<{
      applied: number;
      rememberError: string | null;
      supersededAfterCommit: boolean;
    }>();
    const consumed: number[] = [];
    store.applyEquippedGear = () => pending.promise;
    store.consumeGearPrompt = (token: number) => {
      consumed.push(token);
    };

    const confirm = flow.confirmSelections([SELECTION]);
    await flush();
    unmount();
    pending.resolve({
      applied: 1,
      rememberError: null,
      supersededAfterCommit: false,
    });
    await confirm;

    assert.equal(flow.message.value, "", "no stale success message");
    assert.equal(consumed.length, 0, "no post-unmount token consume");
    assert.notEqual(flow.notice.value, "", "no stale notice close");
  });

  it("ignores a pending apply reject after unmount", async (t: TimerContext) => {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const { store, flow, unmount } = await setupFlow();
    const pending = Promise.withResolvers<{
      applied: number;
      rememberError: string | null;
      supersededAfterCommit: boolean;
    }>();
    const consumed: number[] = [];
    store.applyEquippedGear = () => pending.promise;
    store.consumeGearPrompt = (token: number) => {
      consumed.push(token);
    };

    const confirm = flow.confirmSelections([SELECTION]);
    await flush();
    unmount();
    pending.reject(new Error("boom"));
    await confirm;

    assert.equal(flow.error.value, false, "no stale failure state");
    assert.equal(flow.message.value, "", "no stale failure message");
    assert.equal(consumed.length, 0, "no post-unmount token consume");
    assert.notEqual(flow.notice.value, "", "no stale notice close");
  });

  it("still consumes and reports a mounted confirm", async (t: TimerContext) => {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const { store, flow, unmount } = await setupFlow();
    try {
      const pending = Promise.withResolvers<{
        applied: number;
        rememberError: string | null;
        supersededAfterCommit: boolean;
      }>();
      const consumed: number[] = [];
      store.applyEquippedGear = () => pending.promise;
      store.consumeGearPrompt = (token: number) => {
        consumed.push(token);
      };

      const confirm = flow.confirmSelections([SELECTION]);
      await flush();
      pending.resolve({
        applied: 1,
        rememberError: null,
        supersededAfterCommit: false,
      });
      await confirm;

      assert.equal(flow.message.value, "Imported 1 slot.");
      assert.equal(consumed.length, 1);
      assert.equal(flow.notice.value, "");
    } finally {
      unmount();
    }
  });
});

describe("useGearImportFlow store-owned skip report", () => {
  it("preserves a consumed prompt's skip report across a same-character reload and remount", async () => {
    const { store, flow, commands, unmount } = await setupFlow();
    try {
      const expectedNotice = flow.notice.value;
      assert.notEqual(expectedNotice, "");
      assert.equal(
        store.pendingGearPrompt,
        null,
        "prompt consumed before unmount",
      );
      assert.notEqual(store.gearPromptReport, null, "report stored");

      // Seed a non-empty captured signature, and restore the same slot item
      // after the reload: while loadingFull=true the flow sees empty slotItems,
      // so only the loadingFull guard keeps the synthetic-skip latch from
      // firing.
      const preservedSignature = JSON.stringify([EDITED_SLOT_ITEM]);
      store.gearPromptReport = {
        ...store.gearPromptReport!,
        slotSignature: preservedSignature,
      };
      commands.get_build_preset_full = () => ({
        preset: PRESET,
        mods: [],
        slot_items: [EDITED_SLOT_ITEM],
        abilities: [],
        cp_recipes: [],
      });

      // BuildPlannerScreen's onMounted reloadForCharacter path for the same
      // character: clearForCharacter clears activePreset (unmounting the
      // flow's PaperDollLayout host), then loadPresets and selectPreset remount
      // the flow while loadingFull=true and slotItems is empty.
      store.clearForCharacter();
      unmount();
      await Promise.all([store.loadCombatSkills(), store.loadPresets()]);
      const selecting = store.selectPreset(store.presets[0]);
      assert.equal(store.activePreset?.id, PRESET.id);
      assert.equal(store.loadingFull, true);
      assert.equal(store.slotItems.length, 0);
      assert.notEqual(
        JSON.stringify(store.slotItems),
        preservedSignature,
        "mount state differs from the captured signature",
      );

      const remounted = mountFlowOnCurrentStore();
      try {
        await nextTick();
        // Mount-time immediate watchers run under the in-flight load; the
        // synthetic-skip latch must wait for loadingFull to clear.
        assert.equal(remounted.flow.notice.value, expectedNotice);
        assert.equal(store.gearPromptReport?.syntheticSatisfied, false);

        await selecting;
        await nextTick();
        assert.equal(store.activePreset?.id, PRESET.id);
        assert.deepEqual(store.slotItems, [EDITED_SLOT_ITEM]);
        assert.equal(remounted.flow.notice.value, expectedNotice);
        assert.equal(remounted.flow.showPicker.value, false);
        assert.equal(store.pendingGearPrompt, null);
        assert.equal(store.gearPromptReport?.syntheticSatisfied, false);
      } finally {
        remounted.unmount();
      }
    } finally {
      unmount();
    }
  });

  it("clears the report on character switch so it cannot resurrect", async () => {
    const { store, flow, unmount } = await setupFlow();
    try {
      const settings = useSettingsStore();
      settings.installFromBackend(backendSettings("Bob"), true);
      assert.equal(
        store.gearPromptReport,
        null,
        "identity change clears report",
      );
      await nextTick();
      assert.equal(flow.notice.value, "", "notice gated by active character");

      // The screen's character watcher reload path for Bob leaves it empty.
      store.clearForCharacter();
      await Promise.all([store.loadCombatSkills(), store.loadPresets()]);
      assert.equal(store.gearPromptReport, null);

      settings.installFromBackend(backendSettings("Alice"), true);
      await nextTick();
      if (!store.activePreset) await store.selectPreset(PRESET);
      await nextTick();
      assert.equal(store.gearPromptReport, null);
      assert.equal(flow.notice.value, "", "stale report does not resurrect");
    } finally {
      unmount();
    }
  });

  it("suppresses across a preset switch but keeps the report for its build", async () => {
    const { store, flow, unmount } = await setupFlow();
    try {
      const expectedNotice = flow.notice.value;
      store.activePreset = { ...PRESET, id: 2 };
      await nextTick();
      assert.equal(flow.notice.value, "", "notice suppressed on switch away");
      assert.notEqual(
        store.gearPromptReport,
        null,
        "switch suppresses without dismissing",
      );

      store.activePreset = PRESET;
      await nextTick();
      assert.equal(
        flow.notice.value,
        expectedNotice,
        "returning to the build restores its notice",
      );
    } finally {
      unmount();
    }
  });

  it("latches an edit made while unmounted so the synthetic skip cannot resurrect", async () => {
    const { store, unmount, remount } = await setupFlow();
    unmount();
    store.slotItems = [EDITED_SLOT_ITEM];
    const remounted = await remount();
    try {
      await nextTick();
      assert.equal(remounted.flow.notice.value, "");
      // Clearing the slot after remount must not resurrect the synthetic skip.
      store.slotItems = [];
      await nextTick();
      assert.equal(remounted.flow.notice.value, "");
    } finally {
      remounted.unmount();
    }
  });

  it("keeps pickerUnavailable across a fresh same-build report install until the fetch re-derives it", async () => {
    const { store, flow, unmount } = await setupFlow();
    const pending = Promise.withResolvers<EquippedCandidatesResult>();
    try {
      flow.setPickerOpen(false);
      store.setGearPromptReportPickerUnavailable(
        true,
        PRESET.id,
        "Alice@Dreva",
      );
      await nextTick();
      assert.ok(
        flow.notice.value.includes(
          "Picker unavailable — check the gear report first.",
        ),
        "existing same-build label starts unavailable",
      );

      let fetchCalled = false;
      store.fetchEquippedCandidates = () => {
        fetchCalled = true;
        return pending.promise;
      };

      // A second create queues a fresh prompt for the same build/character.
      await store.createPreset("Again");
      for (let i = 0; i < 20 && !fetchCalled; i++) await flush();
      assert.equal(fetchCalled, true, "fresh prompt install started its fetch");
      assert.equal(flow.loading.value, true, "fetch is still in flight");
      assert.equal(
        store.gearPromptReport?.pickerUnavailable,
        true,
        "same-build reinstall must not transiently clear pickerUnavailable",
      );
      assert.ok(
        flow.notice.value.includes(
          "Picker unavailable — check the gear report first.",
        ),
        "notice label stays unavailable during the in-flight fetch",
      );

      pending.resolve({ reason: null, slots: [], remembered: {} });
      await flush();
      assert.equal(
        store.gearPromptReport?.pickerUnavailable,
        false,
        "successful fetch re-derives availability",
      );
      assert.ok(flow.notice.value.includes("Review in the picker."));
    } finally {
      pending.resolve({ reason: null, slots: [], remembered: {} });
      unmount();
    }
  });

  it("preserves the current false pickerUnavailable when a same-build report installs with incoming true", async () => {
    const { store, flow, unmount } = await setupFlow();
    try {
      flow.setPickerOpen(false);
      assert.equal(store.gearPromptReport?.presetId, PRESET.id);
      assert.equal(store.gearPromptReport?.characterId, "Alice@Dreva");
      assert.equal(store.gearPromptReport?.pickerUnavailable, false);
      const current = store.gearPromptReport!;

      // Incoming true must not override the preserved current label.
      store.installGearPromptReport({ ...current, pickerUnavailable: true });
      assert.equal(
        store.gearPromptReport?.pickerUnavailable,
        false,
        "same-build reinstall preserves the current label",
      );

      // A different build starts from its incoming flag (true stays true).
      store.installGearPromptReport({
        ...current,
        presetId: PRESET.id + 1,
        pickerUnavailable: true,
      });
      assert.equal(store.gearPromptReport?.pickerUnavailable, true);
    } finally {
      unmount();
    }
  });

  it("starts pickerUnavailable false when installing a fresh report for a different build or character", async () => {
    const { store, flow, unmount } = await setupFlow();
    try {
      flow.setPickerOpen(false);
      store.setGearPromptReportPickerUnavailable(
        true,
        PRESET.id,
        "Alice@Dreva",
      );
      await nextTick();
      assert.equal(store.gearPromptReport?.pickerUnavailable, true);
      const unavailable = store.gearPromptReport!;

      // Different preset, same character: incoming flag starts clean.
      store.installGearPromptReport({
        ...unavailable,
        presetId: 2,
        pickerUnavailable: false,
      });
      assert.equal(store.gearPromptReport?.presetId, 2);
      assert.equal(store.gearPromptReport?.pickerUnavailable, false);

      // Restore a same-preset (PRESET.id) + Alice unavailable report first so
      // the different-character install differs only in characterId.
      store.installGearPromptReport({
        ...unavailable,
        pickerUnavailable: true,
      });
      assert.equal(store.gearPromptReport?.presetId, PRESET.id);
      assert.equal(store.gearPromptReport?.characterId, "Alice@Dreva");
      assert.equal(store.gearPromptReport?.pickerUnavailable, true);

      // Different character, same preset: incoming flag starts clean.
      store.installGearPromptReport({
        ...unavailable,
        presetId: PRESET.id,
        characterId: "Bob@Dreva",
        pickerUnavailable: false,
      });
      assert.equal(store.gearPromptReport?.presetId, PRESET.id);
      assert.equal(store.gearPromptReport?.characterId, "Bob@Dreva");
      assert.equal(store.gearPromptReport?.pickerUnavailable, false);

      // No existing report: incoming flag starts clean.
      store.clearGearPromptReport();
      store.installGearPromptReport({
        ...unavailable,
        pickerUnavailable: false,
      });
      assert.equal(store.gearPromptReport?.pickerUnavailable, false);
    } finally {
      unmount();
    }
  });

  it("ignores a failed manual picker load when the preserved report belongs to another build", async (t: {
    mock: { timers: { enable(options: { apis: string[] }): void } };
  }) => {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const { store, flow, commands, unmount } = await setupFlow();
    try {
      flow.setPickerOpen(false);
      assert.equal(store.gearPromptReport?.presetId, PRESET.id);
      assert.equal(store.gearPromptReport?.pickerUnavailable, false);
      store.activePreset = { ...PRESET, id: 2 };
      await nextTick();
      commands.get_equipped_gear_candidates = () => {
        throw new Error("report unavailable");
      };
      await flow.openManual();
      await flush();
      assert.equal(flow.error.value, true);
      assert.equal(flow.showPicker.value, false);
      assert.equal(
        store.gearPromptReport?.pickerUnavailable,
        false,
        "another build's report label is untouched",
      );
      store.activePreset = PRESET;
      await nextTick();
      assert.ok(
        flow.notice.value.includes("Review in the picker."),
        "preserved notice keeps the available label",
      );
    } finally {
      unmount();
    }
  });

  it("ignores a successful manual picker load when clearing another build's pickerUnavailable", async () => {
    const { store, flow, unmount } = await setupFlow();
    try {
      flow.setPickerOpen(false);
      store.setGearPromptReportPickerUnavailable(
        true,
        PRESET.id,
        "Alice@Dreva",
      );
      await nextTick();
      assert.equal(store.gearPromptReport?.pickerUnavailable, true);
      store.activePreset = { ...PRESET, id: 2 };
      await nextTick();
      await flow.openManual();
      await flush();
      assert.equal(flow.showPicker.value, true);
      assert.equal(
        store.gearPromptReport?.pickerUnavailable,
        true,
        "another build's report label is untouched",
      );
      flow.setPickerOpen(false);
      store.activePreset = PRESET;
      await nextTick();
      assert.ok(flow.notice.value.includes("Picker unavailable"));
    } finally {
      unmount();
    }
  });

  it("clears the report when its preset is deleted", async () => {
    const { store, flow, commands, unmount, remount } = await setupFlow();
    try {
      commands.delete_build_preset = () => null;
      commands.get_build_presets = () => [];
      await store.deletePreset(PRESET.id);
      await flush();
      assert.equal(store.gearPromptReport, null);
      assert.equal(flow.notice.value, "");

      // Even if a stale row with the same id is selected later, the deleted
      // build's report must not resurrect.
      store.activePreset = PRESET;
      await nextTick();
      assert.equal(flow.notice.value, "");
      unmount();
      const remounted = await remount();
      try {
        assert.equal(remounted.flow.notice.value, "");
      } finally {
        remounted.unmount();
      }
    } finally {
      unmount();
    }
  });

  it("matches a report by canonical character across a fallback alias", async () => {
    const { store, flow, unmount } = await setupFlow();
    try {
      flow.setPickerOpen(false);
      const current = store.gearPromptReport;
      if (!current) throw new Error("expected a gear prompt report");
      store.gearPromptReport = {
        ...current,
        characterId: "Alice@Unknown",
      };
      await nextTick();
      assert.ok(
        flow.notice.value.includes("Review in the picker."),
        "fallback report still belongs to the active canonical character",
      );
      store.setGearPromptReportPickerUnavailable(
        true,
        current.presetId,
        "Alice@Unknown",
      );
      assert.equal(
        store.gearPromptReport?.pickerUnavailable,
        true,
        "availability update matches through canonical character identity",
      );
    } finally {
      unmount();
    }
  });
});
