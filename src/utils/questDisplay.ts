import type {
  QuestInfo,
  QuestReward,
  QuestRequirement,
} from "../types/gameData";

export function getQuestDisplayName(quest: QuestInfo): string {
  return quest.raw?.Name || quest.internal_name || "Unknown Quest";
}

export function getQuestLevel(quest: QuestInfo): number | null {
  return quest.raw?.Level ?? null;
}

export function getQuestArea(quest: QuestInfo): string | null {
  return quest.raw?.DisplayedLocation ?? null;
}

// Every work order has a fixed turn-in board (1 of 9). The NPC comes from the
// Scripted "Deliver to X" objective; the location is parsed from the flavor
// Description ("…to X in/on/at <Location>."). Verified to cover all 1,299 WOs.
export function parseWorkOrderBoard(raw: QuestInfo["raw"]): {
  npc: string | null;
  location: string | null;
} {
  if (!raw) return { npc: null, location: null };
  let npc: string | null = null;
  const scripted = raw.Objectives?.find(
    (o) => o.Type === "Scripted" && /deliver to/i.test(o.Description ?? ""),
  );
  if (scripted?.Description)
    npc = scripted.Description.replace(/^deliver to\s*/i, "").trim() || null;

  let location: string | null = null;
  const m = (raw.Description ?? "").match(
    /\bto (.+?) (?:in|on|at) (.+?)\.(?:\s|$)/,
  );
  if (m) {
    npc = npc ?? m[1].trim();
    location = m[2].replace(/^the /, "").trim();
  }
  return { npc, location };
}

export function getObjectiveTypeDisplay(type: string): string {
  const typeMap: Record<string, string> = {
    Kill: "Kill",
    KillElite: "Kill Elite",
    Collect: "Collect",
    Scripted: "Scripted Event",
    Deliver: "Deliver",
    Harvest: "Harvest",
    Loot: "Loot",
    UseItem: "Use Item",
    UseRecipe: "Use Recipe",
    InteractionFlag: "Interaction",
    BeAttacked: "Be Attacked",
    GuildEventComplete: "Guild Event",
    Have: "Have",
    UseAbility: "Use Ability",
    GiveGift: "Give Gift",
    SayInChat: "Say in Chat",
    Special: "Special",
    UniqueSpecial: "Special",
    Angling: "Angling",
    Bury: "Bury",
    TipPlayer: "Tip Player",
    DruidKill: "Druid Kill",
    DruidScripted: "Druid Scripted",
    CompleteQuest: "Complete Quest",
  };
  return typeMap[type] || type;
}

export function getRewardTypeDisplay(reward: QuestReward): string {
  if (reward.T === "SkillXp" && reward.Skill) {
    return `${reward.Skill}: ${reward.Xp} XP`;
  }
  if (reward.T === "CombatXp") {
    return `Combat XP: ${reward.Xp}`;
  }
  if (reward.T === "Currency" && reward.Currency) {
    return `${reward.Amount} ${reward.Currency}`;
  }
  if (reward.T === "GuildXp") {
    return `Guild XP: ${reward.Xp}`;
  }
  if (reward.T === "GuildCredits") {
    return `${reward.Amount} Guild Credits`;
  }
  return reward.T;
}

export function getRequirementDisplay(req: QuestRequirement): string {
  if (req.T === "QuestCompleted" && req.Quest) {
    return `Quest: ${req.Quest}`;
  }
  if (req.T === "MinFavorLevel" && req.Npc) {
    const npcName = extractNpcDisplayFromFavorPath(req.Npc);
    return `${npcName}: ${req.Level} favor`;
  }
  if (req.T === "MinSkillLevel" && req.Skill) {
    return `${req.Skill} level ${req.MinSkillLevel}`;
  }
  if (req.T === "ActiveCombatSkill" && req.Skill) {
    return `Active skill: ${req.Skill}`;
  }
  return req.T;
}

export function reuseTimeMinutes(quest: QuestInfo): number | null {
  const days = quest.raw?.ReuseTime_Days ?? 0;
  const hours = quest.raw?.ReuseTime_Hours ?? 0;
  const minutes = quest.raw?.ReuseTime_Minutes ?? 0;
  const total = days * 24 * 60 + hours * 60 + minutes;
  return total > 0 ? total : null;
}

export function isRepeatableQuest(quest: QuestInfo): boolean {
  return reuseTimeMinutes(quest) != null;
}

export function formatReuseTime(quest: QuestInfo): string | null {
  const total = reuseTimeMinutes(quest);
  if (total == null) return null;
  const d = Math.floor(total / (24 * 60));
  const h = Math.floor((total % (24 * 60)) / 60);
  const m = total % 60;
  // Preserve existing "N days" display for whole-day cooldowns.
  if (d > 0 && h === 0 && m === 0) return `${d} days`;
  const parts: string[] = [];
  if (d > 0) parts.push(`${d}d`);
  if (h > 0) parts.push(`${h}h`);
  if (m > 0) parts.push(`${m}m`);
  return parts.join(" ");
}

export function parseNaiveUtc(value: string): Date | null {
  const normalized = value.includes("T") ? value : value.replace(" ", "T");
  const hasZone = /(?:Z|[+-]\d{2}:?\d{2})$/i.test(normalized);
  const d = new Date(hasZone ? normalized : normalized + "Z");
  return Number.isNaN(d.getTime()) ? null : d;
}

