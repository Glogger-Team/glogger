/**
 * Pure, dependency-free core of the storage consolidation planner.
 *
 * No Vue, Pinia, or Tauri imports — runnable under plain `node --test`
 * (see `storageConsolidationLogic.test.ts`). The composable
 * (`useStorageConsolidation.ts`) supplies vault metadata/capacity callbacks
 * and wires the plan to stores and IPC.
 */

/** A single item that needs to move from one vault to another */
export interface PlannedMove {
  itemName: string;
  quantity: number;
  fromVaultKey: string;
  fromVaultName: string;
  fromAreaKey: string | null;
  toVaultKey: string;
  toVaultName: string;
  toAreaKey: string | null;
  /** Why this move was suggested */
  reason: "duplicate" | "type_specific";
  /** Has the player completed this move (auto-detected or manual check) */
  completed: boolean;
  /** Target vault's current occupied slot count (for capacity hints in the UI) */
  toVaultOccupied: number;
  /** Target vault's slot capacity, or null when unknown (unconstrained) */
  toVaultCapacity: number | null;
  /** Owning character of the source vault (for cross-alt moves). */
  fromCharacter: string;
  /** Owning character of the target vault (for cross-alt moves). */
  toCharacter: string;
  /** True when source and target belong to different characters. */
  crossCharacter: boolean;
}

/**
 * An item that could not be fully consolidated because every candidate target
 * vault is at (or near) its slot capacity. Surfaced so the plan can warn the
 * player instead of silently suggesting an impossible move.
 */
export interface BlockedConsolidation {
  itemName: string;
  /** Total quantity of the item left un-consolidated (still scattered). */
  leftoverQuantity: number;
  /** Number of separate stacks left behind across the leftover vaults. */
  leftoverStacks: number;
  /** Friendly names of the vaults where the leftover stacks remain. */
  leftoverVaultNames: string[];
  /** Friendly name of the vault we consolidated into (best available). */
  targetVaultName: string;
  /** True when nothing could be moved at all (target had no free slots). */
  fullyBlocked: boolean;
}

/** All moves grouped by zone, with pickups and dropoffs separated */
export interface ZoneStop {
  areaKey: string;
  areaName: string;
  /** Items to pick up from vaults here and carry to another zone */
  pickups: PlannedMove[];
  /** Items arriving from another zone to deposit in vaults here */
  dropoffs: PlannedMove[];
  /** Items moving between two vaults in this same zone (no carrying needed) */
  localMoves: PlannedMove[];
  completed: boolean;
}

export interface ConsolidationPlan {
  moves: PlannedMove[];
  zoneStops: ZoneStop[];
  slotsSaved: number;
  itemsToMove: number;
  zonesInvolved: number;
  typeSpecificSuggestions: number;
  /** Items that couldn't be fully consolidated due to full target vaults. */
  blockedItems: BlockedConsolidation[];
}

/** One stored stack (one storage entry == one slot). */
export interface OwnedItem {
  character: string;
  server: string;
  vaultKey: string;
  itemName: string;
  stackSize: number;
}

export interface ItemMeta {
  maxStack: number | null;
  equipSlot: string | null;
  keywords: string[];
}

export interface VaultDetailLike {
  npc_friendly_name?: string | null;
  area?: string | null;
  area_name?: string | null;
}

export interface ConsolidationContext {
  includeAlts: boolean;
  activeCharacter: string;
  activeServer: string;
  /** Persisted designated bank owner token (empty = active character). */
  bankKey: string;
  /** Item-keyword filter (empty = all categories). Only applied in alt mode. */
  category: string;
  bankHeldItems: ReadonlySet<string>;
  itemMeta: ReadonlyMap<string, ItemMeta | null>;
  vaultDetails: Readonly<Record<string, VaultDetailLike | undefined>>;
  vaultList: readonly VaultDetailLike[];
  /** Slot capacity for a composite vault id (favor/attribute aware). */
  vaultCapacity: (vaultId: string) => number | null;
  /** Completed move keys (`item|from|to`) for legacy plan.completed. */
  completedMoves: ReadonlySet<string>;
}

