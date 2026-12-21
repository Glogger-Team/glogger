# Data Browser — Brewing Buffs

## Overview

Browse every TSys power that brewing can grant on a brewed drink. The catalog
comes from the `Brewing` profile in `tsysprofiles.json` (172 powers on the
current CDN), not from the player's discoveries, so it shows the full potential
effect space even for buffs this character has never brewed. Per-character
ingredient → effect mappings live in the Brewery tab under Crafting.

## Search

- Text search by internal name, prefix, suffix, or consumption skill
- Skill dropdown filter for the drink's consumption skill (Gourmand,
  Endurance, Nature Appreciation, …)
- All entries load once on mount (one `get_brewing_buffs` call); filtering is local

## List

- Internal power name, consumption skill, and prefix/suffix when present
- Footer shows `filtered of total buffs`
- Keyboard navigation via `useKeyboard` (arrows + Enter)

## Detail View

- Internal name and CDN key
- Linked consumption skill (via `SkillInline`) and tier count
- **Naming** — prefix and suffix (e.g. race-flavored "of Elfinity")
- **Tiers** — sorted by tier ID, showing level range, min rarity, skill level
  prereq, and the effect string. Effects are resolved from raw attribute tokens
  (`{BOOST_ACID_DIRECT}{1}` → `Direct Acid Damage +1`) through
  `get_tsys_power_info_batch` when the entry is selected; the raw descriptor is
  shown until the batch lands
- **Raw JSON**

## Data Source

- `tsysprofiles.json` → `Brewing` array — the authoritative list of powers
  brewing can grant
- `tsysclientinfo.json` → `TsysClientInfo` per power (tiers, skill, prefix,
  suffix, slots)

## Tauri Commands

- `get_brewing_buffs()` — every Brewing-profile power as a `TsysBrowserEntry`,
  sorted by internal name
- `get_tsys_power_info_batch(powers)` — resolves tier effect descriptors to
  human-readable text
