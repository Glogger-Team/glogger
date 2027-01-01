import type { AppView } from "../components/MenuBar.vue";
import type { ItemInfo } from "../types/gameData/items";
import type { RecipeInfo } from "../types/gameData/recipes";
import type { NpcInfo } from "../types/gameData/npcs";
import type { QuestInfo } from "../types/gameData/quests";

// ── Result types ──────────────────────────────────────────────────────────────

export interface SearchNavigation {
  view: AppView;
  subTab?: string;
  entityType?: string;
  entityId?: string | number;
}

export interface SearchResult {
  category: string;
  label: string;
  detail: string;
  navigation: SearchNavigation;
}

export interface SearchCategory {
  name: string;
  results: SearchResult[];
}

// ── Player data (synchronous) ─────────────────────────────────────────────────

export interface QuickPlayerSearchInput {
  inventoryItemCounts: Readonly<Record<string, number>>;
  storageByVault: Readonly<
    Record<string, readonly { item_name: string; stack_size: number }[]>
  >;
  /** Vault key → friendly label (already resolved from vault metadata). */
  vaultNames: Readonly<Record<string, string>>;
  aggregateInventory: readonly {
    item_name: string;
    total_stack_size: number;
    characters: readonly { character_name: string }[];
  }[];
  skills: readonly { skill_name: string; level: number; xp: number }[];
  marketValuesByName: Readonly<Record<string, { market_value: number }>>;
}

export function searchQuickPlayerData(
  input: QuickPlayerSearchInput,
  query: string,
  cap: number,
): SearchCategory[] {
  const needle = query.toLowerCase();
  const yourItems: SearchResult[] = [];
  const yourSkills: SearchResult[] = [];
  const seen = new Set<string>();

  function marketSuffix(name: string): string {
    const mv = input.marketValuesByName[name];
    return mv ? ` · ${mv.market_value.toLocaleString()}g` : "";
  }

  function vaultName(vaultKey: string): string {
    return input.vaultNames[vaultKey] ?? vaultKey;
  }

  // 1. Backpack / live inventory (current character)
  for (const [name, count] of Object.entries(input.inventoryItemCounts)) {
    if (yourItems.length >= cap) break;
    if (name.toLowerCase().includes(needle)) {
      seen.add(name);
      yourItems.push({
        category: "Your Items",
        label: name,
        detail: `x${count} · Backpack${marketSuffix(name)}`,
        navigation: { view: "inventory", subTab: "storage" },
      });
    }
  }

  // 2. Vault storage (current character) — items not already matched from backpack
  if (yourItems.length < cap) {
    const vaultItems = new Map<
      string,
      { total: number; locations: string[] }
    >();
    for (const [vaultKey, items] of Object.entries(input.storageByVault)) {
      for (const item of items) {
        if (!item.item_name.toLowerCase().includes(needle)) continue;
        if (seen.has(item.item_name)) continue;
        const existing = vaultItems.get(item.item_name);
        const loc = vaultName(vaultKey);
        if (existing) {
          existing.total += item.stack_size;
          if (!existing.locations.includes(loc)) existing.locations.push(loc);
        } else {
          vaultItems.set(item.item_name, {
            total: item.stack_size,
            locations: [loc],
          });
        }
      }
    }
    for (const [name, info] of vaultItems) {
      if (yourItems.length >= cap) break;
      seen.add(name);
      const locs =
        info.locations.length <= 2
          ? info.locations.join(", ")
          : `${info.locations[0]} +${info.locations.length - 1} more`;
      yourItems.push({
        category: "Your Items",
        label: name,
        detail: `x${info.total} · ${locs}${marketSuffix(name)}`,
        navigation: { view: "inventory", subTab: "vaults" },
      });
    }
  }

  // 3. Aggregate inventory (other characters on same server)
  if (yourItems.length < cap) {
    for (const item of input.aggregateInventory) {
      if (yourItems.length >= cap) break;
      if (seen.has(item.item_name)) continue;
      if (!item.item_name.toLowerCase().includes(needle)) continue;
      seen.add(item.item_name);
      const chars = item.characters.map((c) => c.character_name).join(", ");
      yourItems.push({
        category: "Your Items",
        label: item.item_name,
        detail: `x${item.total_stack_size} · ${chars}${marketSuffix(item.item_name)}`,
        navigation: { view: "inventory", subTab: "vaults" },
      });
    }
  }

  // Your Skills
  for (const skill of input.skills) {
    if (yourSkills.length >= cap) break;
    if (skill.skill_name.toLowerCase().includes(needle)) {
      yourSkills.push({
        category: "Your Skills",
        label: skill.skill_name,
        detail: `Lv ${skill.level} · ${skill.xp.toLocaleString()} XP`,
        navigation: { view: "character", subTab: "skills" },
      });
    }
  }

  return [
    { name: "Your Items", results: yourItems },
    { name: "Your Skills", results: yourSkills },
  ];
}

// ── Game data (async results mapped to categories) ────────────────────────────

export interface QuickGameSearchInput {
  items: readonly ItemInfo[];
  recipes: readonly RecipeInfo[];
  npcs: readonly NpcInfo[];
  quests: readonly QuestInfo[];
  marketValues: readonly { item_name: string; market_value: number }[];
}

export function searchQuickGameData(
  input: QuickGameSearchInput,
  query: string,
  cap: number,
): SearchCategory[] {
  const needle = query.toLowerCase();

  const gameItems: SearchResult[] = input.items.slice(0, cap).map((item) => ({
    category: "Game Items",
    label: item.name,
    detail: item.keywords?.join(", ") ?? "",
    navigation: {
      view: "data-browser" as AppView,
      subTab: "items",
      entityType: "item",
      entityId: item.name,
    },
  }));

  const gameRecipes: SearchResult[] = input.recipes
    .slice(0, cap)
    .map((recipe) => ({
      category: "Game Recipes",
      label: recipe.name,
      detail: [
        recipe.skill,
        recipe.skill_level_req ? `Lv ${recipe.skill_level_req}` : null,
      ]
        .filter(Boolean)
        .join(" · "),
      navigation: {
        view: "data-browser" as AppView,
        subTab: "recipes",
        entityType: "recipe",
        entityId: recipe.name,
      },
    }));

  const gameNpcs: SearchResult[] = input.npcs.slice(0, cap).map((npc) => ({
    category: "NPCs",
    label: npc.name,
    detail: npc.area_name ?? "",
    navigation: {
      view: "data-browser" as AppView,
      subTab: "npcs",
      entityType: "npc",
      entityId: npc.key,
    },
  }));

  const gameQuests: SearchResult[] = input.quests
    .slice(0, cap)
    .map((quest) => ({
      category: "Quests",
      label: quest.raw.Name ?? quest.internal_name,
      detail: quest.raw.DisplayedLocation ?? "",
      navigation: {
        view: "data-browser" as AppView,
        subTab: "quests",
        entityType: "quest",
        entityId: quest.internal_name,
      },
    }));

  const marketResults: SearchResult[] = [];
  for (const mv of input.marketValues) {
    if (marketResults.length >= cap) break;
    if (mv.item_name.toLowerCase().includes(needle)) {
      marketResults.push({
        category: "Market Values",
        label: mv.item_name,
        detail: `${mv.market_value.toLocaleString()}g`,
        navigation: { view: "economics", subTab: "market-prices" },
      });
    }
  }

  return [
    { name: "Game Items", results: gameItems },
    { name: "Game Recipes", results: gameRecipes },
    { name: "NPCs", results: gameNpcs },
    { name: "Quests", results: gameQuests },
    { name: "Market Values", results: marketResults },
  ];
}
