/**
 * Pure/injectable adapter helpers for `useAutoSkillbookWatch`.
 *
 * The scheduler owns retry/debounce decisions; this module owns the mapping
 * from live game-state/Tauri payloads into scheduler inputs and watch inputs,
 * plus the listener/timer wiring around the scheduler. No Vue or Tauri imports
 * so the adapter can be pinned with `node --test`.
 */
import {
  reduceScheduler,
  type AutoSkillbookSchedulerInput,
  type AutoSkillbookSchedulerState,
  type SchedulerAction,
} from "./autoSkillbookScheduler.ts";
import type { SkillWatchInput } from "../types/skillbookWatch.specta";
import type {
  GameStateInventoryItem,
  GameStateSkill,
  GameStateStorageItem,
} from "../types/gameState";
import type {
  CharacterSnapshotSummary,
  SnapshotSkillAbility,
  WatchRule,
} from "../types/database";

export type AutoWatchIdentity = {
  characterName: string;
  serverName: string;
};

export type AutoWatchInvoke = <T>(
  cmd: string,
  args?: Record<string, unknown> | number[] | ArrayBuffer | Uint8Array,
) => Promise<T>;

/** `game-state-updated` payloads are domain lists; only "skills" matters. */
export function isSkillsDomainUpdate(payload: readonly string[]): boolean {
  return payload.includes("skills");
}

/** Mode (1): trained skills keep their effective level, never future-flagged. */
export function mapTrainedSkills(
  skills: readonly GameStateSkill[],
): SkillWatchInput[] {
  return skills.map((s) => ({
    skill: s.skill_name,
    level: s.level,
    explicit_future: false,
  }));
}

/** Mode (2): explicit future picks bypass the level gate at level 0. */
export function mapFutureSkills(names: readonly string[]): SkillWatchInput[] {
  return names.map((skill) => ({
    skill,
    level: 0,
    explicit_future: true,
  }));
}

export function mapAbilityKeys(
  abilities: readonly SnapshotSkillAbility[],
): string[] {
  return abilities.map((a) => a.ability_key);
}

export function mapOwnedNames(
  inventory: readonly GameStateInventoryItem[],
  storage: readonly GameStateStorageItem[],
): string[] {
  return [
    ...inventory.map((i) => i.item_name),
    ...storage.map((s) => s.item_name),
  ];
}

/** Disabled manual rules fire nothing, so only enabled rules dedupe auto twins. */
export function enabledRuleConditionValues(
  rules: readonly WatchRule[],
): string[] {
  return rules
    .filter((r) => r.enabled)
    .flatMap((r) => r.conditions.map((c) => c.value));
}

export async function loadTrainedSkillInputs(
  identity: AutoWatchIdentity | null,
  invoke: AutoWatchInvoke,
): Promise<SkillWatchInput[]> {
  if (!identity) return [];
  const skills = await invoke<GameStateSkill[]>(
    "get_game_state_skills",
    identity,
  );
  return mapTrainedSkills(skills);
}

/** Production rebuild feed: live trained skills followed by explicit future picks. */
export async function collectSkillWatchInputs(
  identity: AutoWatchIdentity | null,
  invoke: AutoWatchInvoke,
  futureSkills: readonly string[],
): Promise<SkillWatchInput[]> {
  const trained = await loadTrainedSkillInputs(identity, invoke);
  return [...trained, ...mapFutureSkills(futureSkills)];
}

export async function loadKnownAbilityKeys(
  identity: AutoWatchIdentity | null,
  invoke: AutoWatchInvoke,
): Promise<string[]> {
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
  return mapAbilityKeys(abilities);
}

export async function loadOwnedItemNames(
  identity: AutoWatchIdentity | null,
  invoke: AutoWatchInvoke,
): Promise<string[]> {
  if (!identity) return [];
  const [inventory, storage] = await Promise.all([
    invoke<GameStateInventoryItem[]>("get_game_state_inventory", identity),
    invoke<GameStateStorageItem[]>("get_game_state_storage", identity),
  ]);
  return mapOwnedNames(inventory, storage);
}

