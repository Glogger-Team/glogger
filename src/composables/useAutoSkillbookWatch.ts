import { computed, ref, watch, type Ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  useSettingsStore,
  type SettingsSaveResult,
} from "../stores/settingsStore";
import { useGameDataStore } from "../stores/gameDataStore";
import { useViewPrefs } from "./useViewPrefs";
import type { WatchRule } from "../types/database";
import type { SkillInfo } from "../types/gameData";
// Specta-generated from `SkillWatchInput` in skillbook_watch.rs (freshness
// pinned by `test_skillbook_watch_specta_bindings_are_fresh`).
import type { SkillWatchInput } from "../types/skillbookWatch.specta";
// All retry/debounce/episode decisions live in the pure scheduler; this file
// only owns Vue state, timers, listeners and Tauri calls. Pure mapping and
// listener/timer wiring live in autoSkillbookAdapter.
import {
  clearListenerRetryTimer,
  collectSkillWatchInputs,
  createSkillsListenerAdapter,
  dispatchSchedulerInput,
  enabledRuleConditionValues,
  loadKnownAbilityKeys,
  loadOwnedItemNames,
  loadTrainedSkillInputs,
  type AutoWatchTimerDeps,
  type AutoWatchTimeout,
} from "./autoSkillbookAdapter";
import {
  createSchedulerState,
  type AutoSkillbookSchedulerInput,
  type AutoSkillbookSchedulerState,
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
  scheduler: AutoSkillbookSchedulerState;
  rebuildTimer?: AutoWatchTimeout;
  rebuildTimerFromBackoff: boolean;
  listenerRetryTimer?: AutoWatchTimeout;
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
    return loadTrainedSkillInputs(requireIdentity(), invoke);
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
    const identity = requireIdentity();
    const [knownAbilities, ownedNames] = await Promise.all([
      loadKnownAbilityKeys(identity, invoke),
      loadOwnedItemNames(identity, invoke),
    ]);
    // Dedupe against ENABLED persisted (manual) rules: same book never double-fires.
    // Disabled rules fire nothing, so they must not suppress the auto twin either.
    const existingNames = enabledRuleConditionValues(s.watchRules);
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

  const skillsListener = createSkillsListenerAdapter(install, {
    listen,
    dispatch: (input) => dispatch(input),
    scheduleRebuild: () => scheduleRebuild(),
    isLateAttach: () => install.watchersInstalled,
    clearListenerRetryTimer: () => clearListenerRetryTimer(session, timerDeps),
    logError: (message, error) => console.error(message, error),
    now: () => Date.now(),
  });
  const ensureSkillsListener = skillsListener.ensureSkillsListener;

  const timerDeps: AutoWatchTimerDeps = {
    setTimeoutFn: (cb, delayMs) => setTimeout(cb, delayMs),
    clearTimeoutFn: (handle) => clearTimeout(handle),
    onRebuildTimer: (fromBackoff) => {
      void rebuildAutoWatch(fromBackoff);
    },
    onListenerRetryTimer: () => {
      void ensureSkillsListener();
    },
  };

  /** Feed one input to the pure scheduler and execute its timer actions. */
  function dispatch(input: AutoSkillbookSchedulerInput): SchedulerAction[] {
    return dispatchSchedulerInput(session, input, timerDeps);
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
      const skills = await collectSkillWatchInputs(
        requireIdentity(),
        invoke,
        prefs.value.futureSkills,
      );
      const rules = await suggestFor(skills);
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
        clearListenerRetryTimer(session, timerDeps);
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

  function requireSaved(result: SettingsSaveResult) {
    if (!result.ok && !result.superseded) throw new Error(result.error);
  }

  async function setAutoWatchEnabled(on: boolean): Promise<void> {
    requireSaved(
      await settingsStore.updateSettings({ autoSkillbookWatchEnabled: on }),
    );
  }

  async function setAutoSoundEnabled(on: boolean): Promise<void> {
    requireSaved(
      await settingsStore.updateSettings({ autoSkillbookSoundEnabled: on }),
    );
  }

  const blockedSkills = computed(
    () => settingsStore.settings.autoSkillbookBlockedSkills,
  );

  async function setBlockedSkills(skills: string[]): Promise<void> {
    requireSaved(
      await settingsStore.updateSettings({
        autoSkillbookBlockedSkills: skills,
      }),
    );
  }

  const dismissals = computed(
    () => settingsStore.settings.autoSkillbookDismissals,
  );

  async function dismissBook(name: string): Promise<void> {
    const needle = name.toLowerCase();
    const cur = settingsStore.settings.autoSkillbookDismissals;
    if (cur.some((n) => n.toLowerCase() === needle)) return;
    requireSaved(
      await settingsStore.updateSettings({
        autoSkillbookDismissals: [...cur, name],
      }),
    );
  }

  async function undismissBook(name: string): Promise<void> {
    const needle = name.toLowerCase();
    requireSaved(
      await settingsStore.updateSettings({
        autoSkillbookDismissals:
          settingsStore.settings.autoSkillbookDismissals.filter(
            (n) => n.toLowerCase() !== needle,
          ),
      }),
    );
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
