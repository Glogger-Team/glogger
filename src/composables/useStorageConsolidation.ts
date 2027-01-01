import { ref, computed, watch } from "vue";
import { useGameStateStore } from "../stores/gameStateStore";
import { useGameDataStore } from "../stores/gameDataStore";
import { useCharacterStore } from "../stores/characterStore";
import { useSettingsStore } from "../stores/settingsStore";
import { useViewPrefs } from "./useViewPrefs";
import {
  isAccountVault,
  ownerKey,
  parseVaultId,
  planConsolidation,
  type ConsolidationPlan,
  type ItemMeta,
  type OwnedItem,
  type PlannedMove,
  type ZoneStop,
} from "./storageConsolidationLogic";

// ── Composable ──────────────────────────────────────────────────────────────

export function useStorageConsolidation() {
  const gameState = useGameStateStore();
  const gameData = useGameDataStore();
  const characterStore = useCharacterStore();
  const settingsStore = useSettingsStore();

  const wizardActive = ref(false);
  const completedMoves = ref<Set<string>>(new Set());

  // ── Cross-alt options (persisted) ────────────────────────────────────────
  // When `includeAlts` is on, storage from every character on the active server
  // is pooled and duplicates are gathered onto `bankKey` (a designated character)
  // where possible. Each alt owns separate storage at every NPC, so a vault's
  // identity in this mode is (character, server, vault_key), not vault_key alone.

  const { prefs, update } = useViewPrefs("inventory.consolidate", {
    includeAlts: false as boolean,
    bankKey: "" as string,
    category: "" as string,
  });
  const includeAlts = computed<boolean>({
    get: () => prefs.value.includeAlts,
    set: (v) => update({ includeAlts: v }),
  });
  const bankKey = computed<string>({
    get: () => prefs.value.bankKey,
    set: (v) => update({ bankKey: v }),
  });
  /** Item-keyword filter (empty = all categories). Only applied in alt mode. */
  const category = computed<string>({
    get: () => prefs.value.category,
    set: (v) => update({ category: v }),
  });

  const activeCharacter = computed(
    () => settingsStore.settings.activeCharacterName ?? "",
  );
  const activeServer = computed(
    () => settingsStore.settings.activeServerName ?? "",
  );

  /** The character duplicates are gathered onto (defaults to the active character). */
  const bankOwnerKey = computed(
    () =>
      prefs.value.bankKey ||
      ownerKey(activeCharacter.value, activeServer.value),
  );

  /** Every item the bank character currently holds (storage or inventory).
   *  Only populated in alt mode; used to scope suggestions to what the bank has. */
  const bankHeldItems = computed<Set<string>>(() => {
    const set = new Set<string>();
    if (!includeAlts.value) return set;
    for (const it of characterStore.allCharacterItems) {
      if (ownerKey(it.character_name, it.server_name) === bankOwnerKey.value)
        set.add(it.item_name);
    }
    return set;
  });

  // Load every character's storage on demand when alt-inclusion turns on.
  watch(
    includeAlts,
    (on) => {
      if (on) characterStore.loadAllCharacterItems();
    },
    { immediate: true },
  );

  // ── Unified storage dataset ──────────────────────────────────────────────

  /** One character whose account-storage rows represent the shared transfer chests
   *  (prefer the active character; else the first character that has any). Used to
   *  count account/transfer-chest contents once instead of once per character. */
  const canonicalAccountOwner = computed(() => {
    const activeK = ownerKey(activeCharacter.value, activeServer.value);
    const owners = new Set<string>();
    let first = "";
    for (const it of characterStore.allCharacterItems) {
      if (!it.is_in_inventory && isAccountVault(it.storage_vault)) {
        const k = ownerKey(it.character_name, it.server_name);
        owners.add(k);
        if (!first) first = k;
      }
    }
    return owners.has(activeK) ? activeK : first;
  });

  const ownedStorage = computed<OwnedItem[]>(() => {
    if (includeAlts.value) {
      const canonical = canonicalAccountOwner.value;
      return (
        characterStore.allCharacterItems
          .filter((it) => !it.is_in_inventory && it.storage_vault)
          // account/transfer chests are shared — keep only one character's copy
          .filter(
            (it) =>
              !isAccountVault(it.storage_vault) ||
              ownerKey(it.character_name, it.server_name) === canonical,
          )
          .map((it) => ({
            character: it.character_name,
            server: it.server_name,
            vaultKey: it.storage_vault,
            itemName: it.item_name,
            stackSize: it.stack_size,
          }))
      );
    }
    const ch = activeCharacter.value;
    const sv = activeServer.value;
    return gameState.storage.map((it) => ({
      character: ch,
      server: sv,
      vaultKey: it.vault_key,
      itemName: it.item_name,
      stackSize: it.stack_size,
    }));
  });

  // ── Capacity helpers ────────────────────────────────────────────────────

  /**
   * Slot capacity of a vault. Favor/attribute unlocks are only known for the
   * active character; for alt-owned vaults we fall back to the theoretical max
   * (accurate for fixed-slot vaults, an upper bound for favor-gated ones).
   * null = unknown (unconstrained).
   */
  function vaultCapacity(id: string): number | null {
    const { character, server, vaultKey } = parseVaultId(
      id,
      activeCharacter.value,
      activeServer.value,
    );
    const vault = gameState.storageVaultsByKey[vaultKey];
    if (!vault) return null;
    if (character === activeCharacter.value && server === activeServer.value) {
      return (
        gameState.getVaultUnlockedSlots(vault) ??
        gameState.getVaultMaxPossibleSlots(vault)
      );
    }
    return gameState.getVaultMaxPossibleSlots(vault);
  }

  // ── Item metadata cache ────────────────────────────────────────────────
  // max_stack_size decides how many slots a consolidation consumes; equip_slot
  // marks gear (excluded from suggestions); keywords drive the category filter.
  // Fetched lazily from the CDN; unresolved names are treated as non-stackable
  // and non-equipment.

  const itemMetaByName = ref<Map<string, ItemMeta | null>>(new Map());

  watch(
    ownedStorage,
    async () => {
      const missing = new Set<string>();
      for (const item of ownedStorage.value) {
        if (!itemMetaByName.value.has(item.itemName))
          missing.add(item.itemName);
      }
      if (missing.size === 0) return;
      const names = [...missing];
      const next = new Map(itemMetaByName.value);
      try {
        const infos = await gameData.resolveItemsBatch(names);
        for (const name of names) {
          const info = infos[name];
          next.set(
            name,
            info
              ? {
                  maxStack: info.max_stack_size,
                  equipSlot: info.equip_slot,
                  keywords: info.keywords ?? [],
                }
              : null,
          );
        }
      } catch {
        // On failure treat as unknown → non-stackable, non-equipment (conservative)
        for (const name of names) if (!next.has(name)) next.set(name, null);
      }
      itemMetaByName.value = next;
    },
    { immediate: true, deep: true },
  );

  /** True when the item is wearable gear (has an equip slot). */
  function isEquipment(itemName: string): boolean {
    return !!itemMetaByName.value.get(itemName)?.equipSlot;
  }

  function itemKeywords(itemName: string): string[] {
    return itemMetaByName.value.get(itemName)?.keywords ?? [];
  }

  // ── Plan generation ───────────────────────────────────────────────────

  const plan = computed<ConsolidationPlan>(() =>
    planConsolidation(ownedStorage.value, {
      includeAlts: includeAlts.value,
      activeCharacter: activeCharacter.value,
      activeServer: activeServer.value,
      bankKey: prefs.value.bankKey,
      category: category.value,
      bankHeldItems: bankHeldItems.value,
      itemMeta: itemMetaByName.value,
      vaultDetails: gameState.storageVaultsByKey,
      vaultList: gameState.storageVaults,
      vaultCapacity,
      completedMoves: completedMoves.value,
    }),
  );

  // ── Action completion ───────────────────────────────────────────────
  // Each cross-zone move has two actions: pickup and dropoff.
  // Local moves have one action (the rearrangement).
  // We track completion of each action separately.

  /** Completed actions, keyed as "pickup|item|vault" or "dropoff|item|vault" or "local|item|from|to" */
  const completedActions = ref<Set<string>>(new Set());

  function pickupKey(move: PlannedMove): string {
    return `pickup|${move.itemName}|${move.fromVaultKey}`;
  }

  function dropoffKey(move: PlannedMove): string {
    return `dropoff|${move.itemName}|${move.toVaultKey}`;
  }

  function localKey(move: PlannedMove): string {
    return `local|${move.itemName}|${move.fromVaultKey}|${move.toVaultKey}`;
  }

  function isPickupDone(move: PlannedMove): boolean {
    return completedActions.value.has(pickupKey(move));
  }

  function isDropoffDone(move: PlannedMove): boolean {
    return completedActions.value.has(dropoffKey(move));
  }

  function isLocalDone(move: PlannedMove): boolean {
    return completedActions.value.has(localKey(move));
  }

  function togglePickup(move: PlannedMove) {
    const key = pickupKey(move);
    const next = new Set(completedActions.value);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    completedActions.value = next;
  }

  function toggleDropoff(move: PlannedMove) {
    const key = dropoffKey(move);
    const next = new Set(completedActions.value);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    completedActions.value = next;
  }

  function toggleLocal(move: PlannedMove) {
    const key = localKey(move);
    const next = new Set(completedActions.value);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    completedActions.value = next;
  }

  // Legacy compat for plan.moves[].completed
  function isMoveCompleted(move: PlannedMove): boolean {
    if (move.fromAreaKey === move.toAreaKey) return isLocalDone(move);
    return isPickupDone(move) && isDropoffDone(move);
  }

  function resetCompletion() {
    completedActions.value = new Set();
  }

  // ── Wizard mode ─────────────────────────────────────────────────────

  function startWizard() {
    wizardActive.value = true;
    resetCompletion();
  }

  function stopWizard() {
    wizardActive.value = false;
  }

  /** Current zone from game state */
  const currentZone = computed(() => {
    const area = gameState.world?.area as { area_name?: string } | null;
    return area?.area_name ?? null;
  });

  /**
   * Items currently in the player's carry bag: pickup was checked done
   * but the corresponding dropoff has NOT been checked done yet.
   */
  const carryBag = computed<Set<string>>(() => {
    const bag = new Set<string>();
    for (const move of plan.value.moves) {
      if (move.fromAreaKey === move.toAreaKey) continue; // local moves don't carry
      if (isPickupDone(move) && !isDropoffDone(move)) {
        bag.add(`${move.itemName}|${move.fromVaultKey}`);
      }
    }
    return bag;
  });

  /** Is this dropoff item currently in the player's carry bag? */
  function isInCarryBag(move: PlannedMove): boolean {
    return carryBag.value.has(`${move.itemName}|${move.fromVaultKey}`);
  }

  /** The zone stop for the player's current location, filtered for actionability */
  const currentZoneStop = computed<ZoneStop | null>(() => {
    if (!currentZone.value) return null;
    const raw = plan.value.zoneStops.find(
      (zs) => zs.areaKey === currentZone.value,
    );
    if (!raw) return null;

    // Filter dropoffs to only items actually in the carry bag
    return {
      ...raw,
      dropoffs: raw.dropoffs.filter((d) => isInCarryBag(d)),
    };
  });

  /** Zone stops not yet completed, excluding current zone */
  const remainingZoneStops = computed(() =>
    plan.value.zoneStops.filter(
      (zs) => !zs.completed && zs.areaKey !== currentZone.value,
    ),
  );

  const completedCount = computed(
    () => plan.value.moves.filter((m) => m.completed).length,
  );
  const totalCount = computed(() => plan.value.moves.length);

  /** Next zone the player should travel to (first incomplete zone that isn't the current zone) */
  const nextZoneStop = computed<ZoneStop | null>(() => {
    for (const zs of plan.value.zoneStops) {
      if (zs.completed) continue;
      if (zs.areaKey === currentZone.value) continue;
      // Only suggest zones where the player has actionable work:
      // - pickups are always actionable
      // - dropoffs only if the item is in carry bag
      // - local moves are always actionable
      const hasPickups = zs.pickups.some((p) => !isPickupDone(p));
      const hasDropoffs = zs.dropoffs.some(
        (d) => !isDropoffDone(d) && isInCarryBag(d),
      );
      const hasLocal = zs.localMoves.some((l) => !isLocalDone(l));
      if (hasPickups || hasDropoffs || hasLocal) return zs;
    }
    return null;
  });

  // ── Auto-detection ──────────────────────────────────────────────────
  // Watch storage changes and auto-check moves when items appear/disappear

  /** Snapshot of storage state for change detection */
  const prevStorageSnapshot = ref<Map<string, Map<string, number>>>(new Map());

  function buildStorageSnapshot(): Map<string, Map<string, number>> {
    const snap = new Map<string, Map<string, number>>();
    for (const item of gameState.storage) {
      if (!snap.has(item.vault_key)) snap.set(item.vault_key, new Map());
      const vaultMap = snap.get(item.vault_key)!;
      vaultMap.set(
        item.item_name,
        (vaultMap.get(item.item_name) ?? 0) + item.stack_size,
      );
    }
    return snap;
  }

  function snapshotVaultQty(
    snap: Map<string, Map<string, number>>,
    vaultKey: string,
    itemName: string,
  ): number {
    return snap.get(vaultKey)?.get(itemName) ?? 0;
  }

  // Watch for storage changes and auto-check matching moves
  watch(
    () => gameState.storage,
    () => {
      if (!wizardActive.value) return;

      const newSnap = buildStorageSnapshot();
      const oldSnap = prevStorageSnapshot.value;

      // Only auto-detect if we have a previous snapshot to compare against
      if (oldSnap.size > 0) {
        for (const move of plan.value.moves) {
          if (move.fromAreaKey === move.toAreaKey) continue; // skip local

          // Auto-check pickup: item quantity decreased at source vault
          if (!isPickupDone(move)) {
            const oldQty = snapshotVaultQty(
              oldSnap,
              move.fromVaultKey,
              move.itemName,
            );
            const newQty = snapshotVaultQty(
              newSnap,
              move.fromVaultKey,
              move.itemName,
            );
            if (oldQty > 0 && newQty < oldQty) {
              togglePickup(move);
            }
          }

          // Auto-check dropoff: item quantity increased at target vault
          if (isPickupDone(move) && !isDropoffDone(move)) {
            const oldQty = snapshotVaultQty(
              oldSnap,
              move.toVaultKey,
              move.itemName,
            );
            const newQty = snapshotVaultQty(
              newSnap,
              move.toVaultKey,
              move.itemName,
            );
            if (newQty > oldQty) {
              toggleDropoff(move);
            }
          }
        }

        // Auto-check local moves too
        for (const move of plan.value.moves) {
          if (move.fromAreaKey !== move.toAreaKey) continue;
          if (isLocalDone(move)) continue;

          const oldFrom = snapshotVaultQty(
            oldSnap,
            move.fromVaultKey,
            move.itemName,
          );
          const newFrom = snapshotVaultQty(
            newSnap,
            move.fromVaultKey,
            move.itemName,
          );
          const oldTo = snapshotVaultQty(
            oldSnap,
            move.toVaultKey,
            move.itemName,
          );
          const newTo = snapshotVaultQty(
            newSnap,
            move.toVaultKey,
            move.itemName,
          );

          if (oldFrom > 0 && newFrom < oldFrom && newTo > oldTo) {
            toggleLocal(move);
          }
        }
      }

      prevStorageSnapshot.value = newSnap;
    },
    { deep: true },
  );

  // Initialize snapshot on wizard start
  watch(wizardActive, (active) => {
    if (active) {
      prevStorageSnapshot.value = buildStorageSnapshot();
    }
  });

  // ── Route stops for trip planner ────────────────────────────────────

  const routeStops = computed(() => {
    const stops: { zone: string; purpose: string; details: string }[] = [];
    for (const zs of plan.value.zoneStops) {
      if (zs.completed) continue;
      for (const p of zs.pickups) {
        if (p.completed) continue;
        stops.push({
          zone: zs.areaKey,
          purpose: "pickup",
          details: `Pick up ${p.itemName} x${p.quantity} from ${p.fromVaultName}`,
        });
      }
      for (const d of zs.dropoffs) {
        if (d.completed) continue;
        stops.push({
          zone: zs.areaKey,
          purpose: "deposit",
          details: `Deposit ${d.itemName} at ${d.toVaultName}`,
        });
      }
    }
    return stops;
  });

  // ── Cross-alt UI helpers ─────────────────────────────────────────────────

  /** Characters available to pool/target: the active character plus every alt
   *  seen in the cross-character data, de-duplicated by (character, server). */
  const availableCharacters = computed(() => {
    const map = new Map<
      string,
      { key: string; character: string; server: string }
    >();
    if (activeCharacter.value) {
      const k = ownerKey(activeCharacter.value, activeServer.value);
      map.set(k, {
        key: k,
        character: activeCharacter.value,
        server: activeServer.value,
      });
    }
    for (const it of characterStore.allCharacterItems) {
      const k = ownerKey(it.character_name, it.server_name);
      if (!map.has(k))
        map.set(k, {
          key: k,
          character: it.character_name,
          server: it.server_name,
        });
    }
    return [...map.values()].sort((a, b) =>
      a.character.localeCompare(b.character),
    );
  });

  const altsLoading = computed(() => characterStore.allCharacterItemsLoading);
  /** Distinct characters contributing storage to the current plan. */
  const charactersInPlan = computed(() => {
    const set = new Set<string>();
    for (const it of ownedStorage.value)
      set.add(ownerKey(it.character, it.server));
    return set.size;
  });

  /** Item-keyword categories present among the bank's non-gear stored items,
   *  with a per-category distinct-item count. Drives the category dropdown. */
  const availableCategories = computed(() => {
    if (!includeAlts.value) return [] as { keyword: string; count: number }[];
    const counts = new Map<string, number>();
    const seen = new Set<string>();
    for (const it of ownedStorage.value) {
      if (seen.has(it.itemName)) continue;
      if (isEquipment(it.itemName)) continue;
      if (!bankHeldItems.value.has(it.itemName)) continue;
      seen.add(it.itemName);
      for (const kw of itemKeywords(it.itemName)) {
        if (kw.startsWith("Lint_")) continue; // internal/dev keywords
        counts.set(kw, (counts.get(kw) ?? 0) + 1);
      }
    }
    return [...counts.entries()]
      .map(([keyword, count]) => ({ keyword, count }))
      .sort((a, b) => a.keyword.localeCompare(b.keyword));
  });

  return {
    plan,
    wizardActive,
    startWizard,
    stopWizard,
    currentZone,
    currentZoneStop,
    nextZoneStop,
    carryBag,
    remainingZoneStops,
    completedCount,
    totalCount,
    // Cross-alt options
    includeAlts,
    bankKey,
    bankOwnerKey,
    category,
    availableCharacters,
    availableCategories,
    altsLoading,
    charactersInPlan,
    // Action tracking (separate pickup/dropoff/local checkboxes)
    isPickupDone,
    isDropoffDone,
    isLocalDone,
    togglePickup,
    toggleDropoff,
    toggleLocal,
    isInCarryBag,
    isMoveCompleted,
    resetCompletion,
    routeStops,
  };
}
