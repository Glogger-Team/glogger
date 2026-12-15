import { computed, ref, watch } from "vue";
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

interface AutoWatchPrefs {
  futureSkills: string[];
  [key: string]: unknown;
}

// Shared session state (module scope — every useAutoSkillbookWatch()
// instance mirrors the same set; see the note at first use below).
const REBUILD_DEBOUNCE_MS = 750;
const REBUILD_MAX_WAIT_MS = 3000;

const ephemeralRules = ref<WatchRule[]>([]);
const rebuilding = ref(false);
const REBUILD_MAX_RETRIES = 3;
let rebuildTimer: ReturnType<typeof setTimeout> | undefined = undefined;
let firstPendingAt = 0;
let backoffArmed = false;
let rebuildRetryCount = 0;
let exhaustedRearmUsed = false;
let needsRebuild = false;

// Installation flags live on globalThis so an HMR re-evaluation cannot
// register a second listener or controls watcher for the same page.
const AUTO_WATCH_INSTALL_KEY = Symbol.for("glogger.autoWatch.install");
const LISTENER_MAX_RETRIES = 3;
interface AutoWatchInstallState {
  listenersInstalling: boolean;
  listenerInstalled: boolean;
  controlsWatchInstalled: boolean;
  watchersInstalled: boolean;
  listenerRetryCount: number;
  listenerRetryTimer?: ReturnType<typeof setTimeout>;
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
  listenerRetryCount: 0,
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
      ephemeralRules.value = await invoke<WatchRule[]>(
        "get_ephemeral_auto_rules",
      );
    } catch (e) {
      console.error("[auto-watch] Failed to read session set:", e);
    }
  }

  async function setSessionRules(rules: WatchRule[]): Promise<void> {
    await invoke("set_ephemeral_auto_rules", { rules });
    ephemeralRules.value = [...rules];
  }

  async function rebuildAutoWatch(): Promise<void> {
    // A direct rebuild during backoff must not bypass the wait. Only the
    // retry callback (which clears backoffArmed) may enter now.
    if (backoffArmed) {
      needsRebuild = true;
      return;
    }
    // A startup / post-backoff rebuild supersedes a pending debounce.
    if (rebuildTimer !== undefined) {
      clearTimeout(rebuildTimer);
      rebuildTimer = undefined;
    }
    if (rebuilding.value) {
      // A control/identity edit landed mid-rebuild: re-run once after this
      // pass so the edit is never silently dropped (a dropped toggle-OFF
      // would leave the matcher active while the UI says off).
      needsRebuild = true;
      return;
    }
    rebuilding.value = true;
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
      // Keep the max-wait anchor and retry with bounded backoff so a
      // transient failure cannot drop the pending trigger, but a persistent
      // one cannot spin forever.
      if (rebuildRetryCount < REBUILD_MAX_RETRIES) {
        rebuildRetryCount++;
        if (firstPendingAt === 0) firstPendingAt = Date.now();
        const wait = Math.min(750 * 2 ** (rebuildRetryCount - 1), 3000);
        // A trigger may have armed a timer during the failing pass; do not
        // orphan it or let its callback clobber the retry handle.
        if (rebuildTimer !== undefined) {
          clearTimeout(rebuildTimer);
          rebuildTimer = undefined;
        }
        backoffArmed = true;
        rebuildTimer = setTimeout(() => {
          rebuildTimer = undefined;
          backoffArmed = false;
          void rebuildAutoWatch();
        }, wait);
      } else {
        firstPendingAt = 0;
        console.error("[auto-watch] Rebuild retries exhausted:", e);
      }
    } finally {
      rebuilding.value = false;
      if (!failed) {
        rebuildRetryCount = 0;
        exhaustedRearmUsed = false;
        // A trigger that armed a debounce during this pass is still pending:
        // convert it to a rerun instead of dropping it when clearing the timer.
        if (rebuildTimer !== undefined) {
          needsRebuild = true;
          clearTimeout(rebuildTimer);
          rebuildTimer = undefined;
        }
        firstPendingAt = 0;
        backoffArmed = false;
      }
      if (needsRebuild) {
        needsRebuild = false;
        // A pending backoff already covers the trigger; do not bypass it.
        if (!backoffArmed) await rebuildAutoWatch();
      }
    }
  }

  /**
   * Trailing debounce with a hard max-wait: sustained XP ticks keep resetting
   * the 750 ms tail, but the gated set still refreshes within 3 s of the first
   * pending trigger.
   */
  function scheduleRebuild(newEpisode = false): void {
    if (newEpisode) {
      // Only an explicit user-control change can start a fresh episode.
      if (rebuildTimer !== undefined) {
        clearTimeout(rebuildTimer);
        rebuildTimer = undefined;
      }
      backoffArmed = false;
      rebuildRetryCount = 0;
      exhaustedRearmUsed = false;
      firstPendingAt = 0;
      needsRebuild = false;
    }
    if (backoffArmed) {
      // Backoff owns the episode; never cancel its timer.
      needsRebuild = true;
      return;
    }
    if (rebuildRetryCount >= REBUILD_MAX_RETRIES) {
      // Exhausted episode: consume the tick instead of leaving an unconsumed
      // needsRebuild. One new bounded episode may be re-armed with a timer
      // (never immediate recursion); further ticks are ignored until then.
      needsRebuild = false;
      if (!exhaustedRearmUsed) {
        exhaustedRearmUsed = true;
        rebuildRetryCount = 0;
        firstPendingAt = Date.now();
        if (rebuildTimer !== undefined) {
          clearTimeout(rebuildTimer);
          rebuildTimer = undefined;
        }
        rebuildTimer = setTimeout(() => {
          rebuildTimer = undefined;
          void rebuildAutoWatch();
        }, 1000);
      }
      return;
    }
    if (rebuildRetryCount > 0) {
      // A failing episode is active whenever the retry counter is nonzero;
      // its in-flight pass reads fresh state, so ticks only set needsRebuild.
      needsRebuild = true;
      return;
    }
    const now = Date.now();
    if (firstPendingAt === 0) firstPendingAt = now;
    clearTimeout(rebuildTimer);
    const remaining = REBUILD_MAX_WAIT_MS - (now - firstPendingAt);
    rebuildTimer = setTimeout(
      () => {
        rebuildTimer = undefined;
        void rebuildAutoWatch();
      },
      Math.max(0, Math.min(REBUILD_DEBOUNCE_MS, remaining)),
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
      install.listenerRetryCount = 0;
      if (install.listenerRetryTimer !== undefined) {
        clearTimeout(install.listenerRetryTimer);
        install.listenerRetryTimer = undefined;
      }
      // A late attach may have missed imports while controls-only; rebuild.
      if (lateAttach) scheduleRebuild(true);
    } catch (e) {
      console.error("[auto-watch] Failed to register skills listener:", e);
      if (install.listenerRetryCount < LISTENER_MAX_RETRIES) {
        install.listenerRetryCount++;
        const wait = 1000 * 2 ** (install.listenerRetryCount - 1);
        if (install.listenerRetryTimer !== undefined) {
          clearTimeout(install.listenerRetryTimer);
          install.listenerRetryTimer = undefined;
        }
        install.listenerRetryTimer = setTimeout(() => {
          install.listenerRetryTimer = undefined;
          void ensureSkillsListener();
        }, wait);
      }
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
        install.listenerRetryCount = 0;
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
    ephemeralRules,
    rebuilding,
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
