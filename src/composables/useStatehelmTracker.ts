import { computed, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useGameDataStore } from "../stores/gameDataStore";
import { useGameStateStore } from "../stores/gameStateStore";
import { useSettingsStore } from "../stores/settingsStore";
import { hasStorage } from "./useNpcServices";
import type { NpcInfo } from "../types/gameData/npcs";
import type { SkillInfo } from "../types/gameData/skills";
import type {
  CharacterSnapshotSummary,
  SnapshotNpcFavor,
} from "../types/database";
import {
  buildGiftBaseline,
  countGiftRowsThisWeek,
  currentWeekStart,
  followingWeekStart,
  hasGiftTastes,
  isExcludedByFavorTier,
  isStatehelmGiftArea,
  mergeWeeklyGiftCounts,
  npcCombatByKey,
  rankSkillInternals,
  selectGiftTargets,
  statusesBySkillInternal,
  summarizeGiftedThisWeek,
  weekStartDbStamp,
  type GiftBaseline,
  type GiftLogEntry,
  type StatehelmGiftTarget,
  type StatehelmNpcStatus,
} from "./statehelmTrackerLogic";

export const MAX_GIFTS_PER_WEEK = 5;

/** How many of the player's top combat / non-combat skills to surface */
const TOP_COMBAT_SKILLS = 4;
const TOP_NONCOMBAT_SKILLS = 2;

// Module-level cache of CDN skill metadata — shared across every composable
// instance (StatehelmView + the dashboard widget both call useStatehelmTracker).
const cachedSkills = ref<SkillInfo[]>([]);
const skillMetaError = ref("");
let skillsLoadPromise: Promise<void> | null = null;

async function ensureSkillMeta() {
  if (cachedSkills.value.length > 0) return;
  if (!skillsLoadPromise) {
    skillsLoadPromise = invoke<SkillInfo[]>("get_all_skills")
      .then((skills) => {
        cachedSkills.value = skills;
        skillMetaError.value = "";
      })
      .catch((e) => {
        console.error("Failed to load skill metadata:", e);
        skillMetaError.value = `Failed to load skill metadata: ${
          e instanceof Error ? e.message : String(e)
        }`;
        skillsLoadPromise = null;
      });
  }
  return skillsLoadPromise;
}

/** A shared clock tick, refreshed once a minute.
 *
 *  `currentWeekStart()` reads the wall clock and nothing reactive, so a plain
 *  `computed` around it is evaluated once and never invalidated — and the
 *  Statehelm view is keep-alive'd, so an app left open across the Monday reset
 *  kept *last* week's cutoff: `giftsThisWeek` counted the previous week's rows
 *  and `removeGift` handed `remove_last_gift` a stale boundary while the backend
 *  compared against a freshly computed one. Every boundary below derives from
 *  this tick, so they all roll at the reset.
 *
 *  Module-scope (with a `globalThis` guard) so the view and the dashboard widget
 *  share a single interval and HMR edits cannot stack more of them. */
const weekClock = ref(Date.now());
const weekClockGlobal = globalThis as typeof globalThis & {
  __gloggerWeekClockTick?: number;
};
if (!weekClockGlobal.__gloggerWeekClockTick) {
  weekClockGlobal.__gloggerWeekClockTick = window.setInterval(() => {
    weekClock.value = Date.now();
  }, 60_000);
}

/** Monday 00:00 America/New_York of the current week, as a real instant. */
const weekStart = computed(() => {
  void weekClock.value; // reactive dependency: recompute each tick
  return currentWeekStart(new Date());
});

/** Monday 00:00 America/New_York of the *following* week — the actual reset
 *  instant. `weekStart + 168 h` is an hour off in the two DST-transition weeks
 *  (the week there is 167 h / 169 h), so every countdown reads this. */
const nextWeekStart = computed(() => followingWeekStart(weekStart.value));

/** The week boundary in the gift log's storage format
 *  (`YYYY-MM-DD HH:MM:SS`, UTC). String comparisons must use this: an ISO cutoff
 *  reads `…T04:00:00.000Z`, whose index 10 is 'T' (0x54) against a row's ' '
 *  (0x20), so it sorts *after* every same-date row — the old
 *  `row >= cutoff` test was false for Monday-dated rows and dropped them. */
const weekStartDb = computed(() => weekStartDbStamp(weekStart.value));

