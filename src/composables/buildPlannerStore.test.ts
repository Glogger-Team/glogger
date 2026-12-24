/**
 * Store-level pins for the build planner create-flow state guards: the
 * remembered-gear apply gate is per preset (other presets stay editable, the
 * target preset rejects stale pre-apply edits across switch-away/back and
 * drops a queued write while the hold is active), and a mid-create character
 * switch or generation change abandons the captured-identity apply, refresh,
 * and prompt — including when it lands while `writeChain` drains or during an
 * in-flight apply with an active preset. Create/import/clone auto-select
 * likewise loses to a manual pick (a different preset, or a same-preset
 * re-pick that only bumps the selection sequence) while the post-write list
 * refresh is still pending.
 * Run: `node --test src/composables/buildPlannerStore.test.ts`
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
import { nextTick } from "vue";
import type {
  BuildPreset,
  BuildPresetFull,
  BuildPresetSlotItem,
  SavePresetFullInput,
} from "../types/buildPlanner.ts";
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
const { useBuildPlannerStore } = await import("../stores/buildPlannerStore.ts");
const { useSettingsStore } = await import("../stores/settingsStore.ts");

function makePreset(id: number, name: string): BuildPreset {
  return {
    id,
    character_id: "Alice@Dreva",
    name,
    skill_primary: null,
    skill_secondary: null,
    target_level: 90,
    target_rarity: "Epic",
    notes: null,
    created_at: "",
    updated_at: "",
  };
}

function makeFull(
  preset: BuildPreset,
  slot_items: BuildPresetSlotItem[] = [],
): BuildPresetFull {
  return {
    preset,
    mods: [],
    slot_items,
    abilities: [],
    cp_recipes: [],
  };
}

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

const PRESET_A = makePreset(1, "A");
const PRESET_B = makePreset(2, "B");
const PRESET_C = makePreset(3, "C");
const AUTO_ITEM: BuildPresetSlotItem = {
  preset_id: PRESET_B.id,
  equip_slot: "Head",
  item_id: 77,
  item_name: "Auto Helm",
  slot_level: 10,
  slot_rarity: "Common",
  is_crafted: false,
  is_masterwork: false,
  slot_skill_primary: null,
  slot_skill_secondary: null,
};

interface BackendCall {
  cmd: string;
  args: Record<string, unknown>;
}

type BackendHandler = (args: Record<string, unknown>) => unknown;

function stubDom() {
  const scope = globalThis as unknown as Record<string, unknown>;
  scope.window ??= {
    __TAURI_INTERNALS__: { invoke: () => Promise.resolve(null) },
    addEventListener() {},
  };
  scope.document ??= {
    visibilityState: "visible",
    documentElement: { style: { setProperty() {}, zoom: "" } },
    addEventListener() {},
  };
}

function installBackend(handlers: Record<string, BackendHandler>) {
  const calls: BackendCall[] = [];
  async function invoke(cmd: string, args?: Record<string, unknown>) {
    const handler = handlers[cmd];
    if (!handler) throw new Error(`unexpected command: ${cmd}`);
    const resolvedArgs = args ?? {};
    calls.push({ cmd, args: resolvedArgs });
    return handler(resolvedArgs);
  }
  const scope = globalThis as unknown as Record<string, unknown>;
  scope.window = {
    __TAURI_INTERNALS__: { invoke },
    addEventListener() {},
  };
  return { calls };
}

function setupStore(character = "Alice") {
  stubDom();
  setActivePinia(createPinia());
  const settings = useSettingsStore();
  settings.installFromBackend(backendSettings(character));
  const store = useBuildPlannerStore();
  return { store, settings };
}

async function flush() {
  for (let i = 0; i < 10; i++) await Promise.resolve();
  await nextTick();
}

function baseHandlers(
  presets: BuildPreset[],
  fullFor: (presetId: number) => BuildPresetFull,
): Record<string, BackendHandler> {
  return {
    resolve_build_planner_character_identity: (args) => {
      const characterName = String(args.characterName ?? "");
      const explicit =
        typeof args.serverName === "string" && args.serverName.length > 0
          ? args.serverName
          : null;
      const serverName = explicit ?? "Dreva";
      return {
        character_name: characterName,
        server_name: serverName,
        character_id: `${characterName}@${serverName}`,
        source: explicit ? "requested_server" : "latest_snapshot",
      };
    },
    get_build_presets: () => presets,
    get_build_preset_full: (args) => fullFor(args.presetId as number),
    get_combat_skills: () => [],
    resolve_item: () => null,
    save_preset_full: (args) => {
      const presetId = args.presetId as number;
      const input = args.input as { name?: string };
      const base = presets.find((p) => p.id === presetId) ?? presets[0];
      return makeFull({ ...base, name: input.name ?? base.name });
    },
  };
}

describe("build planner create-flow remembered-gear apply gate", () => {
  it("keeps another active preset editable while an apply holds the target preset", async () => {
    const { store } = setupStore();
    const applyGate = Promise.withResolvers<{
      applied: number;
      skipped: { slot: string; reason: string }[];
    }>();
    const applyStarted = Promise.withResolvers<void>();
    const handlers = {
      ...baseHandlers([PRESET_A, PRESET_B], (presetId) =>
        makeFull(presetId === PRESET_A.id ? PRESET_A : PRESET_B),
      ),
      create_build_preset: () => PRESET_B.id,
      apply_remembered_gear: () => {
        applyStarted.resolve();
        return applyGate.promise;
      },
    };
    const backend = installBackend(handlers);
    await store.selectPreset(PRESET_A);

    const creating = store.createPreset("B");
    await applyStarted.promise;
    assert.equal(store.activePreset?.id, PRESET_B.id);
    assert.equal(store.loadingFull, true, "target preset is held");

    // Switch to the other, unheld preset: it must be immediately editable.
    await store.selectPreset(PRESET_A);
    assert.equal(store.loadingFull, false, "other preset is not blocked");
    const outcome = await store.updatePreset({ name: "A edited" });
    assert.equal(outcome.status, "committed");
    assert.equal(
      backend.calls.filter((call) => call.cmd === "save_preset_full").length,
      1,
      "edit on the other preset commits during the apply",
    );

    applyGate.resolve({ applied: 0, skipped: [] });
    await creating;
    assert.equal(store.loadingFull, false);
  });

  it("rejects a stale pre-apply edit when switching back to the applying preset during apply", async () => {
    const { store } = setupStore();
    const createGate = Promise.withResolvers<number>();
    const applyGate = Promise.withResolvers<{
      applied: number;
      skipped: { slot: string; reason: string }[];
    }>();
    const applyStarted = Promise.withResolvers<void>();
    let applied = false;
    const handlers = {
      ...baseHandlers([PRESET_A, PRESET_B, PRESET_C], (presetId) => {
        if (presetId === PRESET_B.id)
          return makeFull(PRESET_B, applied ? [AUTO_ITEM] : []);
        return makeFull(presetId === PRESET_A.id ? PRESET_A : PRESET_C);
      }),
      create_build_preset: () => createGate.promise,
      apply_remembered_gear: () => {
        applyStarted.resolve();
        return applyGate.promise;
      },
    };
    const backend = installBackend(handlers);
    await store.selectPreset(PRESET_A);

    const creating = store.createPreset("B");
    // Switch away before create picks/selects the new build, so the apply
    // starts with another preset active (the old sampled hold missed this).
    await store.selectPreset(PRESET_C);
    createGate.resolve(PRESET_B.id);
    await applyStarted.promise;
    assert.equal(store.activePreset?.id, PRESET_C.id);

    // Return to the applying preset while apply is still pending: its load
    // sees the pre-apply projection, but the per-preset hold must block edits.
    await store.selectPreset(PRESET_B);
    assert.equal(store.loadingFull, true, "returned applying preset is held");
    let blocked = false;
    try {
      await store.updatePreset({ name: "Stale" });
    } catch {
      blocked = true;
    }
    assert.equal(blocked, true, "stale pre-apply edit is rejected");
    assert.equal(
      backend.calls.filter((call) => call.cmd === "save_preset_full").length,
      0,
      "no replace-all write from the pre-apply projection",
    );

    applied = true;
    applyGate.resolve({ applied: 1, skipped: [] });
    await creating;
    assert.equal(store.activePreset?.id, PRESET_B.id);
    assert.deepEqual(store.slotItems, [AUTO_ITEM]);
    assert.equal(store.loadingFull, false, "hold releases after refresh");
  });
});

describe("build planner create-flow character identity guard", () => {
  it("abandons the remembered-gear apply after a mid-create character switch", async () => {
    const { store, settings } = setupStore();
    const createGate = Promise.withResolvers<number>();
    const handlers = {
      ...baseHandlers([PRESET_A, PRESET_B], (presetId) =>
        makeFull(presetId === PRESET_A.id ? PRESET_A : PRESET_B),
      ),
      get_build_presets: (args: Record<string, unknown>) =>
        args.characterId === "Bob@Dreva" ? [] : [PRESET_A, PRESET_B],
      create_build_preset: () => createGate.promise,
      apply_remembered_gear: () => ({
        applied: 0,
        skipped: [{ slot: "", reason: "apply-failed" }],
      }),
    };
    const backend = installBackend(handlers);
    await store.selectPreset(PRESET_A);

    const creating = store.createPreset("Mid");
    await Promise.resolve();
    settings.installFromBackend(backendSettings("Bob"), true);
    store.clearForCharacter();
    createGate.resolve(PRESET_B.id);
    assert.equal(await creating, PRESET_B.id);

    assert.equal(
      backend.calls.filter((call) => call.cmd === "apply_remembered_gear")
        .length,
      0,
      "captured-character apply is abandoned after identity change",
    );
    assert.equal(store.activePreset, null);
    assert.equal(store.pendingGearPrompt, null);
    assert.equal(store.gearPromptReport, null);
    settings.installFromBackend(backendSettings("Alice"), true);
    assert.equal(
      store.pendingGearPrompt,
      null,
      "no stale prompt is queued for the abandoned identity",
    );
  });

  it("does not queue a review prompt when the character changes during the apply", async () => {
    const { store, settings } = setupStore();
    const applyGate = Promise.withResolvers<{
      applied: number;
      skipped: { slot: string; reason: string }[];
    }>();
    const applyStarted = Promise.withResolvers<void>();
    const handlers = {
      ...baseHandlers([PRESET_A, PRESET_B], (presetId) =>
        makeFull(presetId === PRESET_A.id ? PRESET_A : PRESET_B),
      ),
      get_build_presets: (args: Record<string, unknown>) =>
        args.characterId === "Bob@Dreva" ? [] : [PRESET_A, PRESET_B],
      create_build_preset: () => PRESET_B.id,
      apply_remembered_gear: () => {
        applyStarted.resolve();
        return applyGate.promise;
      },
    };
    installBackend(handlers);
    await store.selectPreset(PRESET_A);

    const creating = store.createPreset("B");
    await applyStarted.promise;
    settings.installFromBackend(backendSettings("Bob"), true);
    store.clearForCharacter();
    applyGate.resolve({
      applied: 0,
      skipped: [{ slot: "", reason: "apply-failed" }],
    });
    await creating;

    assert.equal(store.pendingGearPrompt, null);
    assert.equal(store.gearPromptReport, null);
    settings.installFromBackend(backendSettings("Alice"), true);
    assert.equal(
      store.pendingGearPrompt,
      null,
      "switched-away character gets no stale queued prompt",
    );
  });
});

describe("build planner create-flow writeChain and hold guards", () => {
  it("abandons the remembered-gear apply when the character switches while writeChain drains", async () => {
    const { store, settings } = setupStore();
    const saveGate = Promise.withResolvers<BuildPresetFull>();
    let saveStarted = false;
    const handlers = {
      ...baseHandlers([PRESET_A, PRESET_B], (presetId) =>
        makeFull(presetId === PRESET_A.id ? PRESET_A : PRESET_B),
      ),
      save_preset_full: () => {
        saveStarted = true;
        return saveGate.promise;
      },
      create_build_preset: () => PRESET_B.id,
      apply_remembered_gear: () => ({ applied: 0, skipped: [] }),
    };
    const backend = installBackend(handlers);
    await store.selectPreset(PRESET_A);

    const pendingWrite = store.updatePreset({ name: "before create" });
    await flush();
    assert.equal(
      saveStarted,
      true,
      "pre-create write is in flight on writeChain",
    );

    const creating = store.createPreset("B");
    await flush();
    assert.equal(store.activePreset?.id, PRESET_B.id);
    assert.equal(
      store.loadingFull,
      true,
      "hold began after the pre-await identity guard passed",
    );
    assert.equal(
      backend.calls.filter((call) => call.cmd === "apply_remembered_gear")
        .length,
      0,
      "apply waits for writeChain to drain",
    );

    settings.installFromBackend(backendSettings("Bob"), true);
    store.clearForCharacter();
    saveGate.resolve(makeFull(PRESET_A));
    await pendingWrite;
    assert.equal(await creating, PRESET_B.id);

    assert.equal(
      backend.calls.filter((call) => call.cmd === "apply_remembered_gear")
        .length,
      0,
      "post-writeChain guard abandons the apply for the switched-away character",
    );
  });

  it("abandons the apply on the characterId clause alone when the character identity changes while writeChain drains", async () => {
    const { store, settings } = setupStore();
    const saveGate = Promise.withResolvers<BuildPresetFull>();
    let saveStarted = false;
    const handlers = {
      ...baseHandlers([PRESET_A, PRESET_B], (presetId) =>
        makeFull(presetId === PRESET_A.id ? PRESET_A : PRESET_B),
      ),
      save_preset_full: () => {
        saveStarted = true;
        return saveGate.promise;
      },
      create_build_preset: () => PRESET_B.id,
      apply_remembered_gear: () => ({ applied: 0, skipped: [] }),
    };
    const backend = installBackend(handlers);
    await store.selectPreset(PRESET_A);

    const pendingWrite = store.updatePreset({ name: "before create" });
    await flush();
    assert.equal(
      saveStarted,
      true,
      "pre-create write is in flight on writeChain",
    );

    const creating = store.createPreset("B");
    await flush();
    assert.equal(store.activePreset?.id, PRESET_B.id);
    assert.equal(
      store.loadingFull,
      true,
      "hold began after the pre-await identity guard passed",
    );

    // Change only the character identity: no clearForCharacter(), so the
    // generation is still current and the target preset stays active. Only
    // `characterId === getCharacterId()` can reject the post-writeChain apply.
    settings.installFromBackend(backendSettings("Bob"), true);
    assert.equal(
      store.activePreset?.id,
      PRESET_B.id,
      "generation and active preset remain current",
    );
    saveGate.resolve(makeFull(PRESET_A));
    await pendingWrite;
    assert.equal(await creating, PRESET_B.id);

    assert.equal(
      backend.calls.filter((call) => call.cmd === "apply_remembered_gear")
        .length,
      0,
      "characterId clause alone abandons the apply after writeChain drains",
    );
  });

  it("abandons the apply on the isCurrent clause alone when only the generation changes while writeChain drains", async () => {
    const { store } = setupStore();
    const saveGate = Promise.withResolvers<BuildPresetFull>();
    let saveStarted = false;
    const handlers = {
      ...baseHandlers([PRESET_A, PRESET_B], (presetId) =>
        makeFull(presetId === PRESET_A.id ? PRESET_A : PRESET_B),
      ),
      save_preset_full: () => {
        saveStarted = true;
        return saveGate.promise;
      },
      create_build_preset: () => PRESET_B.id,
      apply_remembered_gear: () => ({ applied: 0, skipped: [] }),
    };
    const backend = installBackend(handlers);
    await store.selectPreset(PRESET_A);

    const pendingWrite = store.updatePreset({ name: "before create" });
    await flush();
    assert.equal(
      saveStarted,
      true,
      "pre-create write is in flight on writeChain",
    );

    const creating = store.createPreset("B");
    await flush();
    assert.equal(store.activePreset?.id, PRESET_B.id);
    assert.equal(
      store.loadingFull,
      true,
      "hold began after the pre-await identity guard passed",
    );

    // Bump only the generation via clearForCharacter() without changing the
    // character (still Alice@Dreva): only `isCurrent(generationAtStart)` can
    // reject the post-writeChain apply.
    store.clearForCharacter();
    assert.equal(
      store.activePreset,
      null,
      "generation changed with the character identity unchanged",
    );
    saveGate.resolve(makeFull(PRESET_A));
    await pendingWrite;
    assert.equal(await creating, PRESET_B.id);

    assert.equal(
      backend.calls.filter((call) => call.cmd === "apply_remembered_gear")
        .length,
      0,
      "isCurrent clause alone abandons the apply after writeChain drains",
    );
  });

  it("skips the post-apply refresh and prompt when the character switches during apply with an active preset", async () => {
    const { store, settings } = setupStore();
    const applyGate = Promise.withResolvers<{
      applied: number;
      skipped: { slot: string; reason: string }[];
    }>();
    const applyStarted = Promise.withResolvers<void>();
    const handlers = {
      ...baseHandlers([PRESET_A, PRESET_B], (presetId) =>
        makeFull(presetId === PRESET_A.id ? PRESET_A : PRESET_B),
      ),
      create_build_preset: () => PRESET_B.id,
      apply_remembered_gear: () => {
        applyStarted.resolve();
        return applyGate.promise;
      },
    };
    const backend = installBackend(handlers);
    await store.selectPreset(PRESET_A);

    const creating = store.createPreset("B");
    await applyStarted.promise;
    assert.equal(store.activePreset?.id, PRESET_B.id);
    const readsBeforeSwitch = backend.calls.filter(
      (call) => call.cmd === "get_build_preset_full",
    ).length;

    settings.installFromBackend(backendSettings("Bob"), true);
    assert.equal(
      store.activePreset?.id,
      PRESET_B.id,
      "active preset remains set across the settings-only switch",
    );
    applyGate.resolve({
      applied: 0,
      skipped: [{ slot: "", reason: "apply-failed" }],
    });
    await creating;

    assert.equal(
      backend.calls.filter((call) => call.cmd === "get_build_preset_full")
        .length,
      readsBeforeSwitch,
      "no post-apply refresh for the captured character",
    );
    settings.installFromBackend(backendSettings("Alice"), true);
    assert.equal(
      store.pendingGearPrompt,
      null,
      "no prompt queued for the captured character",
    );
  });

  it("drops a queued write for the target preset while the remembered-gear apply holds it", async () => {
    const { store } = setupStore();
    const saveGate = Promise.withResolvers<BuildPresetFull>();
    let saveCount = 0;
    const handlers = {
      ...baseHandlers([PRESET_A, PRESET_B], (presetId) =>
        makeFull(presetId === PRESET_A.id ? PRESET_A : PRESET_B),
      ),
      create_build_preset: () => PRESET_A.id,
      save_preset_full: (args: Record<string, unknown>) => {
        saveCount++;
        if (saveCount === 1) return saveGate.promise;
        const presetId = args.presetId as number;
        const input = args.input as { name?: string };
        const base =
          [PRESET_A, PRESET_B].find((preset) => preset.id === presetId) ??
          PRESET_A;
        return makeFull({ ...base, name: input.name ?? base.name });
      },
      apply_remembered_gear: () => ({ applied: 0, skipped: [] }),
    };
    installBackend(handlers);
    await store.selectPreset(PRESET_A);

    const firstWrite = store.updatePreset({ name: "first" });
    await flush();
    assert.equal(saveCount, 1, "predecessor write is in flight");
    // Entry-time writable() passes: the hold has not begun yet and writes
    // queue behind the in-flight predecessor instead of being rejected at
    // entry. The run-time hold check in commitFull must drop this write.
    const queuedWrite = store.updatePreset({ name: "second" });

    const creating = store.createPreset("again");
    await flush();
    assert.equal(store.activePreset?.id, PRESET_A.id);
    assert.equal(
      store.loadingFull,
      true,
      "target preset is held while writeChain drains",
    );
    assert.equal(saveCount, 1, "queued write has not run yet");

    const queuedRejected = assert.rejects(
      queuedWrite,
      /Build is still loading/,
    );
    saveGate.resolve(makeFull(PRESET_A));
    await firstWrite;
    await queuedRejected;
    assert.equal(await creating, PRESET_A.id);
    assert.equal(
      saveCount,
      1,
      "held preset's queued write is dropped before invoking save",
    );
  });
});

describe("build planner empty-state selection", () => {
  it("selects a newly created preset when no preset is active", async () => {
    const { store } = setupStore();
    const created = makePreset(10, "New");
    const slotItem: BuildPresetSlotItem = {
      ...AUTO_ITEM,
      preset_id: created.id,
      item_name: "New Helm",
    };
    const full = makeFull(created, [slotItem]);
    const presets: BuildPreset[] = [];
    const handlers = {
      ...baseHandlers(presets, () => full),
      create_build_preset: () => {
        presets.push(created);
        return created.id;
      },
      apply_remembered_gear: () => ({ applied: 0, skipped: [] }),
    };
    installBackend(handlers);
    await store.loadPresets();
    assert.equal(store.presets.length, 0);
    assert.equal(store.activePreset, null);

    const id = await store.createPreset("New");

    assert.equal(id, created.id);
    assert.equal(store.activePreset?.id, created.id);
    assert.deepEqual(store.slotItems, [slotItem]);
  });

  it("selects an imported preset when no preset is active", async () => {
    const { store } = setupStore();
    const imported = makePreset(11, "Imported build");
    const slotItem: BuildPresetSlotItem = {
      ...AUTO_ITEM,
      preset_id: imported.id,
      item_name: "Imported Helm",
    };
    const full = makeFull(imported, [slotItem]);
    const presets: BuildPreset[] = [];
    const handlers = {
      ...baseHandlers(presets, () => full),
      import_build_preset: () => {
        presets.push(imported);
        return imported.id;
      },
    };
    installBackend(handlers);
    await store.loadPresets();
    assert.equal(store.activePreset, null);

    const id = await store.importPreset("encoded-build");

    assert.equal(id, imported.id);
    assert.equal(store.activePreset?.id, imported.id);
    assert.deepEqual(store.slotItems, [slotItem]);
  });

  it("selects a cloned preset when no preset is active", async () => {
    const { store } = setupStore();
    const source = makePreset(1, "Source");
    const cloned = makePreset(12, "Cloned");
    const full = makeFull(cloned, []);
    const presets: BuildPreset[] = [];
    const handlers = {
      ...baseHandlers(presets, () => full),
      clone_build_preset: () => {
        presets.push(source, cloned);
        return cloned.id;
      },
    };
    installBackend(handlers);
    await store.loadPresets();
    assert.equal(store.activePreset, null);

    const id = await store.clonePreset(source.id, "Cloned");

    assert.equal(id, cloned.id);
    assert.equal(store.activePreset?.id, cloned.id);
    assert.deepEqual(store.slotItems, []);
  });

  it("keeps a manual selection made while an empty-state create loads the list", async () => {
    const { store } = setupStore();
    const created = makePreset(10, "New");
    const slotItem: BuildPresetSlotItem = {
      ...AUTO_ITEM,
      preset_id: created.id,
      item_name: "New Helm",
    };
    const full = makeFull(created, [slotItem]);
    const presets: BuildPreset[] = [PRESET_A];
    const listGate = Promise.withResolvers<BuildPreset[]>();
    const listRequested = Promise.withResolvers<void>();
    let deferList = false;
    const handlers = {
      ...baseHandlers(presets, (presetId) =>
        presetId === created.id ? full : makeFull(PRESET_A),
      ),
      get_build_presets: () => {
        if (!deferList) return presets;
        deferList = false;
        listRequested.resolve();
        return listGate.promise;
      },
      create_build_preset: () => {
        presets.push(created);
        return created.id;
      },
      apply_remembered_gear: () => ({ applied: 0, skipped: [] }),
    };
    const backend = installBackend(handlers);
    await store.loadPresets();
    assert.deepEqual(
      store.presets.map((preset) => preset.id),
      [PRESET_A.id],
    );
    assert.equal(store.activePreset, null);

    deferList = true;
    const creating = store.createPreset("New");
    await listRequested.promise;

    // A manual pick while the post-create list refresh is still pending owns
    // activePreset; createPreset must not yank it to the new preset.
    await store.selectPreset(PRESET_A);
    assert.equal(store.activePreset?.id, PRESET_A.id);
    assert.equal(
      backend.calls.filter((call) => call.cmd === "create_build_preset").length,
      1,
    );

    listGate.resolve(presets);
    assert.equal(await creating, created.id);

    assert.equal(
      store.activePreset?.id,
      PRESET_A.id,
      "manual selection wins over create auto-select",
    );
    assert.deepEqual(store.slotItems, []);
    assert.deepEqual(
      store.presets.map((preset) => preset.id),
      [PRESET_A.id, created.id],
    );
    assert.equal(
      backend.calls.filter(
        (call) =>
          call.cmd === "get_build_preset_full" &&
          call.args.presetId === created.id,
      ).length,
      0,
      "auto-select did not read the created preset",
    );
  });

  it("keeps a manual selection made while an empty-state import loads the list", async () => {
    const { store } = setupStore();
    const imported = makePreset(11, "Imported build");
    const presets: BuildPreset[] = [PRESET_A];
    const listGate = Promise.withResolvers<BuildPreset[]>();
    const listRequested = Promise.withResolvers<void>();
    let deferList = false;
    const handlers = {
      ...baseHandlers(presets, (presetId) =>
        presetId === imported.id ? makeFull(imported) : makeFull(PRESET_A),
      ),
      get_build_presets: () => {
        if (!deferList) return presets;
        deferList = false;
        listRequested.resolve();
        return listGate.promise;
      },
      import_build_preset: () => {
        presets.push(imported);
        return imported.id;
      },
    };
    const backend = installBackend(handlers);
    await store.loadPresets();
    assert.equal(store.activePreset, null);

    deferList = true;
    const importing = store.importPreset("encoded-build");
    await listRequested.promise;

    // A manual pick while the post-import list refresh is still pending owns
    // activePreset; importPreset must not yank it to the imported preset.
    await store.selectPreset(PRESET_A);
    assert.equal(store.activePreset?.id, PRESET_A.id);

    listGate.resolve(presets);
    assert.equal(await importing, imported.id);

    assert.equal(
      store.activePreset?.id,
      PRESET_A.id,
      "manual selection wins over import auto-select",
    );
    assert.deepEqual(
      store.presets.map((preset) => preset.id),
      [PRESET_A.id, imported.id],
    );
    assert.equal(
      backend.calls.filter(
        (call) =>
          call.cmd === "get_build_preset_full" &&
          call.args.presetId === imported.id,
      ).length,
      0,
      "auto-select did not read the imported preset",
    );
  });

  it("keeps a manual selection made while an empty-state clone loads the list", async () => {
    const { store } = setupStore();
    const source = makePreset(20, "Source");
    const cloned = makePreset(12, "Cloned");
    const presets: BuildPreset[] = [PRESET_A];
    const listGate = Promise.withResolvers<BuildPreset[]>();
    const listRequested = Promise.withResolvers<void>();
    let deferList = false;
    const handlers = {
      ...baseHandlers(presets, (presetId) =>
        presetId === cloned.id ? makeFull(cloned) : makeFull(PRESET_A),
      ),
      get_build_presets: () => {
        if (!deferList) return presets;
        deferList = false;
        listRequested.resolve();
        return listGate.promise;
      },
      clone_build_preset: () => {
        presets.push(source, cloned);
        return cloned.id;
      },
    };
    const backend = installBackend(handlers);
    await store.loadPresets();
    assert.equal(store.activePreset, null);

    deferList = true;
    const cloning = store.clonePreset(source.id, "Cloned");
    await listRequested.promise;

    // A manual pick while the post-clone list refresh is still pending owns
    // activePreset; clonePreset must not yank it to the cloned preset.
    await store.selectPreset(PRESET_A);
    assert.equal(store.activePreset?.id, PRESET_A.id);

    listGate.resolve(presets);
    assert.equal(await cloning, cloned.id);

    assert.equal(
      store.activePreset?.id,
      PRESET_A.id,
      "manual selection wins over clone auto-select",
    );
    assert.deepEqual(
      store.presets.map((preset) => preset.id),
      [PRESET_A.id, source.id, cloned.id],
    );
    assert.equal(
      backend.calls.filter(
        (call) =>
          call.cmd === "get_build_preset_full" &&
          call.args.presetId === cloned.id,
      ).length,
      0,
      "auto-select did not read the cloned preset",
    );
  });
});

describe("build planner create/import/clone selection guard", () => {
  it("keeps an active preset re-selected while create loads the list", async () => {
    const { store } = setupStore();
    const created = makePreset(10, "New");
    const full = makeFull(created, [AUTO_ITEM]);
    const presets: BuildPreset[] = [PRESET_A];
    const listGate = Promise.withResolvers<BuildPreset[]>();
    const listRequested = Promise.withResolvers<void>();
    let deferList = false;
    const handlers = {
      ...baseHandlers(presets, (presetId) =>
        presetId === created.id ? full : makeFull(PRESET_A),
      ),
      get_build_presets: () => {
        if (!deferList) return presets;
        deferList = false;
        listRequested.resolve();
        return listGate.promise;
      },
      create_build_preset: () => {
        presets.push(created);
        return created.id;
      },
      apply_remembered_gear: () => ({ applied: 0, skipped: [] }),
    };
    installBackend(handlers);
    await store.loadPresets();
    await store.selectPreset(PRESET_A);
    assert.equal(store.activePreset?.id, PRESET_A.id);

    deferList = true;
    const creating = store.createPreset("New");
    await listRequested.promise;

    // Re-picking the same preset bumps selectSeq without changing the active
    // preset id; the sequence guard alone must stop the create auto-select.
    await store.selectPreset(PRESET_A);
    assert.equal(store.activePreset?.id, PRESET_A.id);

    listGate.resolve(presets);
    assert.equal(await creating, created.id);

    assert.equal(
      store.activePreset?.id,
      PRESET_A.id,
      "same-preset manual pick wins over create auto-select",
    );
    assert.deepEqual(store.slotItems, []);
  });

  it("keeps an active preset re-selected while import loads the list", async () => {
    const { store } = setupStore();
    const imported = makePreset(11, "Imported build");
    const presets: BuildPreset[] = [PRESET_A];
    const listGate = Promise.withResolvers<BuildPreset[]>();
    const listRequested = Promise.withResolvers<void>();
    let deferList = false;
    const handlers = {
      ...baseHandlers(presets, (presetId) =>
        presetId === imported.id
          ? makeFull(imported, [{ ...AUTO_ITEM, preset_id: imported.id }])
          : makeFull(PRESET_A),
      ),
      get_build_presets: () => {
        if (!deferList) return presets;
        deferList = false;
        listRequested.resolve();
        return listGate.promise;
      },
      import_build_preset: () => {
        presets.push(imported);
        return imported.id;
      },
    };
    const backend = installBackend(handlers);
    await store.loadPresets();
    await store.selectPreset(PRESET_A);
    assert.equal(store.activePreset?.id, PRESET_A.id);

    deferList = true;
    const importing = store.importPreset("encoded-build");
    await listRequested.promise;

    // Re-picking the same preset bumps selectSeq without changing the active
    // preset id; the sequence guard alone must stop the import auto-select.
    await store.selectPreset(PRESET_A);
    assert.equal(store.activePreset?.id, PRESET_A.id);

    listGate.resolve(presets);
    assert.equal(await importing, imported.id);

    assert.equal(
      store.activePreset?.id,
      PRESET_A.id,
      "same-preset manual pick wins over import auto-select",
    );
    assert.deepEqual(store.slotItems, []);
    assert.equal(
      backend.calls.filter(
        (call) =>
          call.cmd === "get_build_preset_full" &&
          call.args.presetId === imported.id,
      ).length,
      0,
      "auto-select did not read the imported preset",
    );
  });

  it("keeps an active preset re-selected while clone loads the list", async () => {
    const { store } = setupStore();
    const source = makePreset(20, "Source");
    const cloned = makePreset(12, "Cloned");
    const presets: BuildPreset[] = [PRESET_A];
    const listGate = Promise.withResolvers<BuildPreset[]>();
    const listRequested = Promise.withResolvers<void>();
    let deferList = false;
    const handlers = {
      ...baseHandlers(presets, (presetId) =>
        presetId === cloned.id
          ? makeFull(cloned, [{ ...AUTO_ITEM, preset_id: cloned.id }])
          : makeFull(PRESET_A),
      ),
      get_build_presets: () => {
        if (!deferList) return presets;
        deferList = false;
        listRequested.resolve();
        return listGate.promise;
      },
      clone_build_preset: () => {
        presets.push(source, cloned);
        return cloned.id;
      },
    };
    const backend = installBackend(handlers);
    await store.loadPresets();
    await store.selectPreset(PRESET_A);
    assert.equal(store.activePreset?.id, PRESET_A.id);

    deferList = true;
    const cloning = store.clonePreset(source.id, "Cloned");
    await listRequested.promise;

    // Re-picking the same preset bumps selectSeq without changing the active
    // preset id; the sequence guard alone must stop the clone auto-select.
    await store.selectPreset(PRESET_A);
    assert.equal(store.activePreset?.id, PRESET_A.id);

    listGate.resolve(presets);
    assert.equal(await cloning, cloned.id);

    assert.equal(
      store.activePreset?.id,
      PRESET_A.id,
      "same-preset manual pick wins over clone auto-select",
    );
    assert.deepEqual(store.slotItems, []);
    assert.equal(
      backend.calls.filter(
        (call) =>
          call.cmd === "get_build_preset_full" &&
          call.args.presetId === cloned.id,
      ).length,
      0,
      "auto-select did not read the cloned preset",
    );
  });
});

describe("build planner canonical identity resolution", () => {
  it("uses the backend-resolved identity when the active server is unset", async () => {
    const { store, settings } = setupStore();
    settings.installFromBackend(
      { ...backendSettings("Alice"), active_server_name: null } as never,
      true,
    );
    const handlers = {
      ...baseHandlers([PRESET_A], () => makeFull(PRESET_A)),
      get_equipped_gear_candidates: () => [],
      get_remembered_build_gear: () => [],
      create_build_preset: () => 55,
    };
    const backend = installBackend(handlers);

    const identity = await store.resolveCharacterIdentity();
    assert.equal(identity?.character_id, "Alice@Dreva");
    assert.equal(identity?.source, "latest_snapshot");
    assert.equal(store.characterId, "Alice@Dreva");

    await store.loadPresets();
    assert.equal(
      backend.calls.find((call) => call.cmd === "get_build_presets")?.args
        .characterId,
      "Alice@Dreva",
    );

    await store.selectPreset(PRESET_A);
    await store.fetchEquippedCandidates();
    assert.deepEqual(
      backend.calls.find((call) => call.cmd === "get_equipped_gear_candidates")
        ?.args,
      { characterName: "Alice", serverName: "Dreva" },
    );
    assert.equal(
      backend.calls.find((call) => call.cmd === "get_remembered_build_gear")
        ?.args.characterId,
      "Alice@Dreva",
    );
  });

  it("shares one identity resolution across overlapping reload and loadPresets", async () => {
    const { store } = setupStore();
    const identity = {
      character_name: "Alice",
      server_name: "Dreva",
      character_id: "Alice@Dreva",
      source: "latest_snapshot",
    };
    const firstGate = Promise.withResolvers<typeof identity>();
    let resolveCalls = 0;
    const handlers = {
      ...baseHandlers([PRESET_A], () => makeFull(PRESET_A)),
      resolve_build_planner_character_identity: () => {
        resolveCalls++;
        return firstGate.promise;
      },
      get_equipped_gear_candidates: () => [],
      get_remembered_build_gear: () => [],
    };
    installBackend(handlers);

    const reload = store.reloadForCharacter();
    await flush();
    const listLoad = store.loadPresets();
    await flush();
    const callsWhilePending = resolveCalls;
    firstGate.resolve(identity);
    await Promise.all([reload, listLoad]);
    assert.equal(
      callsWhilePending,
      1,
      "overlapping callers share one resolution",
    );
    assert.equal(store.activePreset?.id, PRESET_A.id);
  });

  it("keeps reload, resolve, create, and loadPresets on one resolution", async () => {
    const { store } = setupStore();
    const identity = {
      character_name: "Alice",
      server_name: "Dreva",
      character_id: "Alice@Dreva",
      source: "latest_snapshot",
    };
    const gate = Promise.withResolvers<typeof identity>();
    let resolveCalls = 0;
    const handlers = {
      ...baseHandlers([PRESET_A], () => makeFull(PRESET_A)),
      resolve_build_planner_character_identity: () => {
        resolveCalls++;
        return gate.promise;
      },
      get_equipped_gear_candidates: () => [],
      get_remembered_build_gear: () => [],
      create_build_preset: () => 55,
      apply_remembered_gear: () => ({ applied: 0, skipped: [] }),
    };
    installBackend(handlers);

    const reload = store.reloadForCharacter();
    await flush();
    const resolved = store.resolveCharacterIdentity();
    const created = store.createPreset("New");
    const listLoad = store.loadPresets();
    await flush();
    const callsWhilePending = resolveCalls;
    gate.resolve(identity);
    await reload;
    const [identityResult, createdId] = await Promise.all([
      resolved,
      created,
      listLoad,
    ]);
    assert.equal(callsWhilePending, 1, "no caller invalidates another");
    assert.equal(identityResult?.character_id, "Alice@Dreva");
    assert.equal(createdId, 55);
    assert.equal(store.activePreset?.id, PRESET_A.id);
  });

  it("retries a superseded settings switch instead of treating it as no character", async () => {
    const { store, settings } = setupStore();
    const aliceIdentity = {
      character_name: "Alice",
      server_name: "Dreva",
      character_id: "Alice@Dreva",
      source: "latest_snapshot",
    };
    const bobIdentity = {
      character_name: "Bob",
      server_name: "Dreva",
      character_id: "Bob@Dreva",
      source: "latest_snapshot",
    };
    const aliceGate = Promise.withResolvers<typeof aliceIdentity>();
    let bobCalls = 0;
    const handlers = {
      ...baseHandlers([PRESET_A], () => makeFull(PRESET_A)),
      resolve_build_planner_character_identity: (
        args: Record<string, unknown>,
      ) => {
        if (args.characterName === "Bob") {
          bobCalls++;
          return bobIdentity;
        }
        return aliceGate.promise;
      },
      get_equipped_gear_candidates: () => [],
      get_remembered_build_gear: () => [],
    };
    const backend = installBackend(handlers);

    const aliceResolve = store.resolveCharacterIdentity();
    await flush();
    settings.installFromBackend(backendSettings("Bob"), true);
    await store.loadPresets();
    assert.equal(
      backend.calls.find((call) => call.cmd === "get_build_presets")?.args
        .characterId,
      "Bob@Dreva",
    );
    assert.equal(bobCalls, 1);

    aliceGate.resolve(aliceIdentity);
    const resolved = await aliceResolve;
    assert.equal(
      resolved?.character_id,
      "Bob@Dreva",
      "superseded resolution retries the current settings identity",
    );
  });

  it("rekeys queued prompts and the skip report when canonical resolution moves fallback to real", async () => {
    const { store, settings } = setupStore();
    settings.installFromBackend(
      { ...backendSettings("Alice"), active_server_name: null } as never,
      true,
    );
    const fallback = {
      character_name: "Alice",
      server_name: "Unknown",
      character_id: "Alice@Unknown",
      source: "unknown_fallback",
    };
    const real = {
      character_name: "Alice",
      server_name: "Dreva",
      character_id: "Alice@Dreva",
      source: "latest_snapshot",
    };
    let identity = fallback;
    const createdPreset: BuildPreset = {
      ...makePreset(10, "New"),
      character_id: "Alice@Unknown",
    };
    let presets: BuildPreset[] = [];
    const handlers = {
      ...baseHandlers([createdPreset], () => makeFull(createdPreset)),
      resolve_build_planner_character_identity: () => identity,
      get_build_presets: () => presets,
      get_build_preset_full: () => makeFull(createdPreset),
      create_build_preset: () => {
        presets = [createdPreset];
        return createdPreset.id;
      },
      apply_remembered_gear: () => ({
        applied: 0,
        skipped: [{ slot: "Head", reason: "no-candidate" }],
      }),
    };
    installBackend(handlers);

    await store.resolveCharacterIdentity();
    await store.createPreset("New");
    assert.equal(store.characterId, "Alice@Unknown");
    assert.equal(store.pendingGearPrompt?.characterId, "Alice@Unknown");
    store.installGearPromptReport({
      presetId: createdPreset.id,
      characterId: "Alice@Unknown",
      skipped: [{ slotId: "Head", reason: "no-candidate" }],
      slotSignature: JSON.stringify(store.slotItems),
      syntheticSatisfied: false,
      pickerUnavailable: false,
    });

    identity = real;
    await store.reloadForCharacter();
    assert.equal(store.characterId, "Alice@Dreva");
    assert.equal(store.gearPromptReport?.characterId, "Alice@Dreva");
    assert.equal(store.pendingGearPrompt?.characterId, "Alice@Dreva");
    assert.equal(store.pendingGearPrompt?.presetId, createdPreset.id);
  });

  it("refreshes a cached fallback identity after a canonicalizing write", async () => {
    const { store, settings } = setupStore();
    settings.installFromBackend(
      { ...backendSettings("Alice"), active_server_name: null } as never,
      true,
    );
    const fallback = {
      character_name: "Alice",
      server_name: "Unknown",
      character_id: "Alice@Unknown",
      source: "unknown_fallback",
    };
    const real = {
      character_name: "Alice",
      server_name: "Dreva",
      character_id: "Alice@Dreva",
      source: "latest_snapshot",
    };
    let identity = fallback;
    const preset: BuildPreset = {
      ...PRESET_A,
      character_id: "Alice@Unknown",
    };
    const handlers = {
      ...baseHandlers([preset], () => makeFull(preset)),
      resolve_build_planner_character_identity: () => identity,
    };
    installBackend(handlers);

    await store.resolveCharacterIdentity();
    await store.loadPresets();
    await store.selectPreset(preset);
    assert.equal(store.characterId, "Alice@Unknown");

    identity = real;
    await store.updatePreset({ name: "Renamed" });
    assert.equal(store.characterId, "Alice@Dreva");
  });

  it("does not retarget remembered gear to a different server switched during apply", async () => {
    const { store, settings } = setupStore();
    settings.installFromBackend(
      { ...backendSettings("Alice"), active_server_name: null } as never,
      true,
    );
    const fallbackPreset: BuildPreset = {
      ...makePreset(10, "Fallback"),
      character_id: "Alice@Unknown",
    };
    const saveGate = Promise.withResolvers<BuildPresetFull>();
    let rememberCharacterId: string | null = null;
    const handlers = {
      ...baseHandlers([fallbackPreset], () => makeFull(fallbackPreset)),
      resolve_build_planner_character_identity: (
        args: Record<string, unknown>,
      ) => {
        const server =
          typeof args.serverName === "string" && args.serverName.length > 0
            ? args.serverName
            : "Unknown";
        return {
          character_name: "Alice",
          server_name: server,
          character_id: `Alice@${server}`,
          source:
            server === "Unknown" ? "unknown_fallback" : "requested_server",
        };
      },
      save_preset_full: () => saveGate.promise,
      remember_build_gear: (args: Record<string, unknown>) => {
        rememberCharacterId = String(args.characterId ?? "");
        return null;
      },
    };
    installBackend(handlers);

    await store.resolveCharacterIdentity();
    await store.selectPreset(fallbackPreset);
    assert.equal(store.characterId, "Alice@Unknown");

    const applying = store.applyEquippedGear([
      {
        equip_slot: "Head",
        item: {
          item_id: 42,
          item_name: "NewHelm",
          slot_level: 95,
          slot_rarity: "Epic",
          is_crafted: false,
          is_worn: false,
          is_attuned: false,
          mods: [{ power_name: "Blaze", tier: 4, is_augment: false }],
          augment_uncertain: false,
          augment_ambiguous: false,
        },
      },
    ]);
    await flush();
    settings.installFromBackend(
      { ...backendSettings("Alice"), active_server_name: "Zoltan" } as never,
      true,
    );
    await store.resolveCharacterIdentity();
    assert.equal(store.characterId, "Alice@Zoltan");

    saveGate.resolve(makeFull(fallbackPreset));
    const outcome = await applying;
    assert.equal(outcome.applied, 1);
    assert.equal(
      rememberCharacterId,
      "Alice@Unknown",
      "remember stays bound to the captured identity across a settings switch",
    );
  });
});

describe("build planner best-effort post-write identity refresh", () => {
  const fallbackIdentity = {
    character_name: "Alice",
    server_name: "Unknown",
    character_id: "Alice@Unknown",
    source: "unknown_fallback",
  };

  function fallbackPreset(id = 10): BuildPreset {
    return { ...makePreset(id, "Fallback"), character_id: "Alice@Unknown" };
  }

  function fallbackStore(handlers: Record<string, BackendHandler>) {
    const { store, settings } = setupStore();
    settings.installFromBackend(
      { ...backendSettings("Alice"), active_server_name: null } as never,
      true,
    );
    installBackend(handlers);
    return store;
  }

  it("commits a save and refreshes the list when the post-write identity refresh rejects", async () => {
    const preset = fallbackPreset();
    let failRefresh = false;
    let saveCalls = 0;
    let listCalls = 0;
    const store = fallbackStore({
      ...baseHandlers([preset], () => makeFull(preset)),
      resolve_build_planner_character_identity: () => {
        if (failRefresh) throw new Error("identity lookup failed");
        return fallbackIdentity;
      },
      save_preset_full: (args) => {
        saveCalls++;
        failRefresh = true;
        const input = args.input as { name?: string };
        return makeFull({ ...preset, name: input.name ?? preset.name });
      },
      get_build_presets: () => {
        listCalls++;
        return [preset];
      },
    });
    await store.resolveCharacterIdentity();
    await store.loadPresets();
    await store.selectPreset(preset);
    assert.equal(store.characterId, "Alice@Unknown");

    const outcome = await store.updatePreset({ name: "Renamed" });

    assert.equal(outcome.status, "committed");
    assert.equal(saveCalls, 1);
    assert.equal(
      listCalls,
      2,
      "committed save still refreshes the preset list",
    );
    assert.equal(store.writeError, null);
    assert.equal(
      store.characterId,
      "Alice@Unknown",
      "cached identity stays stale",
    );
  });

  it("returns a created preset and selects it when the post-write identity refresh rejects", async () => {
    const created = { ...fallbackPreset(), name: "New" };
    let failRefresh = false;
    let createCalls = 0;
    let listCalls = 0;
    let applyCalls = 0;
    let presets: BuildPreset[] = [];
    const store = fallbackStore({
      ...baseHandlers([created], () => makeFull(created)),
      resolve_build_planner_character_identity: () => {
        if (failRefresh) throw new Error("identity lookup failed");
        return fallbackIdentity;
      },
      create_build_preset: () => {
        createCalls++;
        presets = [created];
        failRefresh = true;
        return created.id;
      },
      get_build_presets: () => {
        listCalls++;
        return presets;
      },
      get_build_preset_full: () => makeFull(created),
      apply_remembered_gear: () => {
        applyCalls++;
        return { applied: 0, skipped: [] };
      },
    });
    await store.resolveCharacterIdentity();

    const id = await store.createPreset("New");

    assert.equal(id, created.id);
    assert.equal(createCalls, 1);
    assert.equal(listCalls, 1, "created preset list refresh still runs");
    assert.equal(applyCalls, 1, "remembered gear apply still runs");
    assert.equal(store.activePreset?.id, created.id);
    assert.equal(store.characterId, "Alice@Unknown");
  });

  it("keeps remember success when the post-remember identity refresh rejects", async () => {
    const preset = fallbackPreset();
    let failRefresh = false;
    let saveCalls = 0;
    let rememberCalls = 0;
    let rememberCharacterId = "";
    const base = baseHandlers([preset], () => makeFull(preset));
    const store = fallbackStore({
      ...base,
      resolve_build_planner_character_identity: () => {
        if (failRefresh) throw new Error("identity lookup failed");
        return fallbackIdentity;
      },
      save_preset_full: (args) => {
        saveCalls++;
        return base.save_preset_full(args);
      },
      remember_build_gear: (args) => {
        rememberCalls++;
        rememberCharacterId = String(args.characterId ?? "");
        failRefresh = true;
        return null;
      },
    });
    await store.resolveCharacterIdentity();
    await store.loadPresets();
    await store.selectPreset(preset);

    const outcome = await store.applyEquippedGear([
      {
        equip_slot: "Head",
        item: {
          item_id: 42,
          item_name: "NewHelm",
          slot_level: 95,
          slot_rarity: "Epic",
          is_crafted: false,
          is_worn: false,
          is_attuned: false,
          mods: [{ power_name: "Blaze", tier: 4, is_augment: false }],
          augment_uncertain: false,
          augment_ambiguous: false,
        },
      },
    ]);

    assert.equal(outcome.applied, 1);
    assert.equal(outcome.rememberError, null);
    assert.equal(saveCalls, 1);
    assert.equal(rememberCalls, 1);
    assert.equal(rememberCharacterId, "Alice@Unknown");
    assert.equal(store.writeError, null);
  });
});

describe("build planner identity resolve rejection across settings scope", () => {
  const fallbackIdentity = {
    character_name: "Alice",
    server_name: "Unknown",
    character_id: "Alice@Unknown",
    source: "unknown_fallback",
  };

  function cachedFallbackStore(handlers: Record<string, BackendHandler>) {
    const { store, settings } = setupStore();
    settings.installFromBackend(
      { ...backendSettings("Alice"), active_server_name: null } as never,
      true,
    );
    installBackend(handlers);
    return { store, settings };
  }

  it("refuses to create under the pre-switch identity when resolve rejects after a switch", async () => {
    const gate = Promise.withResolvers<typeof fallbackIdentity>();
    let resolveCalls = 0;
    let createCalls = 0;
    const { store, settings } = cachedFallbackStore({
      ...baseHandlers([], () => makeFull(PRESET_A)),
      resolve_build_planner_character_identity: () => {
        resolveCalls++;
        return resolveCalls === 1 ? fallbackIdentity : gate.promise;
      },
      create_build_preset: () => {
        createCalls++;
        return PRESET_A.id;
      },
      get_build_presets: () => [],
    });
    await store.resolveCharacterIdentity();
    assert.equal(store.characterId, "Alice@Unknown");

    const pending = store.createPreset("New");
    await flush();
    settings.installFromBackend(backendSettings("Bob"), true);
    gate.reject(new Error("identity lookup failed"));

    await assert.rejects(pending, /identity lookup failed/);
    assert.equal(createCalls, 0, "no mutation under the pre-switch character");
  });

  it("refuses to load presets under the pre-switch identity when resolve rejects after a switch", async () => {
    const gate = Promise.withResolvers<typeof fallbackIdentity>();
    let resolveCalls = 0;
    const listCharacterIds: string[] = [];
    const { store, settings } = cachedFallbackStore({
      ...baseHandlers([], () => makeFull(PRESET_A)),
      resolve_build_planner_character_identity: () => {
        resolveCalls++;
        return resolveCalls === 1 ? fallbackIdentity : gate.promise;
      },
      get_build_presets: (args) => {
        listCharacterIds.push(String(args.characterId ?? ""));
        return [];
      },
    });
    await store.resolveCharacterIdentity();

    const pending = store.loadPresets();
    await flush();
    settings.installFromBackend(backendSettings("Bob"), true);
    gate.reject(new Error("identity lookup failed"));

    await assert.rejects(pending, /identity lookup failed/);
    assert.deepEqual(
      listCharacterIds,
      [],
      "no preset read under the pre-switch character",
    );
  });

  it("abandons createPreset before mutation when a settings switch resolves a new character", async () => {
    const aliceIdentity = {
      character_name: "Alice",
      server_name: "Dreva",
      character_id: "Alice@Dreva",
      source: "latest_snapshot",
    };
    const bobIdentity = {
      character_name: "Bob",
      server_name: "Dreva",
      character_id: "Bob@Dreva",
      source: "latest_snapshot",
    };
    const aliceGate = Promise.withResolvers<typeof aliceIdentity>();
    let createCalls = 0;
    const { store, settings } = setupStore();
    installBackend({
      ...baseHandlers([], () => makeFull(PRESET_A)),
      resolve_build_planner_character_identity: (
        args: Record<string, unknown>,
      ) => (args.characterName === "Bob" ? bobIdentity : aliceGate.promise),
      create_build_preset: () => {
        createCalls++;
        return PRESET_A.id;
      },
      get_build_presets: () => [],
    });

    const pending = store.createPreset("New");
    await flush();
    settings.installFromBackend(backendSettings("Bob"), true);
    await store.resolveCharacterIdentity();
    assert.equal(store.characterId, "Bob@Dreva");

    aliceGate.resolve(aliceIdentity);
    await assert.rejects(pending);
    assert.equal(
      createCalls,
      0,
      "stale create must not mutate the newly resolved character",
    );
  });

  it("abandons importPreset before mutation when an old resolve rejects after a new scope resolves", async () => {
    const bobIdentity = {
      character_name: "Bob",
      server_name: "Dreva",
      character_id: "Bob@Dreva",
      source: "latest_snapshot",
    };
    const aliceGate = Promise.withResolvers<typeof bobIdentity>();
    let importCalls = 0;
    const { store, settings } = setupStore();
    installBackend({
      ...baseHandlers([], () => makeFull(PRESET_A)),
      resolve_build_planner_character_identity: (
        args: Record<string, unknown>,
      ) => (args.characterName === "Bob" ? bobIdentity : aliceGate.promise),
      import_build_preset: () => {
        importCalls++;
        return PRESET_A.id;
      },
      get_build_presets: () => [],
    });

    const pending = store.importPreset("encoded");
    await flush();
    settings.installFromBackend(backendSettings("Bob"), true);
    await store.resolveCharacterIdentity();
    aliceGate.reject(new Error("old identity failed"));

    await assert.rejects(pending, /old identity failed/);
    assert.equal(
      importCalls,
      0,
      "stale import must not mutate the newly resolved character",
    );
  });

  it("abandons clonePreset before mutation when a settings switch resolves a new character", async () => {
    const aliceIdentity = {
      character_name: "Alice",
      server_name: "Dreva",
      character_id: "Alice@Dreva",
      source: "latest_snapshot",
    };
    const bobIdentity = {
      character_name: "Bob",
      server_name: "Dreva",
      character_id: "Bob@Dreva",
      source: "latest_snapshot",
    };
    const aliceGate = Promise.withResolvers<typeof aliceIdentity>();
    let cloneCalls = 0;
    const { store, settings } = setupStore();
    installBackend({
      ...baseHandlers([], () => makeFull(PRESET_A)),
      resolve_build_planner_character_identity: (
        args: Record<string, unknown>,
      ) => (args.characterName === "Bob" ? bobIdentity : aliceGate.promise),
      clone_build_preset: () => {
        cloneCalls++;
        return PRESET_B.id;
      },
      get_build_presets: () => [],
    });

    const pending = store.clonePreset(PRESET_A.id, "Clone");
    await flush();
    settings.installFromBackend(backendSettings("Bob"), true);
    await store.resolveCharacterIdentity();
    aliceGate.resolve(aliceIdentity);

    await assert.rejects(pending);
    assert.equal(cloneCalls, 0, "stale clone must not mutate the database");
  });

  it("does not load presets under a new character after an old resolve is superseded", async () => {
    const aliceIdentity = {
      character_name: "Alice",
      server_name: "Dreva",
      character_id: "Alice@Dreva",
      source: "latest_snapshot",
    };
    const bobIdentity = {
      character_name: "Bob",
      server_name: "Dreva",
      character_id: "Bob@Dreva",
      source: "latest_snapshot",
    };
    const aliceGate = Promise.withResolvers<typeof aliceIdentity>();
    const listCharacterIds: string[] = [];
    const { store, settings } = setupStore();
    installBackend({
      ...baseHandlers([], () => makeFull(PRESET_A)),
      resolve_build_planner_character_identity: (
        args: Record<string, unknown>,
      ) => (args.characterName === "Bob" ? bobIdentity : aliceGate.promise),
      get_build_presets: (args) => {
        listCharacterIds.push(String(args.characterId ?? ""));
        return [];
      },
    });

    const pending = store.loadPresets();
    await flush();
    settings.installFromBackend(backendSettings("Bob"), true);
    await store.resolveCharacterIdentity();
    aliceGate.resolve(aliceIdentity);

    await pending;
    assert.deepEqual(
      listCharacterIds,
      [],
      "superseded load must not read the newly resolved character",
    );
  });

  it("creates with the cached fallback identity when the pre-create refresh rejects in the same scope", async () => {
    const preset = { ...makePreset(10, "New"), character_id: "Alice@Unknown" };
    const gate = Promise.withResolvers<typeof fallbackIdentity>();
    let resolveCalls = 0;
    let createCharacterId = "";
    const { store } = cachedFallbackStore({
      ...baseHandlers([preset], () => makeFull(preset)),
      resolve_build_planner_character_identity: () => {
        resolveCalls++;
        return resolveCalls === 1 ? fallbackIdentity : gate.promise;
      },
      create_build_preset: (args) => {
        const input = args.input as { character_id?: string };
        createCharacterId = input.character_id ?? "";
        return preset.id;
      },
      get_build_presets: () => [preset],
      get_build_preset_full: () => makeFull(preset),
      apply_remembered_gear: () => ({ applied: 0, skipped: [] }),
    });
    await store.resolveCharacterIdentity();

    const pending = store.createPreset("New");
    await flush();
    gate.reject(new Error("identity lookup failed"));
    const id = await pending;

    assert.equal(id, preset.id);
    assert.equal(createCharacterId, "Alice@Unknown");
    assert.equal(store.activePreset?.id, preset.id);
  });
});

describe("build planner clear slot item", () => {
  it("clears the Head item with its augment and CP recipe while keeping its regular mod", async () => {
    const preset: BuildPreset = { ...PRESET_A, name: "Clear" };
    const headItem: BuildPresetSlotItem = {
      preset_id: preset.id,
      equip_slot: "Head",
      item_id: 101,
      item_name: "Dropped Helm",
      slot_level: 90,
      slot_rarity: "Epic",
      is_crafted: false,
      is_masterwork: false,
      slot_skill_primary: null,
      slot_skill_secondary: null,
    };
    const full: BuildPresetFull = {
      preset,
      mods: [
        {
          id: 20,
          preset_id: preset.id,
          equip_slot: "Head",
          power_name: "HeadRegular",
          tier: 3,
          is_augment: false,
          sort_order: 0,
        },
        {
          id: 21,
          preset_id: preset.id,
          equip_slot: "Head",
          power_name: "HeadAugment",
          tier: 3,
          is_augment: true,
          sort_order: 1,
        },
      ],
      slot_items: [headItem],
      abilities: [],
      cp_recipes: [
        {
          id: 30,
          preset_id: preset.id,
          equip_slot: "Head",
          recipe_id: 5,
          recipe_name: "HeadFree",
          cp_cost: 0,
          effect_type: "crafting_enhancement",
          effect_key: "head_free",
          sort_order: 0,
        },
      ],
    };
    const savedInputs: SavePresetFullInput[] = [];
    const { store } = setupStore();
    const backend = installBackend({
      ...baseHandlers([preset], () => full),
      save_preset_full: (args) => {
        savedInputs.push(args.input as SavePresetFullInput);
        return full;
      },
    });

    await store.selectPreset(preset);
    assert.equal(store.writeError, null);
    await store.clearSlotItem("Head");

    assert.equal(store.writeError, null);
    const saves = backend.calls.filter(
      (call) => call.cmd === "save_preset_full",
    );
    assert.equal(saves.length, 1, "clearing Head commits one save");
    assert.equal(savedInputs.length, 1);
    const input = savedInputs[0];
    assert.deepEqual(input.slot_items, []);
    assert.equal(input.mods.length, 1);
    assert.equal(input.mods[0].power_name, "HeadRegular");
    assert.equal(input.mods[0].is_augment, false);
    assert.deepEqual(input.cp_recipes, []);
  });
});