/** Separator for composite (character, server, vault) identities. */
export const VAULT_SEP = "\u001f";
/** Owner token for account-wide "transfer chest" storage shared by all characters. */
export const SHARED_OWNER = "*Account*";

/** Account-wide transfer chests (`*AccountStorage_*`) are shared across every
 *  character, so their contents must be counted once, not once per character. */
export function isAccountVault(vaultKey: string): boolean {
  return vaultKey.startsWith("*AccountStorage");
}

export function ownerKey(character: string, server: string): string {
  return `${character}${VAULT_SEP}${server}`;
}

/** Friendly owner label; the shared account token renders as "Account". */
export function ownerDisplay(character: string): string {
  return character === SHARED_OWNER ? "Account" : character;
}

export interface ParsedVaultId {
  character: string;
  server: string;
  vaultKey: string;
}

/** Composite vault id. Single-character mode uses the raw vault_key; in alt mode
 *  account/transfer chests get the shared owner so they collapse to one vault. */
export function makeVaultId(
  character: string,
  server: string,
  vaultKey: string,
  includeAlts: boolean,
): string {
  if (!includeAlts) return vaultKey;
  const owner = isAccountVault(vaultKey) ? SHARED_OWNER : character;
  return `${owner}${VAULT_SEP}${server}${VAULT_SEP}${vaultKey}`;
}

export function parseVaultId(
  id: string,
  activeCharacter: string,
  activeServer: string,
): ParsedVaultId {
  const first = id.indexOf(VAULT_SEP);
  if (first === -1) {
    return {
      character: activeCharacter,
      server: activeServer,
      vaultKey: id,
    };
  }
  const last = id.lastIndexOf(VAULT_SEP);
  return {
    character: id.slice(0, first),
    server: id.slice(first + 1, last),
    vaultKey: id.slice(last + 1),
  };
}

export function isRoutableZone(zone: string | null): zone is string {
  if (!zone) return false;
  if (zone === "*") return false;
  if (!zone.startsWith("Area")) return false;
  return true;
}

/**
 * Slots a target vault must gain to absorb `incomingStacks`/`incomingQty` of an
 * item it already holds (`targetStacks` slots, `targetQty` count). Stackable
 * items merge into existing stacks (often 0 new slots); non-stackable items
 * need one slot per incoming stack.
 */
export function newSlotsNeeded(
  maxStack: number,
  targetStacks: number,
  targetQty: number,
  incomingStacks: number,
  incomingQty: number,
): number {
  if (maxStack <= 1) return incomingStacks; // non-stackable: every stack keeps a slot
  const slotsAfter = Math.ceil((targetQty + incomingQty) / maxStack);
  return Math.max(0, slotsAfter - targetStacks);
}

interface Holding {
  vk: string;
  qty: number;
  stacks: number;
}

