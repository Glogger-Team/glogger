/**
 * Pure, dependency-free core of the Statehelm gift tracker.
 *
 * No Vue, Pinia, or Tauri imports — runnable under plain `node --test`
 * (see `statehelmTrackerLogic.test.ts`). The composable
 * (`useStatehelmTracker.ts`) wires these to stores, the clock, and IPC.
 */
import type { NpcInfo } from "../types/gameData/npcs";
import { tierIndex } from "./useFavorTiers.ts";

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
   *  weekly count is noise. */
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

export interface GiftBaseline {
  anchorDb: string;
  counts: Record<string, number>;
}

/** Statehelm region filter for the weekly 5-gift cap (main city + sewers). */
export function isStatehelmGiftArea(
  areaName: string | null | undefined,
): boolean {
  const area = (areaName ?? "").toLowerCase();
  return area === "areastatehelm" || area === "areastatehelmcaves";
}

/** True when the CDN gives the NPC at least one gift taste or gift tier. */
export function hasGiftTastes(npc: {
  preferences: readonly unknown[];
  gift_favor_tiers: readonly unknown[];
}): boolean {
  return npc.preferences.length > 0 || npc.gift_favor_tiers.length > 0;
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

/** Monday 00:00 America/New_York of the week containing `now`, as a real instant.
 *
 *  The game's gift-cap note says "The week resets on Monday EDT.", so the
 *  boundary is Eastern time — 04:00/05:00 UTC on Monday, not Monday 00:00 UTC
 *  (a UTC boundary misattributes every gift given around the reset). */
export function currentWeekStart(now: Date): Date {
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

/** Monday 00:00 America/New_York of the *following* week — the actual reset
 *  instant. `weekStart + 168 h` is an hour off in the two DST-transition weeks
 *  (the week there is 167 h / 169 h), so every countdown reads this. */
export function followingWeekStart(weekStart: Date): Date {
  const wall = Date.UTC(
    weekStart.getUTCFullYear(),
    weekStart.getUTCMonth(),
    weekStart.getUTCDate() + 7,
    0,
    0,
    0,
    0,
  );
  const offsetMonday = easternOffsetMinutes(
    new Date(wall - easternOffsetMinutes(weekStart) * 60000),
  );
  return new Date(wall - offsetMonday * 60000);
}

/** The week boundary in the gift log's storage format
 *  (`YYYY-MM-DD HH:MM:SS`, UTC). */
export function weekStartDbStamp(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getUTCFullYear()}-${p(d.getUTCMonth() + 1)}-${p(d.getUTCDate())} ${p(d.getUTCHours())}:${p(d.getUTCMinutes())}:${p(d.getUTCSeconds())}`;
}

/** Normalize any stored timestamp to the gift log's `YYYY-MM-DD HH:MM:SS` UTC
 *  shape so plain string comparisons stay chronological: snapshot stamps arrive
 *  as ISO (`…T…Z`, with or without millis), gift rows as DB stamps. Both cut
 *  to the same 19 chars, so `T` vs ` ` can never misorder a same-day row. */
export function toDbStamp(s: string): string {
  return s.replace("T", " ").slice(0, 19);
}

/** Group live gift-log rows at/after the week cutoff by NPC key. */
export function countGiftRowsThisWeek(
  giftLog: readonly GiftLogEntry[],
  cutoffDb: string,
): Record<string, GiftLogEntry[]> {
  const counts: Record<string, GiftLogEntry[]> = {};
  for (const entry of giftLog) {
    // Normalized via toDbStamp: rows written by older builds carry ISO stamps,
    // and 'T' > ' ' would count a same-date row earlier in the day as in-week.
    if (toDbStamp(entry.gifted_at) >= cutoffDb) {
      if (!counts[entry.npc_key]) counts[entry.npc_key] = [];
      counts[entry.npc_key].push(entry);
    }
  }
  return counts;
}

/** Per-NPC weekly totals: the export baseline (authoritative for every gift
 *  given up to the export) plus live gift-log rows detected after it. The
 *  baseline applies only while its snapshot is in the current week — an older
 *  snapshot's counts belong to a previous cap window, so all live rows count. */
export function mergeWeeklyGiftCounts(
  liveRowsByNpc: Readonly<Record<string, readonly GiftLogEntry[]>>,
  baseline: GiftBaseline | null,
  cutoffDb: string,
): Record<string, number> {
  // Reactive against the Monday reset: an app left open across it drops a
  // now-stale baseline without waiting for the next gift-log load.
  const anchor =
    baseline && baseline.anchorDb >= cutoffDb ? baseline.anchorDb : null;
  const base = anchor !== null && baseline ? baseline.counts : {};
  const out: Record<string, number> = {};
  for (const key of new Set([
    ...Object.keys(liveRowsByNpc),
    ...Object.keys(base),
  ])) {
    const rows = liveRowsByNpc[key] ?? [];
    // Rows at or before the export are already inside its counts; only later
    // live gifts append. Without an in-week baseline every live row counts.
    const postExport =
      anchor === null
        ? rows.length
        : rows.filter((e) => toDbStamp(e.gifted_at) > anchor).length;
    out[key] = (base[key] ?? 0) + postExport;
  }
  return out;
}

/** Build the export baseline from a snapshot timestamp and its favor rows. */
export function buildGiftBaseline(
  snapshotTimestamp: string,
  favorRows: readonly { npc_key: string; gifts_this_week?: number | null }[],
): GiftBaseline {
  const counts: Record<string, number> = {};
  for (const row of favorRows) {
    const n = row.gifts_this_week ?? 0;
    if (n > 0) counts[row.npc_key] = n;
  }
  return { anchorDb: toDbStamp(snapshotTimestamp), counts };
}

/** An NPC drops off the widget regardless of remaining gifts when its favor
 *  standing makes further gifting pointless:
 *   - SoulMates (the top tier): always excluded.
 *   - LikeFamily: excluded unless the NPC offers storage (storage capacity keeps
 *     scaling with favor past LikeFamily, so those stay worth gifting). */
export function isExcludedByFavorTier(
  tier: string | null,
  hasStorageService: boolean,
): boolean {
  if (tier === "SoulMates") return true;
  if (tier === "LikeFamily" && !hasStorageService) return true;
  return false;
}

export interface SkillRankingLookups {
  combatById: ReadonlyMap<number, boolean>;
  internalById: ReadonlyMap<number, string>;
}

/** Player skill internal names of one category, highest base level first (level > 0). */
export function rankSkillInternals(
  skills: readonly { skill_id: number; base_level: number }[],
  wantCombat: boolean,
  lookups: SkillRankingLookups,
): string[] {
  return [...skills]
    .filter(
      (s) =>
        s.base_level > 0 &&
        (lookups.combatById.get(s.skill_id) === true) === wantCombat,
    )
    .sort((a, b) => b.base_level - a.base_level)
    .map((s) => lookups.internalById.get(s.skill_id))
    .filter((x): x is string => !!x);
}

/** NPC key → true when the NPC trains at least one combat skill ("combat wins
 *  ties": a mixed NPC is treated as combat-only for categorization). */
export function npcCombatByKey(
  statuses: readonly StatehelmNpcStatus[],
  skillMetaByInternal: ReadonlyMap<string, { combat: boolean }>,
): Map<string, boolean> {
  const m = new Map<string, boolean>();
  for (const st of statuses) {
    m.set(
      st.npc.key,
      st.npc.trains_skills.some(
        (int) => skillMetaByInternal.get(int)?.combat === true,
      ),
    );
  }
  return m;
}

/** internal skill name → statuses of NPCs that train it */
export function statusesBySkillInternal(
  statuses: readonly StatehelmNpcStatus[],
): Map<string, StatehelmNpcStatus[]> {
  const m = new Map<string, StatehelmNpcStatus[]>();
  for (const st of statuses) {
    for (const int of st.npc.trains_skills) {
      if (!m.has(int)) m.set(int, []);
      m.get(int)!.push(st);
    }
  }
  return m;
}

/** Pick the representative NPC for a skill: the one whose category matches and
 *  that has the highest current favor standing, skipping NPCs that are maxed
 *  (5/5 this week), excluded by favor standing, or have no gift data at all
 *  (gifting buys nothing there). Returns null when none remain. */
export function pickRepresentative(
  statusesForSkill: readonly StatehelmNpcStatus[] | undefined,
  wantCombat: boolean,
  npcIsCombat: ReadonlyMap<string, boolean>,
  isExcluded: (status: StatehelmNpcStatus) => boolean,
): StatehelmNpcStatus | null {
  const candidates = (statusesForSkill ?? []).filter((st) => {
    if ((npcIsCombat.get(st.npc.key) ?? false) !== wantCombat) return false;
    if (!st.giftTracking) return false;
    if (st.giftsThisWeek >= st.maxGifts) return false;
    if (isExcluded(st)) return false;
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

export interface GiftTargetSelectionInput {
  equipped: readonly string[];
  ranked: readonly string[];
  cap: number;
  wantCombat: boolean;
  statusesBySkill: ReadonlyMap<string, readonly StatehelmNpcStatus[]>;
  npcIsCombat: ReadonlyMap<string, boolean>;
  isExcluded: (status: StatehelmNpcStatus) => boolean;
  displaySkillByInternal: ReadonlyMap<string, string>;
}

/** Build skill-driven gift targets: equipped skills first, then ranked skills,
 *  deduping skills and NPCs and stopping at the slot cap. */
export function selectGiftTargets(
  input: GiftTargetSelectionInput,
): StatehelmGiftTarget[] {
  // Dedupe equipped (both slots could, in theory, hold the same skill).
  const equipped = [...new Set(input.equipped)];
  const equippedSet = new Set(equipped);

  // Priority order of skills: equipped first, then ranked by base level.
  // Dedupe by skill so an equipped skill that's also top-ranked is processed
  // once (keeping its equipped marker).
  const orderedSkills: string[] = [];
  const skillSeen = new Set<string>();
  for (const internal of [...equipped, ...input.ranked]) {
    if (skillSeen.has(internal)) continue;
    skillSeen.add(internal);
    orderedSkills.push(internal);
  }

  const out: StatehelmGiftTarget[] = [];
  const npcSeen = new Set<string>();
  for (const internal of orderedSkills) {
    if (out.length >= input.cap) break;
    const rep = pickRepresentative(
      input.statusesBySkill.get(internal),
      input.wantCombat,
      input.npcIsCombat,
      input.isExcluded,
    );
    if (rep && !npcSeen.has(rep.npc.key)) {
      npcSeen.add(rep.npc.key);
      out.push({
        ...rep,
        drivingSkill: input.displaySkillByInternal.get(internal) ?? internal,
        equipped: equippedSet.has(internal),
      });
    }
  }
  return out;
}

export interface GiftedThisWeekSummary {
  name: string;
  gifts: number;
  max: number;
}

/** The NPCs that actually received gifts this week, most first. */
export function summarizeGiftedThisWeek(
  statuses: readonly StatehelmNpcStatus[],
): GiftedThisWeekSummary[] {
  return statuses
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
    }));
}
