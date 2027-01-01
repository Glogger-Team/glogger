/**
 * Pure helpers for Recipe Items widget location display and refresh fingerprinting.
 * Kept free of Vue/store deps so node --test can pin them directly.
 */

export interface RecipeItemLocationLike {
  location: string;
  count: number;
}

export interface StorageRowLike {
  vault_key: string;
  item_name: string;
  stack_size: number;
}

export interface StorageVaultZoneLike {
  vault_key: string;
  npc_friendly_name: string | null;
}

/**
 * Build the vault_key -> friendly label map from storage vault zones.
 * Null/empty friendly names are skipped so resolveRecipeItemLocationLabel
 * applies the Account Storage fallback instead of a raw key.
 */
export function buildRecipeVaultLabels(
  zones: readonly StorageVaultZoneLike[],
): Map<string, string> {
  const labels = new Map<string, string>();
  for (const zone of zones) {
    if (zone.npc_friendly_name) {
      labels.set(zone.vault_key, zone.npc_friendly_name);
    }
  }
  return labels;
}

/**
 * Resolve a storage location key to a player-facing label.
 * Friendly vault names win only when a real name is known; otherwise
 * Account Storage vault keys fall back to "Account Storage (<loc>)".
 */
export function resolveRecipeItemLocationLabel(
  location: string,
  vaultLabels: ReadonlyMap<string, string>,
): string {
  if (location === "Inventory") return "Inventory";
  const friendly = vaultLabels.get(location);
  if (friendly) return friendly;
  if (location.startsWith("*AccountStorage_")) {
    return `Account Storage (${location.replace("*AccountStorage_", "")})`;
  }
  return location;
}

/** Format "Vault ×count, ..." location summaries for one recipe item row. */
export function formatRecipeItemLocations(
  locations: readonly RecipeItemLocationLike[],
  vaultLabels: ReadonlyMap<string, string>,
): string {
  if (locations.length === 0) return "";
  return locations
    .map(
      (loc) =>
        `${resolveRecipeItemLocationLabel(loc.location, vaultLabels)} ×${loc.count}`,
    )
    .join(", ");
}

/**
 * Fingerprint storage rows so stack/count and vault placement changes trigger
 * a reload. Includes vault_key so moving the same item stack between vaults
 * changes the fingerprint.
 */
export function buildRecipeStorageFingerprint(
  rows: readonly StorageRowLike[],
): string {
  return rows
    .map((s) => `${s.vault_key}:${s.item_name}:${s.stack_size}`)
    .sort()
    .join("\0");
}
