/** An overworld zone the trip planner can route to, keyed by its CDN area key. */
export interface ZoneOption {
  key: string;
  name: string;
}

/** Overworld zones offered as trip-planning start/destination points. */
export const ZONES: readonly ZoneOption[] = [
  { key: "AreaNewbieIsland", name: "Anagoge Island" },
  { key: "AreaSerbule", name: "Serbule" },
  { key: "AreaSerbule2", name: "Serbule Hills" },
  { key: "AreaEltibule", name: "Eltibule" },
  { key: "AreaSunVale", name: "Sun Vale" },
  { key: "AreaKurMountains", name: "Kur Mountains" },
  { key: "AreaCasino", name: "Red Wing Casino" },
  { key: "AreaDesert1", name: "Ilmari" },
  { key: "AreaRahu", name: "Rahu" },
  { key: "AreaGazluk", name: "Gazluk" },
  { key: "AreaFaeRealm1", name: "Fae Realm" },
  { key: "AreaPovus", name: "Povus" },
  { key: "AreaDesert2", name: "Phantom Ilmari Desert" },
  { key: "AreaVidaria", name: "Vidaria" },
  { key: "AreaStatehelm", name: "Statehelm" },
  { key: "AreaCave2", name: "Winter Nexus" },
  { key: "AreaPlanes", name: "Existential Planes" },
];

const FRIENDLY_TO_KEY: Record<string, string> = {};
for (const zone of ZONES) {
  FRIENDLY_TO_KEY[zone.name] = zone.key;
}

// Live game state uses these names where the planner displays a different one.
FRIENDLY_TO_KEY["Ilmari Desert"] = "AreaDesert1";
FRIENDLY_TO_KEY["Gazluk Plateau"] = "AreaGazluk";
FRIENDLY_TO_KEY["Existential Planes"] = "AreaPlanes";
FRIENDLY_TO_KEY["Phantom Ilmari Desert"] = "AreaDesert2";

/** Resolve a friendly area name (or its game-state alias) to a CDN zone key. */
export function resolveZoneKey(
  name: string | null | undefined,
): string | undefined {
  if (!name) return undefined;
  // Live game state carries CDN area keys; the resolver table holds friendly
  // names. Pass a known key through so planning starts where the player is.
  if (name.startsWith("Area")) return name;
  return FRIENDLY_TO_KEY[name];
}

/** Display name for a CDN zone key; falls back to the key itself. */
export function zoneName(key: string): string {
  return ZONES.find((zone) => zone.key === key)?.name ?? key;
}