/** Build the duplicate-consolidation plan (moves, blocked items, zone stops). */
export function planConsolidation(
  owned: readonly OwnedItem[],
  ctx: ConsolidationContext,
): ConsolidationPlan {
  const { includeAlts, activeCharacter, activeServer } = ctx;
  const moves: PlannedMove[] = [];
  const blockedItems: BlockedConsolidation[] = [];
  let slotsSaved = 0;

  const bankOwner = ctx.bankKey || ownerKey(activeCharacter, activeServer);

  function vaultName(id: string): string {
    const { vaultKey } = parseVaultId(id, activeCharacter, activeServer);
    const detail = ctx.vaultDetails[vaultKey];
    return detail?.npc_friendly_name ?? vaultKey;
  }

  function vaultArea(id: string): string | null {
    return (
      ctx.vaultDetails[parseVaultId(id, activeCharacter, activeServer).vaultKey]
        ?.area ?? null
    );
  }

  /** Vault name, prefixed with its owning character when alts are pooled. */
  function vaultLabel(id: string): string {
    const name = vaultName(id);
    return includeAlts
      ? `[${ownerDisplay(parseVaultId(id, activeCharacter, activeServer).character)}] ${name}`
      : name;
  }

  function isBankVault(id: string): boolean {
    const { character, server } = parseVaultId(
      id,
      activeCharacter,
      activeServer,
    );
    return ownerKey(character, server) === bankOwner;
  }

  const occupiedByVault = new Map<string, number>();
  for (const it of owned) {
    const id = makeVaultId(it.character, it.server, it.vaultKey, includeAlts);
    occupiedByVault.set(id, (occupiedByVault.get(id) ?? 0) + 1);
  }

  /** Currently occupied slots in a vault (one storage entry == one slot). */
  function vaultOccupied(id: string): number {
    return occupiedByVault.get(id) ?? 0;
  }

  /** Max stack size for an item: >1 stackable, 1 non-stackable, Infinity if not yet resolved. */
  function maxStack(itemName: string): number {
    if (!ctx.itemMeta.has(itemName)) return Infinity; // avoid false "full" during load
    const s = ctx.itemMeta.get(itemName)?.maxStack ?? null;
    return s != null && s > 1 ? s : 1;
  }

  /** True when the item is wearable gear (has an equip slot). */
  function isEquipment(itemName: string): boolean {
    return !!ctx.itemMeta.get(itemName)?.equipSlot;
  }

  function itemKeywords(itemName: string): string[] {
    return ctx.itemMeta.get(itemName)?.keywords ?? [];
  }

  /**
   * Whether an item should appear as a consolidation candidate. Gear is always
   * excluded. In alt mode, suggestions are further scoped to the selected
   * category and to items the bank character already holds.
   */
  function isCandidate(itemName: string): boolean {
    if (isEquipment(itemName)) return false;
    if (!includeAlts) return true;
    if (ctx.category && !itemKeywords(itemName).includes(ctx.category))
      return false;
    return ctx.bankHeldItems.has(itemName);
  }

  // ── Step 1: Find duplicates (capacity-aware) ─────────────────────

  // Group: item_name → vaultId → { qty, stacks } (one storage entry == one slot).
  // vaultId is the composite (character, server, vault_key) so each alt's storage
  // at the same NPC stays distinct.
  const itemVaults = new Map<string, Map<string, Holding>>();
  for (const item of owned) {
    if (!isCandidate(item.itemName)) continue; // exclude gear / off-category / non-bank items
    const id = makeVaultId(
      item.character,
      item.server,
      item.vaultKey,
      includeAlts,
    );
    if (!itemVaults.has(item.itemName))
      itemVaults.set(item.itemName, new Map());
    const vm = itemVaults.get(item.itemName)!;
    const cur = vm.get(id) ?? { vk: id, qty: 0, stacks: 0 };
    cur.qty += item.stackSize;
    cur.stacks += 1;
    vm.set(id, cur);
  }

  // Running free-slot budget per vault. Sources free slots as items leave them,
  // which can make room for another item's consolidation processed later.
  const freeBudget = new Map<string, number>();
  function budget(key: string): number {
    if (!freeBudget.has(key)) {
      const cap = ctx.vaultCapacity(key);
      freeBudget.set(key, cap == null ? Infinity : cap - vaultOccupied(key));
    }
    return freeBudget.get(key)!;
  }

  const bankRank = (vk: string) => (includeAlts && isBankVault(vk) ? 1 : 0);

  function pushMove(itemName: string, src: Holding, targetKey: string) {
    const moveKey = `${itemName}|${src.vk}|${targetKey}`;
    const from = parseVaultId(src.vk, activeCharacter, activeServer);
    const to = parseVaultId(targetKey, activeCharacter, activeServer);
    moves.push({
      itemName,
      quantity: src.qty,
      fromVaultKey: src.vk,
      fromVaultName: vaultName(src.vk),
      fromAreaKey: vaultArea(src.vk),
      toVaultKey: targetKey,
      toVaultName: vaultName(targetKey),
      toAreaKey: vaultArea(targetKey),
      reason: "duplicate",
      completed: ctx.completedMoves.has(moveKey),
      toVaultOccupied: vaultOccupied(targetKey),
      toVaultCapacity: ctx.vaultCapacity(targetKey),
      fromCharacter: ownerDisplay(from.character),
      toCharacter: ownerDisplay(to.character),
      // Account/transfer chests are reachable from any character, so a move that
      // touches one is NOT a character switch — only real-char↔real-char moves are.
      crossCharacter:
        from.character !== SHARED_OWNER &&
        to.character !== SHARED_OWNER &&
        ownerKey(from.character, from.server) !==
          ownerKey(to.character, to.server),
    });
  }

  // Process item groups in a stable order for deterministic plans.
  const itemNames = [...itemVaults.keys()].sort();
  for (const itemName of itemNames) {
    const vaultMap = itemVaults.get(itemName)!;
    if (vaultMap.size < 2) continue;

    // Candidate holders. With a designated bank, its vaults rank first so
    // duplicates gather onto the bank where capacity allows; otherwise
    // most-of-this-item first (fewest moves, most already there).
    const holders = [...vaultMap.values()].sort(
      (a, b) =>
        bankRank(b.vk) - bankRank(a.vk) || b.qty - a.qty || b.stacks - a.stacks,
    );
    const totalQty = holders.reduce((s, h) => s + h.qty, 0);
    const totalStacks = holders.reduce((s, h) => s + h.stacks, 0);

    // Prefer a single target that can hold ALL the duplicates outright.
    let target: Holding | null = null;
    for (const cand of holders) {
      const incomingStacks = totalStacks - cand.stacks;
      const incomingQty = totalQty - cand.qty;
      const need = newSlotsNeeded(
        maxStack(itemName),
        cand.stacks,
        cand.qty,
        incomingStacks,
        incomingQty,
      );
      if (need <= budget(cand.vk)) {
        target = cand;
        break;
      }
    }

    if (target) {
      // Full consolidation into `target`.
      const incomingStacks = totalStacks - target.stacks;
      const incomingQty = totalQty - target.qty;
      const need = newSlotsNeeded(
        maxStack(itemName),
        target.stacks,
        target.qty,
        incomingStacks,
        incomingQty,
      );
      freeBudget.set(target.vk, budget(target.vk) - need);
      for (const h of holders) {
        if (h.vk === target.vk) continue;
        freeBudget.set(h.vk, budget(h.vk) + h.stacks); // source empties, frees slots
        pushMove(itemName, h, target.vk);
      }
      slotsSaved += incomingStacks - need;
      continue;
    }

    // No holder can take everything — reroute to the roomiest holder (bank
    // first when designated) and move as many stacks as fit, flagging the rest.
    const roomiest = [...holders].sort(
      (a, b) =>
        bankRank(b.vk) - bankRank(a.vk) ||
        budget(b.vk) - budget(a.vk) ||
        b.qty - a.qty,
    )[0];
    const ms = maxStack(itemName);
    let runQty = roomiest.qty;
    let runSlots = roomiest.stacks;
    let runBudget = budget(roomiest.vk);
    // Move smallest sources first so we empty as many vaults as possible.
    const sources = holders
      .filter((h) => h.vk !== roomiest.vk)
      .sort((a, b) => a.stacks - b.stacks || a.qty - b.qty);
    const left: Holding[] = [];
    let movedStacks = 0;
    let addedSlots = 0;
    for (const src of sources) {
      const cost =
        ms <= 1
          ? src.stacks
          : Math.max(0, Math.ceil((runQty + src.qty) / ms) - runSlots);
      if (cost <= runBudget) {
        runBudget -= cost;
        runQty += src.qty;
        runSlots = ms <= 1 ? runSlots + src.stacks : Math.ceil(runQty / ms);
        addedSlots += cost;
        movedStacks += src.stacks;
        freeBudget.set(src.vk, budget(src.vk) + src.stacks);
        pushMove(itemName, src, roomiest.vk);
      } else {
        left.push(src);
      }
    }
    freeBudget.set(roomiest.vk, runBudget);
    slotsSaved += movedStacks - addedSlots;

    blockedItems.push({
      itemName,
      leftoverQuantity: left.reduce((s, h) => s + h.qty, 0),
      leftoverStacks: left.reduce((s, h) => s + h.stacks, 0),
      leftoverVaultNames: left.map((h) => vaultLabel(h.vk)),
      targetVaultName: vaultLabel(roomiest.vk),
      fullyBlocked: movedStacks === 0,
    });
  }

  // ── Build zone stops ─────────────────────────────────────────────
  // Classify each move:
  //   - localMoves: source and target in same zone (no carrying)
  //   - cross-zone: pickup at source zone, dropoff at target zone
  //
  // Key insight: dropoffs should only appear at a zone AFTER the
  // corresponding pickup zone has been visited. We order zones so
  // pickup-only zones come first, then zones that are both pickup
  // and dropoff, then dropoff-only zones.

  const perZonePickups = new Map<string, PlannedMove[]>();
  const perZoneDropoffs = new Map<string, PlannedMove[]>();
  const perZoneLocal = new Map<string, PlannedMove[]>();

  for (const move of moves) {
    const from = move.fromAreaKey;
    const to = move.toAreaKey;
    const sameZone = from && to && from === to;

    if (sameZone && isRoutableZone(from)) {
      if (!perZoneLocal.has(from)) perZoneLocal.set(from, []);
      perZoneLocal.get(from)!.push(move);
    } else {
      if (isRoutableZone(from)) {
        if (!perZonePickups.has(from)) perZonePickups.set(from, []);
        perZonePickups.get(from)!.push(move);
      }
      if (isRoutableZone(to)) {
        if (!perZoneDropoffs.has(to)) perZoneDropoffs.set(to, []);
        perZoneDropoffs.get(to)!.push(move);
      }
    }
  }

  // Collect all zones and classify them for ordering
  const allZones = new Set([
    ...perZonePickups.keys(),
    ...perZoneDropoffs.keys(),
    ...perZoneLocal.keys(),
  ]);

  // Helper: resolve friendly area name
  function zoneFriendlyName(zone: string): string {
    for (const v of ctx.vaultList) {
      if (v.area === zone && v.area_name) return v.area_name;
    }
    return zone;
  }

  const zoneStops: ZoneStop[] = [];
  for (const zone of allZones) {
    const pickups = perZonePickups.get(zone) ?? [];
    const dropoffs = perZoneDropoffs.get(zone) ?? [];
    const localMoves = perZoneLocal.get(zone) ?? [];
    const allMovesHere = [...pickups, ...dropoffs, ...localMoves];

    zoneStops.push({
      areaKey: zone,
      areaName: zoneFriendlyName(zone),
      pickups,
      dropoffs,
      localMoves,
      completed:
        allMovesHere.length > 0 && allMovesHere.every((m) => m.completed),
    });
  }

  // Order zones so the route makes sense:
  // 1. Zones with pickups but no dropoffs (pure sources — visit first)
  // 2. Zones with both pickups and dropoffs (swap stops)
  // 3. Zones with dropoffs but no pickups (pure destinations — visit last)
  // 4. Zones with only local moves (can be done anytime)
  // Within each group, sort by action count descending.
  function zoneOrder(zs: ZoneStop): number {
    const hasPickup = zs.pickups.length > 0;
    const hasDropoff = zs.dropoffs.length > 0;
    const hasLocal = zs.localMoves.length > 0;
    if (hasPickup && !hasDropoff) return 0; // pure source
    if (hasPickup && hasDropoff) return 1; // swap
    if (!hasPickup && hasDropoff) return 2; // pure destination
    if (hasLocal) return 3; // local only
    return 4;
  }

  zoneStops.sort((a, b) => {
    const orderDiff = zoneOrder(a) - zoneOrder(b);
    if (orderDiff !== 0) return orderDiff;
    const aCount = a.pickups.length + a.dropoffs.length + a.localMoves.length;
    const bCount = b.pickups.length + b.dropoffs.length + b.localMoves.length;
    return bCount - aCount;
  });

  // ── Stats ────────────────────────────────────────────────────────
  // slotsSaved is accumulated during plan generation as the net slots freed
  // (source stacks removed minus new slots consumed at the target). Merging
  // stackable duplicates saves slots; co-locating non-stackable gear does not.

  return {
    moves,
    zoneStops,
    slotsSaved: Math.max(0, slotsSaved),
    itemsToMove: moves.filter((m) => !m.completed).length,
    zonesInvolved: zoneStops.length,
    typeSpecificSuggestions: moves.filter((m) => m.reason === "type_specific")
      .length,
    blockedItems,
  };
}