export function formatQuestTimestamp(value: string): string {
  const d = parseNaiveUtc(value);
  if (!d) return value;
  return d.toLocaleString(undefined, {
    year: "numeric",
    month: "short",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function questCooldownEndsAt(
  quest: QuestInfo,
  lastCompletedAt: string | null | undefined,
): Date | null {
  const mins = reuseTimeMinutes(quest);
  if (mins == null || !lastCompletedAt) return null;
  const completed = parseNaiveUtc(lastCompletedAt);
  if (!completed) return null;
  return new Date(completed.getTime() + mins * 60 * 1000);
}

export type QuestCooldownState =
  | { kind: "no_record" }
  | { kind: "unreadable"; raw: string }
  | { kind: "ready"; lastCompletedAt: string; endsAt: Date | null }
  | { kind: "on_cooldown"; lastCompletedAt: string; endsAt: Date };

export function getQuestCooldownState(
  quest: QuestInfo,
  lastCompletedAt: string | null | undefined,
  now = Date.now(),
): QuestCooldownState {
  if (!lastCompletedAt) return { kind: "no_record" };
  const completed = parseNaiveUtc(lastCompletedAt);
  if (!completed) return { kind: "unreadable", raw: lastCompletedAt };
  const mins = reuseTimeMinutes(quest);
  if (mins == null) {
    return { kind: "ready", lastCompletedAt, endsAt: null };
  }
  const endsAt = new Date(completed.getTime() + mins * 60 * 1000);
  if (endsAt.getTime() > now) {
    return { kind: "on_cooldown", lastCompletedAt, endsAt };
  }
  return { kind: "ready", lastCompletedAt, endsAt };
}

export interface QuestCompletionRowLike {
  quest_id: number;
  quest_internal_name: string | null;
  quest_name: string | null;
  last_completed_at: string;
}

/**
 * Unique display-Name → internal_name map for the CDN quest cache.
 * Duplicate names are omitted rather than guessed (several CDN quests share
 * a display Name, e.g. "Tack Hammers").
 */
export function buildUniqueQuestNameMap(
  quests: readonly QuestInfo[],
): Map<string, string> {
  const counts = new Map<string, number>();
  const first = new Map<string, string>();
  for (const q of quests) {
    const name = q.raw?.Name;
    if (!name || !q.internal_name) continue;
    counts.set(name, (counts.get(name) ?? 0) + 1);
    if (!first.has(name)) first.set(name, q.internal_name);
  }
  const unique = new Map<string, string>();
  for (const [name, count] of counts) {
    if (count !== 1) continue;
    const internal = first.get(name);
    if (internal) unique.set(name, internal);
  }
  return unique;
}

/**
 * Map `quest_completions` rows to `internal_name` keys.
 * - Prefers the backend-resolved `quest_internal_name` (from `quest_<id>`).
 * - Falls back to a CDN display Name only when that Name is unique.
 * - Rows are expected newest-first (`ORDER BY last_completed_at DESC`); the
 *   newest row wins on key collision.
 */
export function mapQuestCompletionsByInternalName<
  T extends QuestCompletionRowLike,
>(rows: readonly T[], quests: readonly QuestInfo[]): Map<string, T> {
  const out = new Map<string, T>();
  let nameToInternal: Map<string, string> | null = null;
  for (const row of rows) {
    let key = row.quest_internal_name ?? null;
    if (!key && row.quest_name) {
      if (!nameToInternal) nameToInternal = buildUniqueQuestNameMap(quests);
      key = nameToInternal.get(row.quest_name) ?? null;
    }
    if (key && !out.has(key)) out.set(key, row);
  }
  return out;
}

export function formatCooldownRemaining(
  endsAt: Date,
  now = Date.now(),
): string {
  const diffMs = endsAt.getTime() - now;
  if (diffMs <= 0) return "Ready now";
  const totalMinutes = Math.ceil(diffMs / 60000);
  const d = Math.floor(totalMinutes / (24 * 60));
  const h = Math.floor((totalMinutes % (24 * 60)) / 60);
  const m = totalMinutes % 60;
  const parts: string[] = [];
  if (d > 0) parts.push(`${d}d`);
  if (h > 0) parts.push(`${h}h`);
  if (m > 0 && d === 0) parts.push(`${m}m`);
  return parts.join(" ") || "<1m";
}

/** Extract the CDN key (e.g. "NPC_Foo") from a FavorNpc path like "AreaName/NPC_Foo" */
export function extractNpcKeyFromFavorPath(favorNpc: string): string {
  const parts = favorNpc.split("/");
  return parts[parts.length - 1];
}

/** Extract a display name (e.g. "Foo") from a FavorNpc path like "AreaName/NPC_Foo" */
export function extractNpcDisplayFromFavorPath(favorNpc: string): string {
  const key = extractNpcKeyFromFavorPath(favorNpc);
  return key.replace(/^NPC_/, "").replace(/_/g, " ");
}

/** Work orders with an unknown skill are all fetch/gather tasks, not crafts. */
export function workOrderSkillLabel(
  craftSkill: string | null | undefined,
): string {
  if (!craftSkill || craftSkill === "Unknown") return "Gathering";
  return craftSkill;
}
