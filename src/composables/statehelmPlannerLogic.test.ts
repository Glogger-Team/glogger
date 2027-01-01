/**
 * Regression pins for the Statehelm gift planner core.
 * Run: `node --test src/composables/statehelmPlannerLogic.test.ts`
 * (no runner dependency — Node ≥24 strips types natively).
 *
 * @types/node is deliberately not a dependency (the frontend never uses
 * node APIs beyond this runner), so the two node imports below are
 * @ts-ignored: runtime resolution is proven by the passing run.
 */
// @ts-ignore: no @types/node on purpose (see header)
import { describe, it } from "node:test";
// @ts-ignore: no @types/node on purpose (see header)
import assert from "node:assert/strict";
import { computed, nextTick, ref, watch } from "vue";
import {
  assignGifts,
  buildPickupStops,
  buildTurnInStop,
  claimedNpcKeys,
  giftRecipientNames,
  groupAssignmentsByVault,
  remainingGiftsByNpc,
  selectNeedingGiftStatuses,
} from "./statehelmPlannerLogic.ts";

function match(
  vault: string,
  item: string,
  npc: string,
  desire = "Love",
  pref = 10,
  rarity: string | null = "Common",
) {
  return {
    vault_key: vault,
    item_name: item,
    npc_key: npc,
    desire,
    pref,
    rarity,
  };
}

describe("P2-2: same-area vaults each surface a pickup stop", () => {
  it("emits one stop per vault group even when areas coincide", () => {
    const stops = buildPickupStops([
      { vaultArea: "AreaStatehelm", vaultLabel: "Gossamyr", items: ["Garlic"] },
      {
        vaultArea: "AreaStatehelm",
        vaultLabel: "Captain Gregory",
        items: ["Red Rose"],
      },
    ]);
    assert.equal(stops.length, 2);
    assert.ok(stops[0].details.includes("Gossamyr"));
    assert.ok(stops[1].details.includes("Captain Gregory"));
  });

  it("still skips vaults with no routable area", () => {
    const stops = buildPickupStops([
      { vaultArea: null, vaultLabel: "Unknown Vault", items: ["Garlic"] },
      {
        vaultArea: "AreaSerbule",
        vaultLabel: "Serbule Vault",
        items: ["Apple"],
      },
    ]);
    assert.equal(stops.length, 1);
    assert.equal(stops[0].zone, "AreaSerbule");
  });
});

describe("P2-1: recounts invalidate the plan", () => {
  it("a counts change that caps an NPC drops it from the assignments", () => {
    const matches = [
      match("V1", "Garlic", "NPC_A"),
      match("V1", "Red Rose", "NPC_B"),
    ];
    const excluded = new Set<string>();
    // Both NPCs have gifts remaining — both claimed.
    assert.deepEqual(
      assignGifts(matches, { NPC_A: 1, NPC_B: 1 }, excluded).map(
        (m) => m.npc_key,
      ),
      ["NPC_A", "NPC_B"],
    );
    // NPC_A hits its cap (gift given / manual +) — tables drop it.
    assert.deepEqual(
      assignGifts(matches, { NPC_A: 0, NPC_B: 1 }, excluded).map(
        (m) => m.npc_key,
      ),
      ["NPC_B"],
    );
  });

  it("a watcher on the assignments nulls a rendered route when they change", async () => {
    // Mirrors the composable wiring: `watch(assignments, () => route = null)`.
    const remaining = ref<Record<string, number>>({ NPC_A: 1 });
    const matches = ref([match("V1", "Garlic", "NPC_A")]);
    const assignments = computed(() =>
      assignGifts(matches.value, remaining.value, new Set()),
    );
    const route = ref<string | null>("rendered-route");
    watch(assignments, () => {
      route.value = null;
    });
    assert.equal(assignments.value.length, 1);
    remaining.value = { NPC_A: 0 };
    await nextTick();
    assert.equal(assignments.value.length, 0);
    assert.equal(route.value, null);
  });

  it("keeps separate rarity stacks of the same vault item", () => {
    const matches = [
      match("V1", "Garlic", "NPC_A", "Love", 20, "Common"),
      match("V1", "Garlic", "NPC_A", "Love", 10, "Epic"),
    ];
    const assigned = assignGifts(matches, { NPC_A: 2 }, new Set());
    assert.equal(assigned.length, 2);
    assert.deepEqual(
      assigned.map((m) => m.rarity),
      ["Common", "Epic"],
    );
  });
});

