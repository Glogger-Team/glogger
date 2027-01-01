import { defineStore, acceptHMRUpdate } from "pinia";
import { ref, computed, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useSettingsStore, type BackendSettings } from "./settingsStore";
import { useGameDataStore } from "./gameDataStore";
import { useGameStateStore, isReplayChatStatusEvent } from "./gameStateStore";
import type {
  ChatStatusEvent,
  ReplayChatStatusEnvelope,
} from "./gameStateStore";
import { useCharacterStore } from "./characterStore";
import { useCoordinatorStore } from "./coordinatorStore";
import { useMarketStore } from "./marketStore";
import { useStallTrackerStore } from "./stallTrackerStore";
import { useDeathStore } from "./deathStore";
import type { EnemyKilledPayload } from "./combatStore";
import { useCombatStore } from "./combatStore";
import { useFarmingStore } from "./farmingStore";
import { useResuscitateStore } from "./resuscitateStore";
import { useWatchwordAlertStore } from "./watchwordAlertStore";
import { useAutoSkillbookWatch } from "../composables/useAutoSkillbookWatch";
import type { WatchRuleTriggered } from "../types/database";
import { useTimerStore } from "./timerStore";
import type { DamageOnPlayerPayload } from "../types/combat";

export type StartupPhase =
  | "splash"
  | "setup-path"
  | "setup-watchers"
  | "setup-character"
  | "select-character"
  | "loading"
  | "ready";

export interface GameDataPathValidation {
  path_exists: boolean;
  player_log_found: boolean;
  chat_logs_found: boolean;
  reports_found: boolean;
}

export interface DiscoveredCharacter {
  character_name: string;
  server_name: string;
  report_count: number;
  latest_report_time: string | null;
}

export interface UserCharacter {
  id: number;
  character_name: string;
  server_name: string;
  source: string;
  is_active: boolean;
  latest_report_time: string | null;
  last_login_time: string | null;
}

export interface StartupTask {
  label: string;
  status: "pending" | "running" | "done" | "error";
  detail?: string;
}

export interface ExpectedIdentity {
  character: string | null;
  server: string | null;
}

export type IdentityTransitionOperation =
  "switch" | "add" | "delete" | "rename";

export type IdentityTransitionPhase =
  "idle" | "pending" | "follow-failure" | "retryable-failure";

export interface IdentityTransitionWarning {
  message: string;
  target: ExpectedIdentity | null;
  operation: IdentityTransitionOperation | null;
  retryable: boolean;
}

export interface IdentityRetryRequest {
  operation: IdentityTransitionOperation;
  committed: boolean;
  character: string;
  server: string;
  newCharacter?: string;
  newServer?: string;
  deletedWasActive?: boolean;
  renamedWasActive?: boolean;
  previousIdentity?: ExpectedIdentity;
}

export interface IdentityTransitionState {
  phase: IdentityTransitionPhase;
  operation: IdentityTransitionOperation | null;
  busy: boolean;
  generation: number;
  target: ExpectedIdentity | null;
  warning: IdentityTransitionWarning | null;
  retry: IdentityRetryRequest | null;
}

export interface IdentityTransitionResult {
  ok: boolean;
  committed: boolean;
  tailStarted: boolean;
  tailCompleted: boolean;
  message?: string;
}

