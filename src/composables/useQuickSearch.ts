import { ref, watch, type Ref } from "vue";
import { useGameStateStore } from "../stores/gameStateStore";
import { useGameDataStore } from "../stores/gameDataStore";
import { useMarketStore } from "../stores/marketStore";
import { useAggregateStore } from "../stores/aggregateStore";
import {
  searchQuickGameData,
  searchQuickPlayerData,
  type SearchCategory,
} from "./quickSearchLogic";

// ── Composable ────────────────────────────────────────────────────────────────

export function useQuickSearch(query: Ref<string>, options?: { cap?: number }) {
  const cap = options?.cap ?? 5;
  const categories = ref<SearchCategory[]>([]);
  const loading = ref(false);

  let searchVersion = 0;

  watch(
    query,
    async (q) => {
      const trimmed = q.trim().toLowerCase();
      if (!trimmed || trimmed.length < 2) {
        categories.value = [];
        loading.value = false;
        return;
      }

      const version = ++searchVersion;
      loading.value = true;

      // Player data searches are synchronous from store refs
      const playerResults = searchPlayerData(trimmed, cap);

      // Game data searches are async (Tauri invocations)
      const gameResults = await searchGameData(trimmed, cap);

      // Only apply if this is still the latest search
      if (version !== searchVersion) return;

      categories.value = [...playerResults, ...gameResults].filter(
        (c) => c.results.length > 0,
      );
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

  return searchQuickPlayerData(
    {
      inventoryItemCounts: gameState.inventoryItemCounts,
      storageByVault: gameState.storageByVault,
      vaultNames,
      aggregateInventory: aggregate.inventory,
      skills: gameState.skills,
      marketValuesByName: market.valuesByName,
    },
    query,
    cap,
  );
}

// ── Game data (async, Tauri invocations) ──────────────────────────────────────

async function searchGameData(
  query: string,
  cap: number,
): Promise<SearchCategory[]> {
  const gameData = useGameDataStore();
  const market = useMarketStore();

  // Fire all searches in parallel
  const [items, recipes, npcs, quests] = await Promise.all([
    gameData.searchItems(query).catch(() => []),
    gameData.searchRecipes(query, cap).catch(() => []),
    gameData.searchNpcs(query).catch(() => []),
    gameData.searchQuests(query).catch(() => []),
  ]);

  return searchQuickGameData(
    {
      items,
      recipes,
      npcs,
      quests,
      marketValues: market.values,
    },
    query,
    cap,
  );
}
