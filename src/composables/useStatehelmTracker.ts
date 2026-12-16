import { computed, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { useGameDataStore } from "../stores/gameDataStore";
import { useGameStateStore } from "../stores/gameStateStore";
import { useSettingsStore } from "../stores/settingsStore";
import { tierIndex } from "./useFavorTiers";
import { hasStorage } from "./useNpcServices";
import type { NpcInfo } from "../types/gameData/npcs";
import type { SkillInfo } from "../types/gameData/skills";
import type {
  CharacterSnapshotSummary,
  SnapshotNpcFavor,
} from "../types/database";

export interface GiftLogEntry {
  npc_key: string;
  npc_name: string;
  gifted_at: string;
  favor_delta: number;
}

export interface StatehelmNpcStatus {
  npc: NpcInfo;
  /** Weekly gift count from the game (its cap note when the NPC is capped). */
  giftsThisWeek: number;
  maxGifts: number;
  giftLog: GiftLogEntry[];
  favorTier: string | null;
  /** False when the CDN lists no gift data for the NPC — no item tastes
   *  (`preferences`) and no gift tiers (`gift_favor_tiers`). Without them there
   *  is no "appropriate gift", so gifting cannot move their reputation and the
   *  weekly count is noise: Gossamyr the Great's accepted gift emitted no
   *  `ProcessDeltaFavor` line at all (his reputation only moves via his card
   *  reading), and the ingest drops his rows for the same reason. Verified
   *  2026-10-16: every NPC with preference-scaled (real) gift deltas — Selaxi
   *  5.90, Corinth 58.97, Merriana 797.92 — has non-empty gift data.
   *
   *  Mirror of `game_data::npcs::has_gift_tastes`; the two must change together. */
  giftTracking: boolean;
}

/** A prioritized gift target: an NPC surfaced because it trains one of the
 *  player's top (or equipped) skills, annotated with the skill that put it on
 *  the list. */
export interface StatehelmGiftTarget extends StatehelmNpcStatus {
  /** Display name of the skill that drove this NPC onto the list */
  drivingSkill: string;
  /** True when surfaced because the skill is currently equipped (combat only) */
  equipped: boolean;
}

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

/** UTC offset of America/New_York at `instant`, in minutes (`-240` EDT,
 *  `-300` EST), read from the platform's own tz database via `Intl` so the
 *  DST rules are never re-implemented here. */
export function easternOffsetMinutes(instant: Date): number {
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone: "America/New_York",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  }).formatToParts(instant);
  const wall: Record<string, string> = {};
  for (const { type, value } of parts) wall[type] = value;
  // `hour12: false` can render midnight as "24".
  const asUtc = Date.UTC(
    Number(wall.year),
    Number(wall.month) - 1,
    Number(wall.day),
    Number(wall.hour) % 24,
    Number(wall.minute),
    Number(wall.second),
  );
  return Math.round((asUtc - instant.getTime()) / 60000);
}

/** Monday 00:00 America/New_York of the current week, as a real instant.
 *
 *  The game's gift-cap note says "The week resets on Monday EDT.", so the
 *  boundary is Eastern time — 04:00/05:00 UTC on Monday, not Monday 00:00 UTC
 *  (a UTC boundary misattributes every gift given around the reset). Must stay
 *  identical to Rust's `game_state::current_week_start_utc`. */
function getCurrentWeekStart(): Date {
  const now = new Date();
  const offsetNow = easternOffsetMinutes(now);
  const easternNow = new Date(now.getTime() + offsetNow * 60000);
  const utcDay = easternNow.getUTCDay(); // 0=Sun, 1=Mon, ...
  const daysSinceMonday = utcDay === 0 ? 6 : utcDay - 1;
  const mondayWall = Date.UTC(
    easternNow.getUTCFullYear(),
    easternNow.getUTCMonth(),
    easternNow.getUTCDate() - daysSinceMonday,
    0,
    0,
    0,
    0,
  );
  // The week can straddle a DST switch, so re-resolve the offset at the Monday
  // itself before turning the wall clock into an instant.
  const offsetMonday = easternOffsetMinutes(
    new Date(mondayWall - offsetNow * 60000),
  );
  return new Date(mondayWall - offsetMonday * 60000);
}

/** A shared clock tick, refreshed once a minute.
 *
 *  `getCurrentWeekStart()` reads the wall clock and nothing reactive, so a plain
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
  return getCurrentWeekStart();
});

/** Monday 00:00 America/New_York of the *following* week — the actual reset
 *  instant. `weekStart + 168 h` is an hour off in the two DST-transition weeks
 *  (the week there is 167 h / 169 h), so every countdown reads this. */
const nextWeekStart = computed(() => {
  const w = weekStart.value;
  const wall = Date.UTC(
    w.getUTCFullYear(),
    w.getUTCMonth(),
    w.getUTCDate() + 7,
    0,
    0,
    0,
    0,
  );
  const offsetMonday = easternOffsetMinutes(
    new Date(wall - easternOffsetMinutes(w) * 60000),
  );
  return new Date(wall - offsetMonday * 60000);
});