describe("planner selection and route helpers", () => {
  function giftStatus(
    key: string,
    opts: {
      name?: string;
      giftTracking?: boolean;
      giftsThisWeek?: number;
      maxGifts?: number;
    } = {},
  ) {
    return {
      npc: { key, name: opts.name ?? key },
      giftTracking: opts.giftTracking ?? true,
      giftsThisWeek: opts.giftsThisWeek ?? 0,
      maxGifts: opts.maxGifts ?? 5,
    };
  }

  it("filters needing-gift statuses by tracking, weekly cap, and exclusion sets", () => {
    const statuses = [
      giftStatus("NPC_OK"),
      giftStatus("NPC_OFF", { giftTracking: false }),
      giftStatus("NPC_MAX", { giftsThisWeek: 5 }),
      giftStatus("NPC_EXCLUDED"),
      giftStatus("NPC_HIDDEN"),
    ];
    const needing = selectNeedingGiftStatuses(
      statuses,
      new Set(["NPC_EXCLUDED"]),
      new Set(["NPC_HIDDEN"]),
    );
    assert.deepEqual(
      needing.map((s) => s.npc.key),
      ["NPC_OK"],
    );
  });

  it("computes remaining weekly gifts, clamping maxed/over counts at zero", () => {
    assert.deepEqual(
      remainingGiftsByNpc([
        giftStatus("NPC_A", { giftsThisWeek: 2, maxGifts: 5 }),
        giftStatus("NPC_B", { giftsThisWeek: 5, maxGifts: 5 }),
        giftStatus("NPC_C", { giftsThisWeek: 7, maxGifts: 5 }),
      ]),
      { NPC_A: 3, NPC_B: 0, NPC_C: 0 },
    );
  });

  it("groups assignments by vault label and claims NPC keys once in first-seen order", () => {
    const assignments = [
      {
        match: { vault_key: "V2", item_name: "Rose", npc_key: "NPC_B" },
        vaultArea: "AreaStatehelm",
        vaultLabel: "Zed Vault",
      },
      {
        match: { vault_key: "V1", item_name: "Garlic", npc_key: "NPC_A" },
        vaultArea: "AreaStatehelm",
        vaultLabel: "Ann Vault",
      },
      {
        match: { vault_key: "V1", item_name: "Bread", npc_key: "NPC_B" },
        vaultArea: "AreaStatehelm",
        vaultLabel: "Ann Vault",
      },
    ];
    const groups = groupAssignmentsByVault(assignments);
    assert.deepEqual(
      groups.map((g) => ({
        vaultKey: g.vaultKey,
        vaultLabel: g.vaultLabel,
        vaultArea: g.vaultArea,
        items: g.assignments.map((a) => a.match.item_name),
      })),
      [
        {
          vaultKey: "V1",
          vaultLabel: "Ann Vault",
          vaultArea: "AreaStatehelm",
          items: ["Garlic", "Bread"],
        },
        {
          vaultKey: "V2",
          vaultLabel: "Zed Vault",
          vaultArea: "AreaStatehelm",
          items: ["Rose"],
        },
      ],
    );
    assert.deepEqual(claimedNpcKeys(assignments), ["NPC_B", "NPC_A"]);
  });

  it("resolves recipient names with raw-key fallback and builds the turn-in stop", () => {
    const names = giftRecipientNames(
      ["NPC_A", "NPC_MISSING"],
      [giftStatus("NPC_A", { name: "Ann" })],
    );
    assert.equal(names, "Ann, NPC_MISSING");
    assert.deepEqual(buildTurnInStop(names), {
      zone: "AreaStatehelm",
      purpose: "turn_in",
      details: "Deliver gifts to Ann, NPC_MISSING",
    });
  });
});
