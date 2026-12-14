import { invoke } from "@tauri-apps/api/core";
import type { TravelConfig } from "../types/tripRouter.specta.ts";
import { CASINO_PORTAL_BY_PHASE, type MoonPhaseName } from "./useMoonPhase.ts";

const CONFIG_KEY = "tripPlannerWidget.config";

/** Routing-relevant subset of the trip planner's persisted widget config. */
export interface SavedTravelConfig {
  primaryBind?: string | null;
  secondaryBind?: string | null;
  mushroomCircle?: string | null;
  useTpMachine?: boolean;
}

/**
 * Build a routing config from saved settings and the current moon phase.
 * Defaults: no binds, no circle attunement, no TP machine, no casino-portal
 * restriction. A known phase restricts the casino edge to its destination;
 * an unknown or unavailable phase leaves both casino edges available.
 */
export function travelConfigFrom(
  saved: Partial<SavedTravelConfig> | null | undefined,
  gamePhase: string | null | undefined,
): TravelConfig {
  const destination = gamePhase
    ? CASINO_PORTAL_BY_PHASE[gamePhase as MoonPhaseName]
    : undefined;
  return {
    primaryBind: saved?.primaryBind ?? null,
    secondaryBind: saved?.secondaryBind ?? null,
    mushroomCircle1: saved?.mushroomCircle ?? null,
    mushroomCircle2: null,
    useTpMachine: saved?.useTpMachine ?? false,
    casinoPortal: destination ? destination.toLowerCase() : null,
  };
}

/** Read the widget config and apply the moon-phase casino-portal override. */
export async function loadTravelConfig(): Promise<TravelConfig> {
  let saved: Partial<SavedTravelConfig> = {};
  try {
    const raw = localStorage.getItem(CONFIG_KEY);
    if (raw) saved = { ...saved, ...JSON.parse(raw) };
  } catch {
    /* malformed or unavailable storage: use defaults */
  }

  let gamePhase: string | null = null;
  try {
    const phase = await invoke<{ game_phase: string }>(
      "get_current_moon_phase",
    );
    gamePhase = phase.game_phase;
  } catch {
    // Moon phase unavailable: the solver keeps both casino edges.
  }
  return travelConfigFrom(saved, gamePhase);
}