export const useStartupStore = defineStore("startup", () => {
  const phase = ref<StartupPhase>("splash");
  const pathValidation = ref<GameDataPathValidation | null>(null);
  /** Path the stored validation belongs to; a result for any other path is stale. */
  const pathValidationFor = ref("");
  const discoveredCharacters = ref<DiscoveredCharacter[]>([]);
  const userCharacters = ref<UserCharacter[]>([]);
  const serverList = ref<string[]>([]);
  const startupTasks = ref<StartupTask[]>([]);
  const error = ref<string | null>(null);
  // Surfaced load failures: an empty list must stay distinguishable from a
  // failed load (which previously rendered as "no characters found").
  const userCharactersError = ref("");
  const discoveredCharactersError = ref("");
  // Wizard watchers-step choices, hoisted so Back/forward navigation in the
  // wizard preserves them instead of remounting to hard-coded defaults.
  const setupAutoTailPlayerLog = ref(true);
  const setupAutoTailChat = ref(true);
  // Buffer for startup-detail events that arrive before tasks are created
  const lastDetailByTask: Record<number, string> = {};

  const settingsStore = useSettingsStore();
  const identityTransition = ref<IdentityTransitionState>({
    phase: "idle",
    operation: null,
    busy: false,
    generation: 0,
    target: null,
    warning: null,
    retry: null,
  });

  // A login/header switch or any other identity change invalidates a stale
  // warning/retry for the previous active identity.
  watch(
    [
      () => settingsStore.settings.activeCharacterName,
      () => settingsStore.settings.activeServerName,
    ],
    () => {
      const transition = identityTransition.value;
      if (!transition.warning && !transition.retry) return;
      identityTransition.value = {
        ...transition,
        phase: transition.busy ? "pending" : "idle",
        operation: transition.busy ? transition.operation : null,
        target: transition.busy ? transition.target : null,
        warning: null,
        retry: null,
      };
    },
    { flush: "sync" },
  );

  const isSetupWizard = computed(() => phase.value.startsWith("setup-"));

  /** Fire-and-forget startup log to the backend */
  function log(message: string) {
    invoke("log_startup", { message });
  }

  /** Start the deferred backfill chain once; the backend guard dedupes calls. */
  function startBackfills() {
    invoke("run_startup_backfills").catch((e) => {
      console.warn("Startup backfills failed to start:", e);
      log(`Startup backfills failed to start: ${e}`);
    });
  }

  const setupStepIndex = computed(() => {
    switch (phase.value) {
      case "setup-path":
        return 0;
      case "setup-watchers":
        return 1;
      case "setup-character":
        return 2;
      default:
        return -1;
    }
  });

  async function initialize() {
    // Register startup detail listener early so we catch events from
    // the Rust CDN background task that starts during Tauri setup()
    try {
      await listen<{ task: number; detail: string }>(
        "startup-detail",
        (event) => {
          const { task, detail } = event.payload;
          const t = startupTasks.value[task];
          if (t) {
            // Only update if the task is currently running
            if (t.status === "running") {
              updateTask(task, "running", detail);
            }
          } else {
            // Task not created yet — buffer the detail so it shows when task starts
            lastDetailByTask[task] = detail;
          }
        },
      );
      await listen<boolean>("startup-backfills-complete", (event) => {
        log(
          event.payload
            ? "Backfills complete"
            : "Backfills finished with errors",
        );
      });
    } catch (e) {
      // Listener registration is progress decoration; a failure here must not
      // blank the splash screen before the settings gate even runs.
      console.error("Failed to register startup listeners:", e);
      log(`Startup listener registration failed: ${e}`);
    }

    // Load settings first.
    if (!(await settingsStore.initialize())) {
      error.value =
        "Could not load settings. Check the settings file and retry.";
      phase.value = "loading"; // render the error view instead of a spinning splash
      log("Could not load settings; startup halted");
      return;
    }

    // Load server list
    try {
      serverList.value = await invoke<string[]>("get_server_list");
    } catch (e) {
      console.error("Failed to load server list:", e);
      serverList.value = ["Dreva"];
    }

    const settings = settingsStore.settings;

    if (!settings.setupCompleted || !settings.gameDataPath) {
      log("First-time setup — entering setup wizard");
      phase.value = "setup-path";
    } else if (settings.autoLoadLastCharacter && settings.activeCharacterName) {
      log(
        `Auto-loading character: ${settings.activeCharacterName} on ${settings.activeServerName}`,
      );
      phase.value = "loading";
      await runStartupTasks();
    } else {
      log("Showing character selection");
      await loadUserCharacters();
      phase.value = "select-character";
    }
  }

  let validatePathSeq = 0;

  async function validatePath(
    path: string,
  ): Promise<GameDataPathValidation | null> {
    const seq = ++validatePathSeq;
    let result: GameDataPathValidation;
    try {
      result = await invoke<GameDataPathValidation>("validate_game_data_path", {
        path,
      });
    } catch (e) {
      // Only the latest validation may fail loudly: a stale failure must
      // not clear a newer path's fresh result or surface an error for a
      // path that is no longer current.
      if (seq !== validatePathSeq) {
        console.warn("Stale path validation failed:", e);
        return null;
      }
      throw e;
    }
    // A slow validation for an older path must not overwrite the newest one.
    if (seq !== validatePathSeq) return null;
    pathValidation.value = result;
    pathValidationFor.value = path;
    return result;
  }

  async function scanForCharacters(path: string) {
    try {
      discoveredCharacters.value = await invoke<DiscoveredCharacter[]>(
        "scan_reports_for_characters",
        { path },
      );
      discoveredCharactersError.value = "";
    } catch (e) {
      console.error("Failed to scan for characters:", e);
      discoveredCharacters.value = [];
      discoveredCharactersError.value = `Could not scan for characters: ${e instanceof Error ? e.message : String(e)}`;
    }
  }

  let loadUserCharactersSeq = 0;

  async function loadUserCharacters() {
    const seq = ++loadUserCharactersSeq;
    try {
      const characters = await invoke<UserCharacter[]>("get_user_characters");
      // A slower earlier load (e.g. double-clicked Retry) must not
      // overwrite a newer load's result when it settles late.
      if (seq !== loadUserCharactersSeq) return;
      userCharacters.value = characters;
      userCharactersError.value = "";
    } catch (e) {
      if (seq !== loadUserCharactersSeq) {
        console.warn("Stale character load failed:", e);
        return;
      }
      console.error("Failed to load user characters:", e);
      userCharacters.value = [];
      userCharactersError.value = `Could not load your characters: ${e instanceof Error ? e.message : String(e)}`;
    }
  }

  async function saveCharacter(
    characterName: string,
    serverName: string,
    source: string,
  ) {
    await invoke("save_user_character", {
      characterName,
      serverName,
      source,
    });
  }

  function errorMessage(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  function isSettingsFollowFailure(message: string): boolean {
    return message.includes("[settings-follow]");
  }

  function currentIdentity(): ExpectedIdentity {
    return {
      character: settingsStore.settings.activeCharacterName ?? null,
      server: settingsStore.settings.activeServerName ?? null,
    };
  }

  function identityMatches(target: ExpectedIdentity | null): boolean {
    if (!target) return false;
    const current = currentIdentity();
    return (
      current.character === target.character && current.server === target.server
    );
  }

  function busyTransitionResult(): IdentityTransitionResult {
    return {
      ok: false,
      committed: false,
      tailStarted: false,
      tailCompleted: false,
      message: "Another identity transition is already in progress.",
    };
  }

  function supersededTransitionResult(): IdentityTransitionResult {
    return {
      ok: false,
      committed: false,
      tailStarted: false,
      tailCompleted: false,
      message: "Identity transition was superseded by a newer operation.",
    };
  }

  function isTransitionCurrent(generation: number): boolean {
    return identityTransition.value.generation === generation;
  }

  function beginTransition(
    operation: IdentityTransitionOperation,
    target: ExpectedIdentity | null,
  ): number | null {
    if (identityTransition.value.busy) return null;
    const generation = identityTransition.value.generation + 1;
    identityTransition.value = {
      phase: "pending",
      operation,
      busy: true,
      generation,
      target,
      warning: null,
      retry: null,
    };
    return generation;
  }

  function recordTransitionWarning(
    generation: number,
    phase: "follow-failure" | "retryable-failure",
    operation: IdentityTransitionOperation | null,
    target: ExpectedIdentity | null,
    message: string,
    retry: IdentityRetryRequest | null,
  ): void {
    if (!isTransitionCurrent(generation)) return;
    identityTransition.value = {
      ...identityTransition.value,
      phase,
      operation,
      target,
      warning: { message, target, operation, retryable: retry !== null },
      retry,
    };
  }

  function finalizeTransition(
    generation: number,
    result: IdentityTransitionResult,
  ): IdentityTransitionResult {
    if (!isTransitionCurrent(generation)) return result;
    const current = identityTransition.value;
    if (current.warning) {
      identityTransition.value = { ...current, busy: false };
      return result;
    }
    if (result.ok) {
      identityTransition.value = {
        phase: "idle",
        operation: null,
        busy: false,
        generation: current.generation,
        target: null,
        warning: null,
        retry: null,
      };
      return result;
    }
    const message = result.message ?? "Identity transition failed";
    identityTransition.value = {
      ...current,
      phase: "retryable-failure",
      busy: false,
      warning: {
        message,
        target: current.target,
        operation: current.operation,
        retryable: current.retry !== null,
      },
      retry: current.retry,
    };
    return result;
  }

  function clearIdentityWarning(operation?: IdentityTransitionOperation): void {
    const current = identityTransition.value;
    if (current.busy) return;
    const warningOperation =
      current.warning?.operation ?? current.operation ?? null;
    if (operation && warningOperation !== operation) return;
    if (!current.warning && !current.retry && current.phase === "idle") return;
    identityTransition.value = {
      ...current,
      phase: "idle",
      operation: null,
      target: null,
      warning: null,
      retry: null,
    };
  }

  function invalidateAllCharacterCaches(): void {
    const characterStore = useCharacterStore();
    characterStore.allCharacterItems = [];
    characterStore.allCharacterItemsLoaded = false;
    characterStore.allCharacterItemsGeneration++;
    characterStore.allCharacterWorkOrders = [];
    characterStore.allCharacterWorkOrdersLoaded = false;
    characterStore.allCharacterWorkOrdersGeneration++;
  }

  /** Re-seed the session under the current identity; throws on silent loadAll failure. */
  async function refreshActiveSession(): Promise<void> {
    if (
      !settingsStore.settings.activeCharacterName ||
      !settingsStore.settings.activeServerName
    ) {
      return;
    }
    const gameStateStore = useGameStateStore();
    const loaded = await gameStateStore.loadAll();
    if (!loaded) throw new Error("game state reload did not complete");
    await useCharacterStore().initForActiveCharacter();
    await gameStateStore.reloadCombatAndDeathsForCharacter();
  }

  function resetRenameSessionForActive(): void {
    const gameStateStore = useGameStateStore();
    gameStateStore.resetSessionSkills();
    gameStateStore.clearActivityFeeds();
    gameStateStore.clearLiveInventory();
  }

  /** A committed operation returned a snapshot older than the local revision:
   *  verify the active identity instead of assuming the refused install landed. */
  async function handleRefusedInstall(
    generation: number,
    target: ExpectedIdentity,
    label: string,
    operation: IdentityTransitionOperation,
    retry: IdentityRetryRequest,
  ): Promise<void> {
    try {
      await settingsStore.reloadFromBackend();
    } catch (e) {
      if (!isTransitionCurrent(generation)) return;
      recordTransitionWarning(
        generation,
        "retryable-failure",
        operation,
        target,
        `${label} committed, but the settings re-read failed: ${errorMessage(e)}. Re-run the operation to retry.`,
        retry,
      );
      return;
    }
    if (!isTransitionCurrent(generation)) return;
    if (identityMatches(target)) return;
    recordTransitionWarning(
      generation,
      "follow-failure",
      operation,
      target,
      `${label} committed in the database, but a newer local settings snapshot kept a different active identity. Re-run the operation to retry.`,
      retry,
    );
  }

  /** Re-read the backend identity and keep the warning until it really matches. */
  async function handleFollowFailure(
    generation: number,
    message: string,
    target: ExpectedIdentity,
    label: string,
    operation: IdentityTransitionOperation,
    retry: IdentityRetryRequest,
    forceReload: boolean,
  ): Promise<void> {
    let reloadError = "";
    try {
      await settingsStore.reloadFromBackend(forceReload);
    } catch (e) {
      reloadError = errorMessage(e);
    }
    if (reloadError) {
      console.error("backend settings reload failed:", reloadError);
    }
    if (!isTransitionCurrent(generation)) return;
    const reloadNote = reloadError
      ? ` (settings reload failed: ${reloadError})`
      : "";
    if (identityMatches(target)) {
      recordTransitionWarning(
        generation,
        "follow-failure",
        operation,
        target,
        `${label} committed in the database, but settings follow-up failed: ${message}${reloadNote}`,
        retry,
      );
    } else {
      recordTransitionWarning(
        generation,
        "follow-failure",
        operation,
        target,
        `${label} committed in the database, but settings identity still diverges: ${message}${reloadNote} Refreshing cannot fix this — re-run the operation to retry.`,
        retry,
      );
    }
  }

  /** Switch the active character, install the authoritative snapshot, and
   *  refresh the session. Returns a result consumers use for UI follow-up. */
  async function switchCharacter(
    characterName: string,
    serverName: string,
  ): Promise<IdentityTransitionResult> {
    const operation: IdentityTransitionOperation = "switch";
    const target: ExpectedIdentity = {
      character: characterName,
      server: serverName,
    };
    const generation = beginTransition(operation, target);
    if (generation === null) return busyTransitionResult();
    const retryBase: IdentityRetryRequest = {
      operation,
      committed: false,
      character: characterName,
      server: serverName,
    };
    let committed = false;
    let tailStarted = false;
    let tailCompleted = false;
    try {
      let backend: BackendSettings;
      try {
        backend = await invoke<BackendSettings>("set_active_character", {
          characterName,
          serverName,
        });
      } catch (e) {
        const message = errorMessage(e);
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
        if (isSettingsFollowFailure(message)) {
          committed = true;
          await handleFollowFailure(
            generation,
            message,
            target,
            "Switch",
            operation,
            { ...retryBase, committed: true },
            false,
          );
          return finalizeTransition(generation, {
            ok: false,
            committed: true,
            tailStarted: false,
            tailCompleted: false,
            message,
          });
        }
        recordTransitionWarning(
          generation,
          "retryable-failure",
          operation,
          target,
          `Switch failed: ${message}`,
          retryBase,
        );
        return finalizeTransition(generation, {
          ok: false,
          committed: false,
          tailStarted: false,
          tailCompleted: false,
          message,
        });
      }
      if (!isTransitionCurrent(generation)) return supersededTransitionResult();
      committed = true;
      const retry: IdentityRetryRequest = { ...retryBase, committed: true };
      if (!settingsStore.installFromBackend(backend)) {
        await handleRefusedInstall(
          generation,
          target,
          "Switch",
          operation,
          retry,
        );
      }
      if (!isTransitionCurrent(generation)) return supersededTransitionResult();
      tailStarted = true;
      useGameStateStore().clearSessionForCharacter();
      try {
        await refreshActiveSession();
        tailCompleted = true;
      } catch (e) {
        const message = errorMessage(e);
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
        recordTransitionWarning(
          generation,
          "retryable-failure",
          operation,
          target,
          `Switched in the database, but follow-up failed: ${message}`,
          retry,
        );
        return finalizeTransition(generation, {
          ok: false,
          committed: true,
          tailStarted,
          tailCompleted: false,
          message,
        });
      }
      const warning = identityTransition.value.warning;
      return finalizeTransition(generation, {
        ok: !warning,
        committed: true,
        tailStarted,
        tailCompleted,
        ...(warning ? { message: warning.message } : {}),
      });
    } catch (e) {
      const message = errorMessage(e);
      if (isTransitionCurrent(generation)) {
        recordTransitionWarning(
          generation,
          "retryable-failure",
          operation,
          target,
          committed
            ? `Switched in the database, but follow-up failed: ${message}`
            : `Switch failed: ${message}`,
          { ...retryBase, committed },
        );
      }
      return finalizeTransition(generation, {
        ok: false,
        committed,
        tailStarted,
        tailCompleted,
        message,
      });
    }
  }

  /** Add a manual character row and immediately activate it. */
  async function addCharacter(
    characterName: string,
    serverName: string,
  ): Promise<IdentityTransitionResult> {
    const operation: IdentityTransitionOperation = "add";
    const target: ExpectedIdentity = {
      character: characterName,
      server: serverName,
    };
    const generation = beginTransition(operation, target);
    if (generation === null) return busyTransitionResult();
    const retryBase: IdentityRetryRequest = {
      operation,
      committed: false,
      character: characterName,
      server: serverName,
    };
    let committed = false;
    let tailStarted = false;
    let tailCompleted = false;
    try {
      try {
        await invoke("save_user_character", {
          characterName,
          serverName,
          source: "manual",
        });
      } catch (e) {
        const message = errorMessage(e);
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
        recordTransitionWarning(
          generation,
          "retryable-failure",
          operation,
          target,
          `Add failed: ${message}`,
          retryBase,
        );
        return finalizeTransition(generation, {
          ok: false,
          committed: false,
          tailStarted: false,
          tailCompleted: false,
          message,
        });
      }
      if (!isTransitionCurrent(generation)) return supersededTransitionResult();
      committed = true;
      let backend: BackendSettings;
      try {
        backend = await invoke<BackendSettings>("set_active_character", {
          characterName,
          serverName,
        });
      } catch (e) {
        const message = errorMessage(e);
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
        if (isSettingsFollowFailure(message)) {
          await handleFollowFailure(
            generation,
            message,
            target,
            "Add",
            operation,
            { ...retryBase, committed: true },
            false,
          );
          return finalizeTransition(generation, {
            ok: false,
            committed: true,
            tailStarted: false,
            tailCompleted: false,
            message,
          });
        }
        recordTransitionWarning(
          generation,
          "retryable-failure",
          operation,
          target,
          `Added in the database, but follow-up failed: ${message}`,
          { ...retryBase, committed: true },
        );
        return finalizeTransition(generation, {
          ok: false,
          committed: true,
          tailStarted: false,
          tailCompleted: false,
          message,
        });
      }
      if (!isTransitionCurrent(generation)) return supersededTransitionResult();
      const retry: IdentityRetryRequest = { ...retryBase, committed: true };
      if (!settingsStore.installFromBackend(backend)) {
        await handleRefusedInstall(generation, target, "Add", operation, retry);
      }
      if (!isTransitionCurrent(generation)) return supersededTransitionResult();
      tailStarted = true;
      useGameStateStore().clearSessionForCharacter();
      try {
        await refreshActiveSession();
        tailCompleted = true;
      } catch (e) {
        const message = errorMessage(e);
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
        recordTransitionWarning(
          generation,
          "retryable-failure",
          operation,
          target,
          `Added in the database, but follow-up failed: ${message}`,
          retry,
        );
        return finalizeTransition(generation, {
          ok: false,
          committed: true,
          tailStarted,
          tailCompleted: false,
          message,
        });
      }
      const warning = identityTransition.value.warning;
      return finalizeTransition(generation, {
        ok: !warning,
        committed: true,
        tailStarted,
        tailCompleted,
        ...(warning ? { message: warning.message } : {}),
      });
    } catch (e) {
      const message = errorMessage(e);
      if (isTransitionCurrent(generation)) {
        recordTransitionWarning(
          generation,
          "retryable-failure",
          operation,
          target,
          committed
            ? `Added in the database, but follow-up failed: ${message}`
            : `Add failed: ${message}`,
          { ...retryBase, committed },
        );
      }
      return finalizeTransition(generation, {
        ok: false,
        committed,
        tailStarted,
        tailCompleted,
        message,
      });
    }
  }

  async function runDeleteTransition(
    request: IdentityRetryRequest,
  ): Promise<IdentityTransitionResult> {
    const operation: IdentityTransitionOperation = "delete";
    const deletedWasActive = request.deletedWasActive === true;
    const previousIdentity = request.previousIdentity ?? currentIdentity();
    const activeNow = currentIdentity();
    // A committed delete retry must not re-delete when the active identity has
    // already moved on (login reload/newer snapshot). Cleanup of the deleted
    // character is moot; reload/verify settings and run the tail instead.
    const cleanupMoot =
      request.committed === true &&
      (activeNow.character !== request.character ||
        activeNow.server !== request.server);
    const target: ExpectedIdentity = cleanupMoot
      ? activeNow
      : deletedWasActive
        ? { character: null, server: null }
        : previousIdentity;
    const generation = beginTransition(operation, target);
    if (generation === null) return busyTransitionResult();
    const retryBase: IdentityRetryRequest = { ...request, operation };
    const retry: IdentityRetryRequest = { ...retryBase, committed: true };
    // A committed retry stays committed even if its cleanup attempt fails.
    let committed = request.committed === true;
    let tailStarted = false;
    let tailCompleted = false;
    try {
      if (cleanupMoot) {
        committed = true;
        try {
          await settingsStore.reloadFromBackend();
        } catch (e) {
          const message = errorMessage(e);
          if (!isTransitionCurrent(generation))
            return supersededTransitionResult();
          recordTransitionWarning(
            generation,
            "retryable-failure",
            operation,
            target,
            `Delete committed in the database, but settings re-read failed: ${message} Re-run the operation to retry.`,
            retry,
          );
          useTimerStore().forgetIdentity(request.character, request.server);
          return finalizeTransition(generation, {
            ok: false,
            committed: true,
            tailStarted: false,
            tailCompleted: false,
            message,
          });
        }
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
      } else {
        let backend: BackendSettings;
        try {
          backend = await invoke<BackendSettings>("delete_character", {
            characterName: request.character,
            serverName: request.server,
          });
        } catch (e) {
          const message = errorMessage(e);
          if (committed) {
            useTimerStore().forgetIdentity(request.character, request.server);
          }
          if (!isTransitionCurrent(generation))
            return supersededTransitionResult();
          if (isSettingsFollowFailure(message)) {
            committed = true;
            await handleFollowFailure(
              generation,
              message,
              target,
              "Delete",
              operation,
              retry,
              false,
            );
            useTimerStore().forgetIdentity(request.character, request.server);
            return finalizeTransition(generation, {
              ok: false,
              committed: true,
              tailStarted: false,
              tailCompleted: false,
              message,
            });
          }
          recordTransitionWarning(
            generation,
            "retryable-failure",
            operation,
            target,
            committed
              ? `Deleted in the database, but follow-up failed: ${message}`
              : `Delete failed: ${message}`,
            { ...retryBase, committed },
          );
          return finalizeTransition(generation, {
            ok: false,
            committed,
            tailStarted: false,
            tailCompleted: false,
            message,
          });
        }
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
        committed = true;
        if (!settingsStore.installFromBackend(backend) && deletedWasActive) {
          await handleRefusedInstall(
            generation,
            target,
            "Delete",
            operation,
            retry,
          );
        }
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
      }
      useTimerStore().forgetIdentity(request.character, request.server);
      tailStarted = true;
      invalidateAllCharacterCaches();
      try {
        if (
          !settingsStore.settings.activeCharacterName &&
          !settingsStore.settings.activeServerName
        ) {
          useGameStateStore().clearSessionForCharacter();
          await refreshActiveSession();
        }
        tailCompleted = true;
      } catch (e) {
        const message = errorMessage(e);
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
        recordTransitionWarning(
          generation,
          "retryable-failure",
          operation,
          target,
          `Deleted in the database, but follow-up failed: ${message}`,
          retry,
        );
        return finalizeTransition(generation, {
          ok: false,
          committed: true,
          tailStarted,
          tailCompleted: false,
          message,
        });
      }
      const warning = identityTransition.value.warning;
      return finalizeTransition(generation, {
        ok: !warning,
        committed: true,
        tailStarted,
        tailCompleted,
        ...(warning ? { message: warning.message } : {}),
      });
    } catch (e) {
      const message = errorMessage(e);
      if (committed) {
        useTimerStore().forgetIdentity(request.character, request.server);
      }
      if (isTransitionCurrent(generation)) {
        recordTransitionWarning(
          generation,
          "retryable-failure",
          operation,
          target,
          committed
            ? `Deleted in the database, but follow-up failed: ${message}`
            : `Delete failed: ${message}`,
          { ...retryBase, committed },
        );
      }
      return finalizeTransition(generation, {
        ok: false,
        committed,
        tailStarted,
        tailCompleted,
        message,
      });
    }
  }

  /** Delete a character row and its scoped history (idempotent backend op). */
  async function deleteCharacter(
    characterName: string,
    serverName: string,
  ): Promise<IdentityTransitionResult> {
    const previousIdentity = currentIdentity();
    const deletedWasActive =
      previousIdentity.character === characterName &&
      previousIdentity.server === serverName;
    return runDeleteTransition({
      operation: "delete",
      committed: false,
      character: characterName,
      server: serverName,
      deletedWasActive,
      previousIdentity,
    });
  }

  async function convergeCommittedRename(
    generation: number,
    request: IdentityRetryRequest,
    newTarget: ExpectedIdentity,
    target: ExpectedIdentity,
  ): Promise<void> {
    await settingsStore.reloadFromBackend();
    if (!isTransitionCurrent(generation)) return;
    if (!request.renamedWasActive || identityMatches(newTarget)) return;
    // The backend only moves settings when the active identity still matches
    // the rename source. If a concurrent login/newer settings install moved
    // active identity to something else, convergence is moot — never switch
    // the user back to the renamed character.
    if (
      request.previousIdentity &&
      !identityMatches(request.previousIdentity)
    ) {
      return;
    }
    const retry: IdentityRetryRequest = { ...request, committed: true };
    try {
      const backend = await invoke<BackendSettings>("set_active_character", {
        characterName: newTarget.character,
        serverName: newTarget.server,
      });
      if (!isTransitionCurrent(generation)) return;
      if (!settingsStore.installFromBackend(backend)) {
        await handleRefusedInstall(
          generation,
          target,
          "Rename",
          "rename",
          retry,
        );
      }
    } catch (e) {
      const message = errorMessage(e);
      if (!isTransitionCurrent(generation)) return;
      if (isSettingsFollowFailure(message)) {
        await handleFollowFailure(
          generation,
          message,
          target,
          "Rename",
          "rename",
          retry,
          false,
        );
      } else {
        recordTransitionWarning(
          generation,
          "retryable-failure",
          "rename",
          target,
          `Renamed in the database, but settings identity still diverges: ${message} Re-run the operation to retry.`,
          retry,
        );
      }
      return;
    }
    if (!isTransitionCurrent(generation)) return;
    if (identityMatches(newTarget)) return;
    if (!identityTransition.value.warning) {
      recordTransitionWarning(
        generation,
        "follow-failure",
        "rename",
        target,
        "Renamed in the database, but settings identity still diverges. Re-run the operation to retry.",
        retry,
      );
    }
  }

  async function runRenameTransition(
    request: IdentityRetryRequest,
  ): Promise<IdentityTransitionResult> {
    const operation: IdentityTransitionOperation = "rename";
    const newCharacter = request.newCharacter ?? request.character;
    const newServer = request.newServer ?? request.server;
    const renamedWasActive = request.renamedWasActive === true;
    const newTarget: ExpectedIdentity = {
      character: newCharacter,
      server: newServer,
    };
    const target = renamedWasActive
      ? newTarget
      : (request.previousIdentity ?? currentIdentity());
    const generation = beginTransition(operation, target);
    if (generation === null) return busyTransitionResult();
    let committed = request.committed;
    let tailStarted = false;
    let tailCompleted = false;
    try {
      if (!committed) {
        try {
          const backend = await invoke<BackendSettings>("rename_character", {
            characterName: request.character,
            serverName: request.server,
            newCharacterName: newCharacter,
            newServerName: newServer,
          });
          if (!isTransitionCurrent(generation))
            return supersededTransitionResult();
          committed = true;
          const retry: IdentityRetryRequest = { ...request, committed: true };
          if (!settingsStore.installFromBackend(backend) && renamedWasActive) {
            await handleRefusedInstall(
              generation,
              target,
              "Rename",
              operation,
              retry,
            );
          }
        } catch (e) {
          const message = errorMessage(e);
          if (!isTransitionCurrent(generation))
            return supersededTransitionResult();
          if (isSettingsFollowFailure(message)) {
            committed = true;
            await handleFollowFailure(
              generation,
              message,
              target,
              "Rename",
              operation,
              { ...request, committed: true },
              false,
            );
          } else {
            recordTransitionWarning(
              generation,
              "retryable-failure",
              operation,
              target,
              `Rename failed: ${message}`,
              { ...request, committed: false },
            );
            return finalizeTransition(generation, {
              ok: false,
              committed: false,
              tailStarted: false,
              tailCompleted: false,
              message,
            });
          }
        }
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
      } else {
        await convergeCommittedRename(generation, request, newTarget, target);
        if (!isTransitionCurrent(generation))
          return supersededTransitionResult();
        if (identityTransition.value.warning) {
          useTimerStore().forgetIdentity(request.character, request.server);
          return finalizeTransition(generation, {
            ok: false,
            committed: true,
            tailStarted: false,
            tailCompleted: false,
            message: identityTransition.value.warning.message,
          });
        }
      }
      tailStarted = true;
      useTimerStore().forgetIdentity(request.character, request.server);
      invalidateAllCharacterCaches();
      const renamedIsActive =
        settingsStore.settings.activeCharacterName === newCharacter &&
        settingsStore.settings.activeServerName === newServer;
      if (renamedIsActive) {
        try {
          resetRenameSessionForActive();
          const loaded = await useGameStateStore().loadAll();
          if (!loaded) throw new Error("game state reload did not complete");
          await useCharacterStore().initForActiveCharacter();
          await useGameStateStore().reloadCombatAndDeathsForCharacter();
        } catch (refreshErr) {
          console.error(
            "Rename committed but state refresh failed:",
            refreshErr,
          );
          const warning = `Renamed, but reloading game state failed: ${errorMessage(refreshErr)} — switch characters to refresh.`;
          const previousWarning = identityTransition.value.warning;
          recordTransitionWarning(
            generation,
            "retryable-failure",
            operation,
            target,
            previousWarning ? `${previousWarning.message} ${warning}` : warning,
            { ...request, committed: true },
          );
        }
      }
      tailCompleted = true;
      const warning = identityTransition.value.warning;
      return finalizeTransition(generation, {
        ok: !warning,
        committed: true,
        tailStarted,
        tailCompleted,
        ...(warning ? { message: warning.message } : {}),
      });
    } catch (e) {
      const message = errorMessage(e);
      if (committed) {
        useTimerStore().forgetIdentity(request.character, request.server);
      }
      if (isTransitionCurrent(generation)) {
        recordTransitionWarning(
          generation,
          "retryable-failure",
          operation,
          target,
          committed
            ? `Renamed in the database, but follow-up failed: ${message}`
            : `Rename failed: ${message}`,
          { ...request, committed },
        );
      }
      return finalizeTransition(generation, {
        ok: false,
        committed,
        tailStarted,
        tailCompleted,
        message,
      });
    }
  }

  /** Rename (or server-move) a character and mirror the backend identity. */
  async function renameCharacter(
    characterName: string,
    serverName: string,
    newCharacterName: string,
    newServerName: string,
  ): Promise<IdentityTransitionResult> {
    const previousIdentity = currentIdentity();
    const renamedWasActive =
      previousIdentity.character === characterName &&
      previousIdentity.server === serverName;
    return runRenameTransition({
      operation: "rename",
      committed: false,
      character: characterName,
      server: serverName,
      newCharacter: newCharacterName,
      newServer: newServerName,
      renamedWasActive,
      previousIdentity,
    });
  }

  /** Retry the original operation recorded on the current retryable warning. */
  async function retryIdentityTransition(): Promise<IdentityTransitionResult | null> {
    const current = identityTransition.value;
    const retry = current.retry;
    if (!retry || current.busy) return null;
    switch (retry.operation) {
      case "switch":
        return switchCharacter(retry.character, retry.server);
      case "add":
        return addCharacter(retry.character, retry.server);
      case "delete":
        return runDeleteTransition(retry);
      case "rename":
        return runRenameTransition(retry);
    }
  }

  /** Set active character in backend + settings without running startup tasks.
   *  Used by the setup wizard where completeSetup() triggers startup separately. */
  /** Returns true only when the frontend identity matches the committed one. */
  async function setActiveCharacter(
    characterName: string,
    serverName: string,
  ): Promise<boolean> {
    log(`Character selected: ${characterName} on ${serverName}`);
    const target: ExpectedIdentity = {
      character: characterName,
      server: serverName,
    };
    const generation = beginTransition("switch", target);
    if (generation === null) return false;
    const retryBase: IdentityRetryRequest = {
      operation: "switch",
      committed: false,
      character: characterName,
      server: serverName,
    };
    let committed = false;
    try {
      try {
        // Install what the backend committed, not local intent at a stale revision.
        const backend = await invoke<BackendSettings>("set_active_character", {
          characterName,
          serverName,
        });
        if (!isTransitionCurrent(generation)) return false;
        committed = true;
        if (!settingsStore.installFromBackend(backend)) {
          // A newer local snapshot won: the final convergence check below
          // decides success; make the refusal visible in the startup log.
          log(
            "Backend settings snapshot was older than the local revision; identity convergence will be re-checked",
          );
        }
      } catch (e) {
        const message = errorMessage(e);
        if (!isTransitionCurrent(generation)) return false;
        if (!isSettingsFollowFailure(message)) {
          recordTransitionWarning(
            generation,
            "retryable-failure",
            "switch",
            target,
            `Character selection failed: ${message}`,
            retryBase,
          );
          finalizeTransition(generation, {
            ok: false,
            committed: false,
            tailStarted: false,
            tailCompleted: false,
            message,
          });
          throw e;
        }
        committed = true;
        // DB activation committed but the settings write failed: re-reading
        // cannot converge (same revision is rejected), so verify the identity
        // instead of assuming success.
        // Force-install the authoritative file snapshot: a settings-follow
        // failure leaves it at the same revision, which a normal install skips.
        const reloaded = await settingsStore.reloadFromBackend(true).then(
          () => true,
          (reloadErr) => {
            console.error("backend settings reload failed:", reloadErr);
            return false;
          },
        );
        if (!reloaded) {
          log(
            "Could not install the backend settings snapshot after follow failure",
          );
        }
        // The forced reload installs the authoritative file snapshot regardless
        // of revision; convergence still means the identity actually matches.
        const converged = identityMatches(target);
        log(
          converged
            ? `Character selected in the database, but settings follow-up failed: ${message}`
            : `Character selected in the database, but settings identity still diverges: ${message}`,
        );
        console.error("set_active_character settings follow-up failed:", e);
        if (!converged) {
          recordTransitionWarning(
            generation,
            "follow-failure",
            "switch",
            target,
            `Character selected in the database, but settings identity still diverges: ${message} Re-run the operation to retry.`,
            { ...retryBase, committed: true },
          );
          finalizeTransition(generation, {
            ok: false,
            committed: true,
            tailStarted: false,
            tailCompleted: false,
            message,
          });
          return false;
        }
        finalizeTransition(generation, {
          ok: true,
          committed: true,
          tailStarted: false,
          tailCompleted: false,
        });
        return true;
      }
      if (!isTransitionCurrent(generation)) return false;
      if (!identityMatches(target)) {
        recordTransitionWarning(
          generation,
          "follow-failure",
          "switch",
          target,
          "Character selected in the database, but settings identity still diverges. Re-run the operation to retry.",
          { ...retryBase, committed: true },
        );
        finalizeTransition(generation, {
          ok: false,
          committed: true,
          tailStarted: false,
          tailCompleted: false,
        });
        return false;
      }
      finalizeTransition(generation, {
        ok: true,
        committed: true,
        tailStarted: false,
        tailCompleted: false,
      });
      return true;
    } catch (e) {
      if (
        isTransitionCurrent(generation) &&
        !identityTransition.value.warning
      ) {
        const message = errorMessage(e);
        recordTransitionWarning(
          generation,
          "retryable-failure",
          "switch",
          target,
          `Character selection failed: ${message}`,
          { ...retryBase, committed },
        );
        finalizeTransition(generation, {
          ok: false,
          committed,
          tailStarted: false,
          tailCompleted: false,
          message,
        });
      }
      throw e;
    }
  }

  /** Set active character and immediately run the full startup sequence.
   *  Used by CharacterSelect (non-wizard flow). */
  /** Returns false when the backend identity did not converge (no phase change). */
  async function selectCharacter(
    characterName: string,
    serverName: string,
  ): Promise<boolean> {
    if (!(await setActiveCharacter(characterName, serverName))) return false;
    phase.value = "loading";
    await runStartupTasks();
    return true;
  }

  async function completeSetup() {
    log("Setup wizard completed");
    const backend = await invoke<BackendSettings>("complete_setup");
    // Install the authoritative post-write settings (including revision)
    // rather than mutating one local field.
    if (!settingsStore.installFromBackend(backend)) {
      log(
        "Setup completed in the database, but the local settings snapshot is newer",
      );
    }

    phase.value = "loading";
    await runStartupTasks();
  }

  // ── Helpers for task progress ─────────────────────────────────────────

  function updateTask(
    index: number,
    status: StartupTask["status"],
    detail?: string,
  ) {
    if (startupTasks.value[index]) {
      startupTasks.value[index].status = status;
      // Clear detail when task completes/errors unless explicitly provided
      if (status === "done" || status === "error") {
        startupTasks.value[index].detail = detail;
      } else if (detail !== undefined) {
        startupTasks.value[index].detail = detail;
      }
    }
  }

  // ── Main startup sequence ─────────────────────────────────────────────

  let runStartupTasksActive = false;

  async function runStartupTasks() {
    // Re-entry must never register the live listeners twice.
    if (runStartupTasksActive) return;
    runStartupTasksActive = true;
    try {
      await runStartupTasksBody();
    } catch (e) {
      // No throw from the body (head constructions, unguarded tail sites)
      // may strand the loading screen: surface it like a settings failure
      // on every entry path (initialize / select / wizard finish).
      log(`Startup tasks FAILED: ${e}`);
      console.error("Startup tasks failed:", e);
      error.value = `Startup failed: ${e instanceof Error ? e.message : String(e)}`;
      startBackfills();
    } finally {
      runStartupTasksActive = false;
    }
  }

  async function runStartupTasksBody() {
    const TASK_GAME_DATA = 0;
    const TASK_LOG_CATCHUP = 1;
    const TASK_CHARACTER = 2;
    const TASK_GAME_STATE = 3;

    startupTasks.value = [
      {
        label: "Loading game data",
        status: "running",
        detail: lastDetailByTask[0],
      },
      { label: "Catching up on logs", status: "pending" },
      { label: "Loading character data", status: "pending" },
      { label: "Preparing game state", status: "pending" },
    ];

    const gameData = useGameDataStore();
    const gameState = useGameStateStore();
    const characterStore = useCharacterStore();
    const coordinator = useCoordinatorStore();
    const marketStore = useMarketStore();
    const stallTrackerStore = useStallTrackerStore();
    const deathStore = useDeathStore();
    const combatStore = useCombatStore();
    const farmingStore = useFarmingStore();
    const resuscitateStore = useResuscitateStore();
    const watchwordAlertStore = useWatchwordAlertStore();

    // ── Task 1: Wait for game data (CDN) ────────────────────────────────
    // The Rust backend is already loading this in a background task spawned
    // during setup(). We just need to wait for the event.
    try {
      if (gameData.status !== "ready") {
        await new Promise<void>((resolve, reject) => {
          const unwatch = watch(
            () => gameData.status,
            (s) => {
              if (s === "ready") {
                unwatch();
                resolve();
              }
              if (s === "error") {
                unwatch();
                reject(
                  new Error(
                    gameData.errorMessage || "Failed to load game data",
                  ),
                );
              }
            },
            { immediate: true },
          );
        });
      }
      log("Game data ready");
      updateTask(TASK_GAME_DATA, "done");
    } catch (e) {
      log(`Game data FAILED: ${e}`);
      updateTask(TASK_GAME_DATA, "error", String(e));
      error.value = `Game data failed to load: ${e}`;
      // Game data is critical — can't proceed, but historical backfills do
      // not need CDN data, so start them before leaving this path.
      startBackfills();
      return;
    }

    // ── Task 2: Start log watchers, catch up, then begin live polling ───
    // We start watchers and run an initial poll BEFORE loading character
    // data so the catch-up can resolve the real active character and seed
    // game state from the log history. Only after catch-up do we know
    // who is actually playing.
    log("Starting log watchers and catching up");
    updateTask(TASK_LOG_CATCHUP, "running", "Registering event listeners...");
    try {
      // Register event listeners BEFORE starting watchers so no events are missed

      // Combat accumulates live-only: skip startup catch-up replay, which may
      // include other characters' history (gameState handlers use the same guard).
      await listen("character-death", (event) => {
        if (!gameState.startupComplete) return;
        const payload = event.payload as {
          timestamp: string;
          killer_name: string;
          killing_ability: string;
        };
        deathStore.handleDeathEvent(event.payload as never);
        combatStore.handleDeathEvent(payload);
      });
      await listen("enemy-killed", (event) => {
        if (!gameState.startupComplete) return;
        const payload = event.payload as EnemyKilledPayload;
        combatStore.handleEnemyKilled(payload);
        farmingStore.handleEnemyKilled(payload);
      });
      // Live-only backend stream: catch-up never emits it, so accept
      // immediately — the replay guard would drop live hits that arrive
      // during Tasks 3–4 once background polling starts.
      await listen<DamageOnPlayerPayload>("damage-on-player", (event) => {
        combatStore.handleDamageOnPlayer(event.payload);
      });
      await listen<ChatStatusEvent | ReplayChatStatusEnvelope>(
        "chat-status-event",
        (event) => {
          // Replay preview re-emits on the live channel tagged `is_replay` — never
          // accumulate into the live combat session. Unconditional, before the
          // catch-up guard: replay runs after startup, when startupComplete is true.
          if (isReplayChatStatusEvent(event.payload)) return;
          if (!gameState.startupComplete) return;
          const payload = event.payload as { kind: string };
          if (
            payload.kind === "XpGained" ||
            payload.kind === "ProdigyXpGained" ||
            payload.kind === "LevelUp" ||
            payload.kind === "CombatWisdomEarned"
          ) {
            combatStore.handleChatStatus(payload as never);
          }
        },
      );
      await listen("character-resuscitated", (event: any) => {
        resuscitateStore.handleResuscitateEvent(event.payload);
      });
      await listen<WatchRuleTriggered>("watch-rule-triggered", (event) => {
        watchwordAlertStore.handleWatchRuleTriggered(event.payload);
      });

      // Start log watchers if enabled
      updateTask(TASK_LOG_CATCHUP, "running", "Starting log watchers...");
      if (
        settingsStore.settings.autoTailPlayerLog &&
        settingsStore.settings.gameDataPath
      ) {
        await coordinator.startPlayerTailing();
      }
      if (
        settingsStore.settings.autoTailChat &&
        settingsStore.settings.gameDataPath
      ) {
        await coordinator.startChatTailing();
      }

      // Run one synchronous poll to process all historical log content.
      // This blocks until the catch-up is complete, so after this call
      // the active character and game state are fully resolved.
      updateTask(TASK_LOG_CATCHUP, "running", "Processing log history...");
      await invoke("poll_watchers");

      // Now start background polling on the Rust side for live updates
      updateTask(TASK_LOG_CATCHUP, "running", "Starting live polling...");
      await coordinator.startPolling();

      updateTask(TASK_LOG_CATCHUP, "done");
    } catch (e) {
      console.warn("Log watcher startup error:", e);
      updateTask(TASK_LOG_CATCHUP, "running", "Retrying live polling...");
      try {
        // Start polling anyway so live tailing still works. Guarded: a
        // failed retry surfaces in the task detail/log below and startup
        // continues — it must never propagate out of runStartupTasks and
        // strand the loading screen with pending tasks and no banner.
        await coordinator.startPolling();
        updateTask(TASK_LOG_CATCHUP, "done", "Some watchers failed to start");
      } catch (retryErr) {
        log(`Live polling retry FAILED: ${retryErr}`);
        updateTask(
          TASK_LOG_CATCHUP,
          "done",
          `Live polling failed to start: ${retryErr}`,
        );
      }
    }

    // Refresh settings from backend — the catch-up may have updated
    // the active character/server in the backend settings. Forced: the splash
    // phase already loaded them, and the catch-up's per-session attribution
    // writes the log's newest identity at the end of the poll.
    if (!(await settingsStore.initialize(true))) {
      log("Could not refresh settings after catch-up; keeping the loaded copy");
    }

    // ── Task 3: Load character data from reports ────────────────────────
    log("Loading character data from reports");
    updateTask(TASK_CHARACTER, "running", "Importing reports...");
    try {
      // Auto-import latest character + inventory reports and seed game state
      await characterStore.initForActiveCharacter();
      log("Character data loaded");
      updateTask(TASK_CHARACTER, "done");
    } catch (e) {
      // Non-fatal — character data from reports is supplementary
      log(`Character data partial: ${e}`);
      console.warn("Character init had errors:", e);
      updateTask(TASK_CHARACTER, "done", "Partial — no reports found");
    }

    // ── Task 4: Load full game state from DB ────────────────────────────
    log("Loading game state from database");
    updateTask(TASK_GAME_STATE, "running", "Loading state domains...");
    try {
      // Load all game state domains (skills, inventory, favor, recipes, etc.)
      await gameState.loadAll();
      // Re-read inventory + storage so chat-corrected DB rows overwrite the
      // snapshot before live tailing begins (heals pre-fix `1`s).
      await gameState.refreshDomain("inventory");
      await gameState.refreshDomain("storage");
      // Also load storage vault CDN metadata
      updateTask(TASK_GAME_STATE, "running", "Loading storage vaults...");
      await gameState.loadStorageVaults();
      // Load market values
      updateTask(TASK_GAME_STATE, "running", "Loading market data...");
      await marketStore.loadAll();
      // Load stall tracker stats + filter options for the active character
      updateTask(TASK_GAME_STATE, "running", "Loading stall tracker...");
      await Promise.all([
        stallTrackerStore.loadStats(),
        stallTrackerStore.loadFilterOptions(),
      ]);
      log("Game state ready");
      updateTask(TASK_GAME_STATE, "done");
    } catch (e) {
      log(`Game state load error: ${e}`);
      console.error("Game state load error:", e);
      updateTask(TASK_GAME_STATE, "error", String(e));
      // Continue anyway — some state is better than no state
    }

    // Start report folder watching (after character is loaded)
    characterStore.startReportWatching();

    // ── All critical tasks complete — app is ready ──────────────────────
    // Enable live character-login handling now that startup is finished.
    gameState.startupComplete = true;

    // Build the ephemeral auto-watch session set now that game state (skills,
    // inventory) is loaded; initAutoWatch also arms rebuild-on-change
    // triggers (character switch, controls, manual-rule edits). Never blocks
    // readiness — failures log inside the composable.
    void useAutoSkillbookWatch()
      .initAutoWatch()
      .catch((e) => log(`Auto-watch init failed: ${String(e)}`));

    log("App is interactive");
    phase.value = "ready";
    // Backfills are off the critical path: start them now that the checklist
    // is done, so their full-history scans cannot starve the catch-up poll.
    startBackfills();
  }

  function goToPhase(newPhase: StartupPhase) {
    if (newPhase.startsWith("setup-")) {
      const stepNames: Record<string, string> = {
        "setup-path": "Game folder",
        "setup-watchers": "Log watchers",
        "setup-character": "Character selection",
      };
      log(`Setup wizard step: ${stepNames[newPhase] || newPhase}`);
    }
    phase.value = newPhase;
  }

  return {
    phase,
    pathValidation,
    pathValidationFor,
    discoveredCharacters,
    userCharacters,
    serverList,
    startupTasks,
    error,
    userCharactersError,
    discoveredCharactersError,
    setupAutoTailPlayerLog,
    setupAutoTailChat,
    isSetupWizard,
    setupStepIndex,
    identityTransition,
    initialize,
    validatePath,
    scanForCharacters,
    loadUserCharacters,
    saveCharacter,
    setActiveCharacter,
    selectCharacter,
    completeSetup,
    runStartupTasks,
    goToPhase,
    switchCharacter,
    addCharacter,
    deleteCharacter,
    renameCharacter,
    retryIdentityTransition,
    clearIdentityWarning,
    refreshActiveSession,
  };
});

if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useStartupStore, import.meta.hot));
}