/** The week boundary in the gift log's storage format
 *  (`YYYY-MM-DD HH:MM:SS`, UTC). String comparisons must use this: an ISO cutoff
 *  reads `…T04:00:00.000Z`, whose index 10 is 'T' (0x54) against a row's ' '
 *  (0x20), so it sorts *after* every same-date row — the old
 *  `row >= cutoff` test was false for Monday-dated rows and dropped them. */
const weekStartDb = computed(() => {
  const d = weekStart.value;
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getUTCFullYear()}-${p(d.getUTCMonth() + 1)}-${p(d.getUTCDate())} ${p(d.getUTCHours())}:${p(d.getUTCMinutes())}:${p(d.getUTCSeconds())}`;
});

/** Normalize any stored timestamp to the gift log's `YYYY-MM-DD HH:MM:SS` UTC
 *  shape so plain string comparisons stay chronological: snapshot stamps arrive
 *  as ISO (`…T…Z`, with or without millis), gift rows as DB stamps. Both cut
 *  to the same 19 chars, so `T` vs ` ` can never misorder a same-day row. */
function toDbStamp(s: string): string {
  return s.replace("T", " ").slice(0, 19);
}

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
  const exportBaseline = ref<{
    anchorDb: string;
    counts: Record<string, number>;
  } | null>(null);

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
        const area = (npc.area_name ?? "").toLowerCase();
        return area === "areastatehelm" || area === "areastatehelmcaves";
      })
      .sort((a, b) => a.name.localeCompare(b.name));
  });

  const giftsThisWeek = computed(() => {
    const cutoff = weekStartDb.value;
    const counts: Record<string, GiftLogEntry[]> = {};
    for (const entry of giftLog.value) {
      // Normalized via toDbStamp: rows written by older builds carry ISO stamps,
      // and 'T' > ' ' would count a same-date row earlier in the day as in-week.
      if (toDbStamp(entry.gifted_at) >= cutoff) {
        if (!counts[entry.npc_key]) counts[entry.npc_key] = [];
        counts[entry.npc_key].push(entry);
      }
    }
    return counts;
  });

  /** Per-NPC weekly gift totals: the export baseline (authoritative for every
   *  gift given up to the export) plus live gift-log rows detected after it.
   *  The baseline applies only while its snapshot is in the current week — an
   *  older snapshot's counts belong to a previous cap window, so all live rows
   *  count. Pips, widget priority, and summary totals all read this; the
   *  drill-down `giftLog` keeps the live rows only (no fabricated rows). */
  const mergedGiftsThisWeek = computed<Record<string, number>>(() => {
    const cutoff = weekStartDb.value;
    const baseline = exportBaseline.value;
    // Reactive against the Monday reset: an app left open across it drops a
    // now-stale baseline without waiting for the next gift-log load.
    const anchor =
      baseline && baseline.anchorDb >= cutoff ? baseline.anchorDb : null;
    const base = anchor !== null && baseline ? baseline.counts : {};
    const live = giftsThisWeek.value;
    const out: Record<string, number> = {};
    for (const key of new Set([...Object.keys(live), ...Object.keys(base)])) {
      const rows = live[key] ?? [];
      // Rows at or before the export are already inside its counts; only later
      // live gifts append. Without an in-week baseline every live row counts.
      const postExport =
        anchor === null
          ? rows.length
          : rows.filter((e) => toDbStamp(e.gifted_at) > anchor).length;
      out[key] = (base[key] ?? 0) + postExport;
    }
    return out;
  });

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
        giftTracking:
          npc.preferences.length > 0 || npc.gift_favor_tiers.length > 0,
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
  const npcIsCombatByKey = computed(() => {
    const meta = skillMetaByInternal.value;
    const m = new Map<string, boolean>();
    for (const st of npcStatuses.value) {
      m.set(
        st.npc.key,
        st.npc.trains_skills.some((int) => meta.get(int)?.combat === true),
      );
    }
    return m;
  });

  /** internal skill name → statuses of NPCs that train it */
  const statusesBySkillInternal = computed(() => {
    const m = new Map<string, StatehelmNpcStatus[]>();
    for (const st of npcStatuses.value) {
      for (const int of st.npc.trains_skills) {
        if (!m.has(int)) m.set(int, []);
        m.get(int)!.push(st);
      }
    }
    return m;
  });

  /** Player's combat skill internal names, highest base level first (level > 0). */
  const rankedCombatSkillInternals = computed(() => rankPlayerSkills(true));
  /** Player's non-combat skill internal names, highest base level first. */
  const rankedNonCombatSkillInternals = computed(() => rankPlayerSkills(false));

  function rankPlayerSkills(wantCombat: boolean): string[] {
    const combatById = skillCombatById.value;
    const internalById = skillInternalById.value;
    return [...gameState.skills]
      .filter(
        (s) =>
          s.base_level > 0 &&
          (combatById.get(s.skill_id) === true) === wantCombat,
      )
      .sort((a, b) => b.base_level - a.base_level)
      .map((s) => internalById.get(s.skill_id))
      .filter((x): x is string => !!x);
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
    const tier = status.favorTier;
    if (tier === "SoulMates") return true;
    if (tier === "LikeFamily" && !hasStorage(status.npc)) return true;
    return false;
  }

  /** Pick the representative NPC for a skill: the one whose category matches and
   *  that has the highest current favor standing, skipping NPCs that are maxed
   *  (5/5 this week), excluded by favor standing, or have no gift data at all
   *  (gifting buys nothing there). Returns null when none remain. */
  function representativeFor(
    internal: string,
    wantCombat: boolean,
  ): StatehelmNpcStatus | null {
    const candidates = (
      statusesBySkillInternal.value.get(internal) ?? []
    ).filter((st) => {
      if ((npcIsCombatByKey.value.get(st.npc.key) ?? false) !== wantCombat)
        return false;
      if (!st.giftTracking) return false;
      if (st.giftsThisWeek >= st.maxGifts) return false;
      if (isExcludedByFavor(st)) return false;
      return true;
    });
    if (candidates.length === 0) return null;
    candidates.sort((a, b) => {
      const fa = tierIndex(a.favorTier ?? "Neutral");
      const fb = tierIndex(b.favorTier ?? "Neutral");
      if (fa !== fb) return fa - fb; // lower index = higher favor
      return a.npc.name.localeCompare(b.npc.name);
    });
    return candidates[0];
  }

  function displaySkill(internal: string): string {
    return skillDisplayByInternal.value.get(internal) ?? internal;
  }

  /** Combat gift targets: the NPCs for the 2 equipped combat skills plus the
   *  player's top combat skills, up to `4 + equipped` slots. Equipped skills are
   *  prioritized (and keep their ✦ marker even when also top-ranked). Maxed NPCs
   *  are skipped, so when any NPC — equipped included — has all 5 gifts donated it
   *  falls off and the next-highest combat skill backfills the slot. */
  const combatGiftTargets = computed<StatehelmGiftTarget[]>(() => {
    // Dedupe equipped (both slots could, in theory, hold the same skill).
    const equipped = [...new Set(equippedSkillInternals.value)];
    const equippedSet = new Set(equipped);
    const cap = TOP_COMBAT_SKILLS + equipped.length;

    // Priority order of skills: equipped first, then ranked by base level.
    // Dedupe by skill so an equipped skill that's also top-ranked is processed
    // once (keeping its equipped marker).
    const orderedSkills: string[] = [];
    const skillSeen = new Set<string>();
    for (const internal of [...equipped, ...rankedCombatSkillInternals.value]) {
      if (skillSeen.has(internal)) continue;
      skillSeen.add(internal);
      orderedSkills.push(internal);
    }

    const out: StatehelmGiftTarget[] = [];
    const npcSeen = new Set<string>();
    for (const internal of orderedSkills) {
      if (out.length >= cap) break;
      const rep = representativeFor(internal, true);
      if (rep && !npcSeen.has(rep.npc.key)) {
        npcSeen.add(rep.npc.key);
        out.push({
          ...rep,
          drivingSkill: displaySkill(internal),
          equipped: equippedSet.has(internal),
        });
      }
    }

    return out;
  });

  /** Non-combat gift targets: the top 2 non-combat-skill NPCs (maxed skipped). */
  const nonCombatGiftTargets = computed<StatehelmGiftTarget[]>(() => {
    const out: StatehelmGiftTarget[] = [];
    const seen = new Set<string>();

    for (const internal of rankedNonCombatSkillInternals.value) {
      if (out.length >= TOP_NONCOMBAT_SKILLS) break;
      const rep = representativeFor(internal, false);
      if (rep && !seen.has(rep.npc.key)) {
        seen.add(rep.npc.key);
        out.push({
          ...rep,
          drivingSkill: displaySkill(internal),
          equipped: false,
        });
      }
    }

    return out;
  });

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
    giftTrackingStatuses.value
      .filter((s) => s.giftsThisWeek > 0)
      .sort(
        (a, b) =>
          b.giftsThisWeek - a.giftsThisWeek ||
          a.npc.name.localeCompare(b.npc.name),
      )
      .map((s) => ({
        name: s.npc.name,
        gifts: s.giftsThisWeek,
        max: s.maxGifts,
      })),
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
          const counts: Record<string, number> = {};
          for (const row of favorRows) {
            const n = row.gifts_this_week ?? 0;
            if (n > 0) counts[row.npc_key] = n;
          }
          exportBaseline.value = {
            anchorDb: toDbStamp(latest.snapshot_timestamp),
            counts,
          };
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

  // Watch for real-time gift events via the favor activity feed
  watch(
    () => gameState.favorChanges,
    (changes) => {
      if (changes.length === 0) return;
      const latest = changes[0];
      if (latest.detail === "gift") {
        loadGiftLog();
      }
    },
    { deep: true },
  );

  // Also watch the DB-backed favor data — this is always refreshed by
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
