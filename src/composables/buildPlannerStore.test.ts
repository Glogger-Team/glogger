/**
 * Store-level pins for the build planner create-flow state guards: the
 * remembered-gear apply gate is per preset (other presets stay editable, the
 * target preset rejects stale pre-apply edits across switch-away/back) and a
 * mid-create character switch abandons the captured-identity apply/prompt.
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
import type {
  BuildPreset,
  BuildPresetFull,
  BuildPresetSlotItem,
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

function baseHandlers(
  presets: BuildPreset[],
  fullFor: (presetId: number) => BuildPresetFull,
): Record<string, BackendHandler> {
  return {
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
