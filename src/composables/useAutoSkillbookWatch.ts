import { computed, ref, watch, type Ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useSettingsStore } from "../stores/settingsStore";
import { useGameDataStore } from "../stores/gameDataStore";
import { useViewPrefs } from "./useViewPrefs";
import type {
  CharacterSnapshotSummary,
  SnapshotSkillAbility,
  WatchRule,
} from "../types/database";
import type {
  GameStateInventoryItem,
  GameStateSkill,
  GameStateStorageItem,
} from "../types/gameState";
import type { SkillInfo } from "../types/gameData";
// Specta-generated from `SkillWatchInput` in skillbook_watch.rs (freshness
// pinned by `test_skillbook_watch_specta_bindings_are_fresh`).
import type { SkillWatchInput } from "../types/skillbookWatch.specta";
// All retry/debounce/episode decisions live in the pure scheduler; this file
// only owns Vue state, timers, listeners and Tauri calls.
import {
  createSchedulerState,
  reduceScheduler,
  type AutoSkillbookSchedulerInput,
  type SchedulerAction,
} from "./autoSkillbookScheduler";

interface AutoWatchPrefs {
  futureSkills: string[];
  [key: string]: unknown;
}

// Shared session state (every useAutoSkillbookWatch() instance mirrors the
// same set). Held on globalThis so Vite HMR re-executing this module cannot
// reset the scheduler/timers mid-session — the install flags below use the
// same pattern for listeners/watchers.
const AUTO_WATCH_SESSION_KEY = Symbol.for("glogger.autoWatch.session");
interface AutoWatchSessionState {
  ephemeralRules: Ref<WatchRule[]>;
  rebuilding: Ref<boolean>;
  scheduler: ReturnType<typeof createSchedulerState>;
  rebuildTimer?: ReturnType<typeof setTimeout>;
  rebuildTimerFromBackoff: boolean;
  listenerRetryTimer?: ReturnType<typeof setTimeout>;
}
const sessionScope = globalThis as unknown as Record<
  symbol,
  AutoWatchSessionState | undefined
>;
const session: AutoWatchSessionState = sessionScope[AUTO_WATCH_SESSION_KEY] ?? {
  ephemeralRules: ref<WatchRule[]>([]),
  rebuilding: ref(false),
  scheduler: createSchedulerState(),
  rebuildTimerFromBackoff: false,
};
sessionScope[AUTO_WATCH_SESSION_KEY] = session;

// Installation flags live on globalThis so an HMR re-evaluation cannot
// register a second listener or controls watcher for the same page.
const AUTO_WATCH_INSTALL_KEY = Symbol.for("glogger.autoWatch.install");
interface AutoWatchInstallState {
  listenersInstalling: boolean;
  listenerInstalled: boolean;
  controlsWatchInstalled: boolean;
  watchersInstalled: boolean;
  listenerAttaching: boolean;
}
const installScope = globalThis as unknown as Record<
  symbol,
  AutoWatchInstallState | undefined
>;
const install: AutoWatchInstallState = installScope[AUTO_WATCH_INSTALL_KEY] ?? {
  listenersInstalling: false,
  listenerInstalled: false,
  controlsWatchInstalled: false,
  watchersInstalled: false,
  listenerAttaching: false,
};
installScope[AUTO_WATCH_INSTALL_KEY] = install;

/**
 * Auto-watch skillbooks (TODO #17) — composition over the landed pieces.
 *
 * Two modes, both generating an in-memory session set held backend-side
 * (never persisted — manual `watchRules` are the only persisted rules):
 * (1) books for currently-trained skills (live game-state skills),
 * (2) "future skill" mode: the player-selected skill list (persisted in
 * viewPreferences) is watched even when the level is too low to use the book.
 *
 * "Learnable" filtering (known abilities + owned books) and the skill-level
 * gate (mode 1 only) run in the backend `suggest_auto_skillbook_rules`
 * command; this composable only gathers its inputs from the already-scoped
 * commands, including each trained skill's current level.
 */
