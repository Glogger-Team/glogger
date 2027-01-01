import { ref, watch, type Ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useGameStateStore } from "../stores/gameStateStore";
import { useMarketStore } from "../stores/marketStore";
import { useAggregateStore } from "../stores/aggregateStore";
import {
  isUnifiedSearchQueryAccepted,
  mapUnifiedSearchResults,
  mergeUnifiedCategories,
  searchUnifiedPlayerData,
  type SearchCategory,
  type UnifiedSearchResult,
} from "./unifiedSearchLogic";

// ── Composable ────────────────────────────────────────────────────────────────

export function useUnifiedSearch(
  query: Ref<string>,
  options?: { cap?: number },
) {
  const cap = options?.cap ?? 5;
  const categories = ref<SearchCategory[]>([]);
  const loading = ref(false);

  let searchVersion = 0;

  watch(
    query,
    async (q) => {
      const trimmed = q.trim();
      if (!isUnifiedSearchQueryAccepted(trimmed)) {
        categories.value = [];
        loading.value = false;
        return;
      }

      const version = ++searchVersion;
      loading.value = true;

      const lowerTrimmed = trimmed.toLowerCase();

      // Run player data (sync) and game data (async) in parallel
      const playerResults = searchPlayerData(lowerTrimmed, cap);
      const gameResults = await searchGameData(trimmed, cap);

      if (version !== searchVersion) return;

      // Merge and order categories
      categories.value = mergeUnifiedCategories(playerResults, gameResults);
      loading.value = false;
    },
    { immediate: true },
  );

  return { categories, loading };
}

// ── Player data (synchronous) ─────────────────────────────────────────────────

function searchPlayerData(query: string, cap: number): SearchCategory[] {
  const gameState = useGameStateStore();
  const market = useMarketStore();
  const aggregate = useAggregateStore();

  const vaultNames: Record<string, string> = {};
  for (const vaultKey of Object.keys(gameState.storageByVault)) {
    const meta = gameState.storageVaultsByKey[vaultKey];
    vaultNames[vaultKey] =
      meta?.npc_friendly_name ?? meta?.area_name ?? vaultKey;
  }

  return searchUnifiedPlayerData(
    {
      inventoryItemCounts: gameState.inventoryItemCounts,
      storageByVault: gameState.storageByVault,
      vaultNames,
      aggregateInventory: aggregate.inventory,
      skills: gameState.skills,
      marketValues: market.values,
    },
    query,
    cap,
  );
}

// ── Game data (async, single Tauri command) ──────────────────────────────────

async function searchGameData(
  query: string,
  cap: number,
): Promise<SearchCategory[]> {
  try {
    const results = await invoke<UnifiedSearchResult[]>("unified_search", {
      query,
      limit: cap,
    });
    return mapUnifiedSearchResults(results, cap);
  } catch {
    return [];
  }
}