export function useStatehelmTracker() {
  const gameData = useGameDataStore();
  const gameState = useGameStateStore();
  const settings = useSettingsStore();

  const giftLog = ref<GiftLogEntry[]>([]);
  const loading = ref(false);
  /** Authoritative export anchor for weekly gift counts: the latest character
   *  snapshot's per-NPC `gifts_this_week` plus the snapshot's own timestamp.
   *  Gifts given while glogger was closed never reach `game_state_gift_log`
   *  (the chat path is dead then), so the export is the only source for them.
   *  Refreshed with every gift-log load; `null` while no snapshot exists. */
  const exportBaseline = ref<GiftBaseline | null>(null);

  const statehelmNpcs = computed<NpcInfo[]>(() => {
    const allNpcs = Object.values(gameData.npcsByKey);
    return allNpcs
      .filter((npc) => {
        // The weekly 5-gift cap is a Statehelm-region rule — the game's own note
        // reads "Statehelm townsfolk are more sophisticated than villagers
        // elsewhere… it would be uncouth to receive too many gifts per week" —
        // and it applies in the Statehelm Sewers too (Hamilton, Smoke Tail and
        // Fuzzlebun, all `AreaStatehelmCaves`, show the cap note). The region is
        // the whole rule; no CDN field marks the cap.
        //
        // `preferences` is a *favourites* list, not a giftability flag, so it must
        // not gate this filter. Verified in game 2026-10-16: Gossamyr the Great
        // (storage, `AreaStatehelm`, **no** `Preferences` in the CDN) offers Give
        // Gift and printed the cap note ("… will accept up to <b>5</b> gifts per
        // calendar week and has received <b>0</b> so far this week") — and his
        // accepted gift emitted **no** `ProcessDeltaFavor` line at all, so the
        // count came from that note. Gating on `Preferences` dropped Statehelm's
        // own storage NPCs (Gossamyr, Captain Gregory, Slim Ostren — all without
        // `Preferences`) from the tracker.
        //
        // Twin of `game_data::npcs::GIFT_CAPPED_AREAS` (`src-tauri/src/game_data/
        // npcs.rs`), which keeps these NPCs' *scripted* payouts out of the gift
        // log so their count is the note's; a newly capped region goes in both.
        return isStatehelmGiftArea(npc.area_name);
      })
      .sort((a, b) => a.name.localeCompare(b.name));
  });

  const giftsThisWeek = computed(() =>
    countGiftRowsThisWeek(giftLog.value, weekStartDb.value),
  );

  /** Per-NPC weekly gift totals: the export baseline (authoritative for every
   *  gift given up to the export) plus live gift-log rows detected after it.
   *  The baseline applies only while its snapshot is in the current week — an
   *  older snapshot's counts belong to a previous cap window, so all live rows
   *  count. Pips, widget priority, and summary totals all read this; the
   *  drill-down `giftLog` keeps the live rows only (no fabricated rows). */
  const mergedGiftsThisWeek = computed<Record<string, number>>(() =>
    mergeWeeklyGiftCounts(
      giftsThisWeek.value,
      exportBaseline.value,
      weekStartDb.value,
    ),
  );

  const npcStatuses = computed<StatehelmNpcStatus[]>(() => {
    return statehelmNpcs.value.map((npc) => {
      const gifts = giftsThisWeek.value[npc.key] ?? [];
      const favorData = gameState.favorByNpc[npc.key];
      return {
        npc,
        // Merged total: the export anchor plus post-export live gifts. The
        // drill-down list stays the live rows — the export is the anchor, not
        // a source of fabricated `game_state_gift_log` rows.
        giftsThisWeek: mergedGiftsThisWeek.value[npc.key] ?? 0,
        maxGifts: MAX_GIFTS_PER_WEEK,
        giftLog: gifts,
        favorTier: favorData?.favor_tier ?? null,
        giftTracking: hasGiftTastes(npc),
      };
    });
  });

  // ── Skill-driven gift prioritization ──────────────────────────────────
  // The dashboard widget surfaces the NPCs that train the player's top combat
  // skills (+ the 2 currently equipped) and top non-combat skills, until each
  // NPC's 5 weekly gifts are donated — at which point it falls off and the next
  // highest skill of that category takes its place.

  /** internal skill name → { id, combat } */
  const skillMetaByInternal = computed(() => {
    const m = new Map<string, { id: number; combat: boolean }>();
    for (const s of cachedSkills.value) {
      m.set(s.internal_name, { id: s.id, combat: s.combat === true });
    }
    return m;
  });

  /** skill id → combat flag */
  const skillCombatById = computed(() => {
    const m = new Map<number, boolean>();
    for (const s of cachedSkills.value) m.set(s.id, s.combat === true);
    return m;
  });

  /** skill id → internal name */
  const skillInternalById = computed(() => {
    const m = new Map<number, string>();
    for (const s of cachedSkills.value) m.set(s.id, s.internal_name);
    return m;
  });

  /** internal skill name → display name */
  const skillDisplayByInternal = computed(() => {
    const m = new Map<string, string>();
    for (const s of cachedSkills.value) m.set(s.internal_name, s.name);
    return m;
  });

  /** NPC key → true when the NPC trains at least one combat skill ("combat wins
   *  ties": a mixed NPC is treated as combat-only for categorization). */
  const npcIsCombatByKey = computed(() =>
    npcCombatByKey(npcStatuses.value, skillMetaByInternal.value),
  );

  /** internal skill name → statuses of NPCs that train it */
  const statusesBySkillInternalMap = computed(() =>
    statusesBySkillInternal(npcStatuses.value),
  );

  /** Player's combat skill internal names, highest base level first (level > 0). */
  const rankedCombatSkillInternals = computed(() => rankPlayerSkills(true));
  /** Player's non-combat skill internal names, highest base level first. */
  const rankedNonCombatSkillInternals = computed(() => rankPlayerSkills(false));

  function rankPlayerSkills(wantCombat: boolean): string[] {
    return rankSkillInternals(gameState.skills, wantCombat, {
      combatById: skillCombatById.value,
      internalById: skillInternalById.value,
    });
  }

  /** Currently equipped combat skills as internal names. */
  const equippedSkillInternals = computed(() => {
    const a = gameState.activeSkills;
    if (!a) return [];
    const internalById = skillInternalById.value;
    return [a.skill1_id, a.skill2_id]
      .map((id) => internalById.get(id))
      .filter((x): x is string => !!x);
  });

  /** An NPC drops off the widget regardless of remaining gifts when its favor
   *  standing makes further gifting pointless:
   *   - SoulMates (the top tier): always excluded.
   *   - LikeFamily: excluded unless the NPC offers storage (storage capacity keeps
   *     scaling with favor past LikeFamily, so those stay worth gifting). */
  function isExcludedByFavor(status: StatehelmNpcStatus): boolean {
    return isExcludedByFavorTier(status.favorTier, hasStorage(status.npc));
  }

  /** Combat gift targets: the NPCs for the 2 equipped combat skills plus the
   *  player's top combat skills, up to `4 + equipped` slots. Equipped skills are
   *  prioritized (and keep their ✦ marker even when also top-ranked). Maxed NPCs
   *  are skipped, so when any NPC — equipped included — has all 5 gifts donated it
   *  falls off and the next-highest combat skill backfills the slot. */
  const combatGiftTargets = computed<StatehelmGiftTarget[]>(() => {
    const equipped = [...new Set(equippedSkillInternals.value)];
    return selectGiftTargets({
      equipped,
      ranked: rankedCombatSkillInternals.value,
      cap: TOP_COMBAT_SKILLS + equipped.length,
      wantCombat: true,
      statusesBySkill: statusesBySkillInternalMap.value,
      npcIsCombat: npcIsCombatByKey.value,
      isExcluded: isExcludedByFavor,
      displaySkillByInternal: skillDisplayByInternal.value,
    });
  });

  /** Non-combat gift targets: the top 2 non-combat-skill NPCs (maxed skipped). */
  const nonCombatGiftTargets = computed<StatehelmGiftTarget[]>(() =>
    selectGiftTargets({
      equipped: [],
      ranked: rankedNonCombatSkillInternals.value,
      cap: TOP_NONCOMBAT_SKILLS,
      wantCombat: false,
      statusesBySkill: statusesBySkillInternalMap.value,
      npcIsCombat: npcIsCombatByKey.value,
      isExcluded: isExcludedByFavor,
      displaySkillByInternal: skillDisplayByInternal.value,
    }),
  );

  // The tab's totals count only NPCs whose gifts do something: an NPC with no
  // gift data in the CDN (Gossamyr the Great, Captain Gregory, Slim Ostren,
  // Fenna — 28 of the 68 Statehelm NPCs) can't move its reputation with gifts,
  // so including it in the denominator would ask the player to spend gifts that
  // earn nothing. Their cards still render; only their gift tracking is gone.
  const giftTrackingStatuses = computed(() =>
    npcStatuses.value.filter((s) => s.giftTracking),
  );

  /** How many NPCs the denominator counts (`totalGiftsMax / MAX_GIFTS_PER_WEEK`),
   *  for the label that explains the number. */
  const trackedNpcCount = computed(() => giftTrackingStatuses.value.length);

  /** The NPCs that actually received gifts this week, most first — the source of
   *  `totalGiftsGiven`, which otherwise looks detached from the skill-driven
   *  "next targets" list: a maxed NPC (5/5) drops off that list entirely while
   *  still counting here, so the header can read `7 / 200` above rows that are all
   *  `0 / 5`. Tasteless NPCs go with their rows (see `giftTracking`). */
  const giftedThisWeek = computed(() =>
    summarizeGiftedThisWeek(giftTrackingStatuses.value),
  );

  const totalGiftsGiven = computed(() =>
    giftTrackingStatuses.value.reduce((sum, s) => sum + s.giftsThisWeek, 0),
  );

  const totalGiftsMax = computed(
    () => giftTrackingStatuses.value.length * MAX_GIFTS_PER_WEEK,
  );

  async function loadGiftLog() {
    const characterName = settings.settings.activeCharacterName;
    const serverName = settings.settings.activeServerName;
    if (!characterName || !serverName) return;

    loading.value = true;
    try {
      giftLog.value = await invoke<GiftLogEntry[]>("get_gift_log", {
        characterName,
        serverName,
      });
      // Anchor to the latest character export: gifts given while glogger was
      // closed never reach the gift log, so the snapshot's `gifts_this_week`
      // is authoritative for everything up to the export. Best-effort — a
      // snapshot failure still leaves the live rows rendering.
      try {
        const snapshots = await invoke<CharacterSnapshotSummary[]>(
          "get_character_snapshots",
          {
            characterName,
            serverName,
          },
        );
        const latest = snapshots[0];
        if (latest) {
          const favorRows = await invoke<SnapshotNpcFavor[]>(
            "get_snapshot_npc_favor",
            {
              snapshotId: latest.id,
            },
          );
          exportBaseline.value = buildGiftBaseline(
            latest.snapshot_timestamp,
            favorRows,
          );
        } else {
          exportBaseline.value = null;
        }
      } catch (e) {
        console.error("Failed to load snapshot gift baseline:", e);
        exportBaseline.value = null;
      }
    } catch (e) {
      console.error("Failed to load gift log:", e);
    } finally {
      loading.value = false;
    }
  }

  async function addGift(npcKey: string, npcName: string) {
    const characterName = settings.settings.activeCharacterName;
    const serverName = settings.settings.activeServerName;
    if (!characterName || !serverName) return;

    await invoke("add_manual_gift", {
      characterName,
      serverName,
      npcKey,
      npcName,
    });
    await loadGiftLog();
  }

  async function removeGift(npcKey: string) {
    const characterName = settings.settings.activeCharacterName;
    const serverName = settings.settings.activeServerName;
    if (!characterName || !serverName) return;

    await invoke("remove_last_gift", {
      characterName,
      serverName,
      npcKey,
      weekStart: weekStartDb.value,
    });
    await loadGiftLog();
  }

  // Watch the DB-backed favor data — this is always refreshed by
  // game-state-updated events regardless of which page is active, so
  // the gift log stays current even when the statehelm page isn't open.
  watch(
    () => gameState.favor,
    () => loadGiftLog(),
    { deep: true },
  );

  return {
    statehelmNpcs,
    npcStatuses,
    combatGiftTargets,
    nonCombatGiftTargets,
    totalGiftsGiven,
    totalGiftsMax,
    trackedNpcCount,
    giftedThisWeek,
    loading,
    loadGiftLog,
    loadSkillMeta: ensureSkillMeta,
    skillMetaError,
    addGift,
    removeGift,
    nextWeekStart,
  };
}