export type AutoWatchTimeout = number;

export interface AutoWatchTimerState {
  scheduler: AutoSkillbookSchedulerState;
  rebuildTimer?: AutoWatchTimeout;
  rebuildTimerFromBackoff: boolean;
  listenerRetryTimer?: AutoWatchTimeout;
}

export interface AutoWatchTimerDeps {
  setTimeoutFn: (cb: () => void, delayMs: number) => AutoWatchTimeout;
  clearTimeoutFn: (handle: AutoWatchTimeout | undefined) => void;
  onRebuildTimer: (fromBackoff: boolean) => void;
  onListenerRetryTimer: () => void;
}

export function clearListenerRetryTimer(
  state: AutoWatchTimerState,
  deps: AutoWatchTimerDeps,
): void {
  if (state.listenerRetryTimer !== undefined) {
    deps.clearTimeoutFn(state.listenerRetryTimer);
    state.listenerRetryTimer = undefined;
  }
}

/** Feed one input to the scheduler and execute its timer actions. */
export function dispatchSchedulerInput(
  state: AutoWatchTimerState,
  input: AutoSkillbookSchedulerInput,
  deps: AutoWatchTimerDeps,
): SchedulerAction[] {
  const result = reduceScheduler(state.scheduler, input);
  state.scheduler = result.state;
  for (const action of result.actions) {
    if (action.type !== "schedule") continue;
    if (action.channel === "listener") {
      deps.clearTimeoutFn(state.listenerRetryTimer);
      state.listenerRetryTimer = deps.setTimeoutFn(() => {
        state.listenerRetryTimer = undefined;
        deps.onListenerRetryTimer();
      }, action.delayMs);
    } else {
      deps.clearTimeoutFn(state.rebuildTimer);
      state.rebuildTimerFromBackoff = action.fromBackoff ?? false;
      state.rebuildTimer = deps.setTimeoutFn(() => {
        const fromBackoff = state.rebuildTimerFromBackoff;
        state.rebuildTimer = undefined;
        state.rebuildTimerFromBackoff = false;
        deps.onRebuildTimer(fromBackoff);
      }, action.delayMs);
    }
  }
  return result.actions;
}

export interface SkillsListenerState {
  listenerInstalled: boolean;
  listenerAttaching: boolean;
}

export type AutoWatchEventListen = <T>(
  event: string,
  handler: (event: { payload: T }) => void,
) => Promise<unknown>;

export interface SkillsListenerDeps {
  listen: AutoWatchEventListen;
  dispatch: (input: AutoSkillbookSchedulerInput) => SchedulerAction[];
  scheduleRebuild: () => void;
  isLateAttach: () => boolean;
  clearListenerRetryTimer: () => void;
  logError: (message: string, error: unknown) => void;
  now: () => number;
}

export function createSkillsListenerAdapter(
  state: SkillsListenerState,
  deps: SkillsListenerDeps,
): {
  attachSkillsListener: () => Promise<void>;
  ensureSkillsListener: () => Promise<void>;
} {
  async function attachSkillsListener(): Promise<void> {
    await deps.listen<string[]>("game-state-updated", (event) => {
      if (isSkillsDomainUpdate(event.payload)) deps.scheduleRebuild();
    });
  }

  async function ensureSkillsListener(): Promise<void> {
    if (state.listenerInstalled || state.listenerAttaching) return;
    const lateAttach = deps.isLateAttach();
    state.listenerAttaching = true;
    try {
      await attachSkillsListener();
      state.listenerInstalled = true;
      deps.clearListenerRetryTimer();
      deps.dispatch({
        type: "listenerAttachResult",
        ok: true,
        lateAttach,
        now: deps.now(),
      });
    } catch (e) {
      deps.logError("[auto-watch] Failed to register skills listener:", e);
      deps.dispatch({
        type: "listenerAttachResult",
        ok: false,
        lateAttach,
        now: deps.now(),
      });
    } finally {
      state.listenerAttaching = false;
    }
  }

  return { attachSkillsListener, ensureSkillsListener };
}