export function useAutoSkillbookWatch() {
  const settingsStore = useSettingsStore();
  const gameData = useGameDataStore();
  const { prefs, update } = useViewPrefs<AutoWatchPrefs>("watchwords-auto", {
    futureSkills: [],
  });

  const characterName = computed(
    () => settingsStore.settings.activeCharacterName,
  );
  const serverName = computed(() => settingsStore.settings.activeServerName);

  function requireIdentity(): {
    characterName: string;
    serverName: string;
  } | null {
    const character = characterName.value;
    const server = serverName.value;
    if (!character || !server) return null;
    return { characterName: character, serverName: server };
  }

  /**
   * Mode (1) input: live trained-skill names *with their current levels* for
   * the active character+server. The backend uses the level to drop books the
   * character cannot use yet.
   */
  async function loadTrainedSkills(): Promise<SkillWatchInput[]> {
    const identity = requireIdentity();
    if (!identity) return [];
    const skills = await invoke<GameStateSkill[]>(
      "get_game_state_skills",
      identity,
    );
    return skills.map((s) => ({
      skill: s.skill_name,
      level: s.level,
      explicit_future: false,
    }));
  }

  /** Known ability keys from the latest character report snapshot. Empty when no report exists. */
  async function loadKnownAbilities(): Promise<string[]> {
    const identity = requireIdentity();
    if (!identity) return [];
    const snapshots = await invoke<CharacterSnapshotSummary[]>(
      "get_character_snapshots",
      {
        characterName: identity.characterName,
        serverName: identity.serverName,
      },
    );
    if (snapshots.length === 0) return [];
    // get_character_snapshots returns timestamp DESC, so index 0 is the
    // latest — never max id (a never-before-seen older report can insert
    // with a fresh id and outrank the true latest).
    const abilities = await invoke<SnapshotSkillAbility[]>(
      "get_snapshot_skill_abilities",
      {
        snapshotId: snapshots[0].id,
      },
    );
    return abilities.map((a) => a.ability_key);
  }

  /** Owned book names from live inventory + storage (any case; backend matches case-insensitively). */
  async function loadOwnedNames(): Promise<string[]> {
    const identity = requireIdentity();
    if (!identity) return [];
    const [inventory, storage] = await Promise.all([
      invoke<GameStateInventoryItem[]>("get_game_state_inventory", identity),
      invoke<GameStateStorageItem[]>("get_game_state_storage", identity),
    ]);
    return [
      ...inventory.map((i) => i.item_name),
      ...storage.map((s) => s.item_name),
    ];
  }

  /** All CDN skills for the mode-(2) picker (display names). */
  async function loadAllSkillNames(): Promise<string[]> {
    const skills: SkillInfo[] = await gameData.getAllSkills();
    return skills.map((s) => s.name).sort((a, b) => a.localeCompare(b));
  }

  /**
   * Suggest session rules for `skills`: gathers known/owned/manual inputs,
   * then delegates mapping + filtering + rule-building to the backend.
   * Throws when no character+server is active. Nothing is persisted.
   */
  async function suggestFor(skills: SkillWatchInput[]): Promise<WatchRule[]> {
    if (!requireIdentity()) {
      throw new Error("Select a character and server first.");
    }
    if (skills.length === 0) return [];
    const s = settingsStore.settings;
    const [knownAbilities, ownedNames] = await Promise.all([
      loadKnownAbilities(),
      loadOwnedNames(),
    ]);
    // Dedupe against ENABLED persisted (manual) rules: same book never double-fires.
    // Disabled rules fire nothing, so they must not suppress the auto twin either.
    const existingNames = s.watchRules
      .filter((r) => r.enabled)
      .flatMap((r) => r.conditions.map((c) => c.value));
    return invoke<WatchRule[]>("suggest_auto_skillbook_rules", {
      skills,
      blockedSkills: s.autoSkillbookBlockedSkills,
      knownAbilities,
      ownedNames,
      dismissedNames: s.autoSkillbookDismissals,
      existingNames,
      soundEnabled: s.autoSkillbookSoundEnabled ?? false,
      enabled: s.autoSkillbookWatchEnabled,
      nextId: Date.now(),
    });
  }

  // ── Ephemeral session set ─────────────────────────────────────────────
  // State lives at module scope above (shared across instances); these fns
  // operate on it. Rebuilt at session load and on character switch via
  // initAutoWatch(), plus on any control/input change (debounced).

  async function refreshEphemeral(): Promise<void> {
    try {
      session.ephemeralRules.value = await invoke<WatchRule[]>(
        "get_ephemeral_auto_rules",
      );
    } catch (e) {
      console.error("[auto-watch] Failed to read session set:", e);
    }
  }

  async function setSessionRules(rules: WatchRule[]): Promise<void> {
    await invoke("set_ephemeral_auto_rules", { rules });
    session.ephemeralRules.value = [...rules];
  }

  /** Feed one input to the pure scheduler and execute its timer actions. */
  function dispatch(input: AutoSkillbookSchedulerInput): SchedulerAction[] {
    const result = reduceScheduler(session.scheduler, input);
    session.scheduler = result.state;
    for (const action of result.actions) {
      if (action.type !== "schedule") continue;
      if (action.channel === "listener") {
        if (session.listenerRetryTimer !== undefined)
          clearTimeout(session.listenerRetryTimer);
        session.listenerRetryTimer = setTimeout(() => {
          session.listenerRetryTimer = undefined;
          void ensureSkillsListener();
        }, action.delayMs);
      } else {
        if (session.rebuildTimer !== undefined)
          clearTimeout(session.rebuildTimer);
        session.rebuildTimerFromBackoff = action.fromBackoff ?? false;
        session.rebuildTimer = setTimeout(() => {
          const fromBackoff = session.rebuildTimerFromBackoff;
          session.rebuildTimer = undefined;
          session.rebuildTimerFromBackoff = false;
          void rebuildAutoWatch(fromBackoff);
        }, action.delayMs);
      }
    }
    return result.actions;
  }

  async function rebuildAutoWatch(fromBackoff = false): Promise<void> {
    const proceed = dispatch({
      type: "rebuildStart",
      now: Date.now(),
      fromBackoff,
    });
    if (!proceed.some((action) => action.type === "rebuild")) return;
    if (session.rebuildTimer !== undefined) {
      clearTimeout(session.rebuildTimer);
      session.rebuildTimer = undefined;
    }
    session.rebuilding.value = true;
    let failed = false;
    try {
      const s = settingsStore.settings;
      if (!s.autoSkillbookWatchEnabled || !requireIdentity()) {
        // Toggle OFF (or no character): zero generation, manual unaffected.
        await setSessionRules([]);
        return;
      }
      const trained = await loadTrainedSkills();
      // Explicit future picks carry their own bypass flag; the backend gate is
      // order-independent (a future-key set), so input order is not load-bearing.
      const selected: SkillWatchInput[] = prefs.value.futureSkills.map(
        (skill) => ({ skill, level: 0, explicit_future: true }),
      );
      const rules = await suggestFor([...trained, ...selected]);
      await setSessionRules(rules);
    } catch (e) {
      failed = true;
      console.error("[auto-watch] Rebuild failed:", e);
      dispatch({ type: "rebuildFailure", now: Date.now() });
    } finally {
      session.rebuilding.value = false;
      if (!failed) {
        const actions = dispatch({ type: "rebuildSuccess", now: Date.now() });
        if (actions.some((action) => action.type === "rebuild")) {
          void rebuildAutoWatch();
        }
      }
    }
  }

  /** Trigger a rebuild; only controls may start a genuinely new episode. */
  function scheduleRebuild(newEpisode = false): void {
    dispatch(
      newEpisode
        ? { type: "controlChange", now: Date.now() }
        : { type: "tick", now: Date.now() },
    );
  }

  /** Single listener attempt. The unlisten handle is deliberately discarded
   * for the app session; the install flags above prevent HMR duplicates. */
  async function attachSkillsListener(): Promise<void> {
    await listen<string[]>("game-state-updated", (event) => {
      if (event.payload.includes("skills")) scheduleRebuild();
    });
  }

  /** Register the skills-domain listener with bounded background retries.
   * Never throws: a failed listener degrades to controls-only auto-watch
   * while later attempts restore the live-domain trigger. */
  async function ensureSkillsListener(): Promise<void> {
    if (install.listenerInstalled || install.listenerAttaching) return;
    const lateAttach = install.watchersInstalled;
    install.listenerAttaching = true;
    try {
      await attachSkillsListener();
      install.listenerInstalled = true;
      if (session.listenerRetryTimer !== undefined) {
        clearTimeout(session.listenerRetryTimer);
        session.listenerRetryTimer = undefined;
      }
      dispatch({
        type: "listenerAttachResult",
        ok: true,
        lateAttach,
        now: Date.now(),
      });
    } catch (e) {
      console.error("[auto-watch] Failed to register skills listener:", e);
      dispatch({
        type: "listenerAttachResult",
        ok: false,
        lateAttach,
        now: Date.now(),
      });
    } finally {
      install.listenerAttaching = false;
    }
  }

  /** Install once (called from startup after game state is ready): attempt
   * the live skills listener, then install the controls watcher and the
   * initial rebuild regardless of that attempt's outcome. */
  async function initAutoWatch(): Promise<void> {
    if (install.listenersInstalling) return;
    if (install.watchersInstalled) {
      // Production calls init once; this path is for HMR / manual re-init.
      // It can restore a listener whose bounded retries were exhausted, and
      // ensureSkillsListener schedules a catch-up rebuild on late success.
      if (!install.listenerInstalled) {
        if (session.listenerRetryTimer !== undefined) {
          clearTimeout(session.listenerRetryTimer);
          session.listenerRetryTimer = undefined;
        }
        // Give an exhausted listener a fresh bounded retry episode.
        dispatch({ type: "listenerRetryReset", now: Date.now() });
        void ensureSkillsListener();
      }
      return;
    }
    install.listenersInstalling = true;
    try {
      await ensureSkillsListener();
      if (!install.controlsWatchInstalled) {
        watch(
          () => [
            settingsStore.settings.activeCharacterName,
            settingsStore.settings.activeServerName,
            settingsStore.settings.autoSkillbookWatchEnabled,
            settingsStore.settings.autoSkillbookSoundEnabled,
            settingsStore.settings.autoSkillbookBlockedSkills,
            settingsStore.settings.autoSkillbookDismissals,
            settingsStore.settings.watchRules,
            prefs.value.futureSkills,
          ],
          () => scheduleRebuild(true),
          { deep: true },
        );
        install.controlsWatchInstalled = true;
      }
      install.watchersInstalled = true;
      await rebuildAutoWatch();
    } finally {
      install.listenersInstalling = false;
    }
  }

  // ── Persisted controls (the only persisted pieces besides manual rules)

  const autoWatchEnabled = computed(
    () => settingsStore.settings.autoSkillbookWatchEnabled,
  );
  const autoSoundEnabled = computed(
    () => settingsStore.settings.autoSkillbookSoundEnabled ?? false,
  );

  async function setAutoWatchEnabled(on: boolean): Promise<void> {
    await settingsStore.updateSettings({ autoSkillbookWatchEnabled: on });
  }

  async function setAutoSoundEnabled(on: boolean): Promise<void> {
    await settingsStore.updateSettings({ autoSkillbookSoundEnabled: on });
  }

  const blockedSkills = computed(
    () => settingsStore.settings.autoSkillbookBlockedSkills,
  );

  async function setBlockedSkills(skills: string[]): Promise<void> {
    await settingsStore.updateSettings({ autoSkillbookBlockedSkills: skills });
  }

  const dismissals = computed(
    () => settingsStore.settings.autoSkillbookDismissals,
  );

  async function dismissBook(name: string): Promise<void> {
    const needle = name.toLowerCase();
    const cur = settingsStore.settings.autoSkillbookDismissals;
    if (cur.some((n) => n.toLowerCase() === needle)) return;
    await settingsStore.updateSettings({
      autoSkillbookDismissals: [...cur, name],
    });
  }

  async function undismissBook(name: string): Promise<void> {
    const needle = name.toLowerCase();
    await settingsStore.updateSettings({
      autoSkillbookDismissals:
        settingsStore.settings.autoSkillbookDismissals.filter(
          (n) => n.toLowerCase() !== needle,
        ),
    });
  }

  function setFutureSkills(skills: string[]): void {
    update({ futureSkills: skills });
  }

  return {
    prefs,
    loadTrainedSkills,
    loadAllSkillNames,
    suggestFor,
    setFutureSkills,
    ephemeralRules: session.ephemeralRules,
    rebuilding: session.rebuilding,
    refreshEphemeral,
    rebuildAutoWatch,
    initAutoWatch,
    autoWatchEnabled,
    setAutoWatchEnabled,
    autoSoundEnabled,
    setAutoSoundEnabled,
    blockedSkills,
    setBlockedSkills,
    dismissals,
    dismissBook,
    undismissBook,
  };
}
