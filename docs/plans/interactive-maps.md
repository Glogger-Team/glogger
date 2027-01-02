# Interactive Maps

Zone maps with NPC locations, landmarks, and player context overlays.

## The Problem

Players frequently need to find NPCs, landmarks, storage vaults, and other points of interest across zones. Currently this means alt-tabbing to the wiki. An in-app map with glogger's existing game state data overlaid would be significantly more useful than a static wiki map.

## What Makes This Different from a Wiki Map

Glogger already tracks:

- **Current zone** (from `game_state_area`)
- **NPC favor levels** per character (color-code NPCs by favor)
- **Vendor gold/restock status** (highlight vendors with gold available)
- **Storage vault locations** (from CDN data)
- **Bind locations** (from trip routing — `ProcessSetBinding` events)
- **Teleport destinations** (from trip routing zone graph)

An interactive map that overlays this live data is far more valuable than a static reference.

## Data Sources (verified 2026-12-28; all `docs/CDN-full-examples/` fixtures refreshed from CDN v494 2027-01-02)

Evidence below is from CDN examples in this repo (`docs/CDN-full-examples/`, versioned with the game data) and the matching Rust loaders under `src-tauri/src/game_data/`.

### CDN data (already loaded)

- `areas.json` (`src-tauri/src/game_data/areas.rs`): 37 area records; fields observed are `FriendlyName`, `ShortFriendlyName`, and `AdjacentAreas` (37/37, lists of area keys for overworld connectivity). No coordinates, no bounds/extents, no map-image reference, no world-to-map calibration metadata.
- `npcs.json` (`src-tauri/src/game_data/npcs.rs`): 345 NPC records; 315 carry a `Pos` string, 30 do not. Coordinate key: `Pos`. Area/linkage keys: `AreaName`, `AreaFriendlyName`. `Pos` is parsed/retained as `pos: Option<Value>`.
- `landmarks.json` (`src-tauri/src/game_data/landmarks.rs`): 37 area keys, 283 landmark entries total; all 283 carry `Loc`. Keys observed per landmark: `Combo`, `Desc`, `Loc`, `Name`, `Type`. Types observed: `Portal` (183), `MeditationPillar` (55), `TeleportationPlatform` (45). Landmarks are currently parsed as opaque raw JSON (no typed coord extraction).
- `storagevaults.json` (`src-tauri/src/game_data/storage_vaults.rs`): 93 vaults; no position/coordinate fields. Vaults carry `Area`, `NpcFriendlyName`, `HasAssociatedNpc`, slot/requirement fields; a map marker would need to be derived from the associated NPC/area, not from vault coords.

Coordinate format (NPC `Pos` and landmark `Loc`) is a consistent space-separated string: `x:<float> y:<float> z:<float>` (validated against all 315 NPC `Pos` values and all 283 landmark `Loc` values in the CDN examples; 0 format mismatches). [INFERENCE] `y` is the vertical axis (NPC `Pos` y: -126.00042 to 923.119995; landmark `Loc` y: -126.488998 to 973.969971), so a 2D top-down map uses world `x` and `z` for horizontal position and depth. No CDN field, loader, or cited source establishes this axis convention — only the field names and ranges are evidenced. Treat it as an assumption and verify it per map through the coordinate reprojection validation in §3 (per-image affine calibration with ≥3 control points and max/median pixel-error check).

NPCs without `Pos` (30/345) are a mixed set, not only non-placed/system records: alongside work-order signs, altars/pedestals, guild roster, dye/placeholder NPCs, and trainer spheres, the CDN examples include named NPCs/services without `Pos` — `NPC_AuShin` (Au Shin), `NPC_AkhisasRepresentative` (Akhisa's Messenger), and `NPC_Xilloh` (Xill Oh). Placed NPC coverage is still high (315/345), but every missing-`Pos` case needs an explicit fallback (hide marker, list-only entry, or area anchor); do not assume a no-`Pos` NPC is non-placed.

### Map images

- PG wiki zone maps exist under `Category:Zone_Map` (16 files on 2026-12-28 across 15 zones; Povus has both marked and empty variants: Anagoge, Eltibule, Fae Realm, Gazluk, Ilmari, Kur Mountains, Phantom Ilmari Desert, Povus, Rahu, Red Wing Casino, Serbule Hills, Serbule, Statehelm, Sun Vale, Vidaria). Dungeon/Special/Riding map categories also exist on the wiki. Source: <http://wiki.projectgorgon.com/wiki/Category:Zone_Map>.
- The inspected file page (`http://wiki.projectgorgon.com/wiki/File:SerbuleMarkedMap.jpg`) shows no Licensing section and no visible license/permission metadata in the extracted page text (checked 2026-12-28). `Project:Copyrights` does not exist (HTTP 404). `Project:General_disclaimer` is generic MediaWiki boilerplate.
- The official CDN (`https://cdn.projectgorgon.com/`) states the JSON data is made available for third-party reference websites and apps (CDN index page text; Cloudflare-challenged on direct fetch from this shell, but consistent with the repo's existing CDN usage). That statement covers CDN JSON data, not wiki map image files.
- Gorgon Codex states "Some portions copyright © 2026 Elder Game, LLC. Game data and icons are used under the following terms: Copyright is retained by Elder Game, LLC..." and "Elder Game, LLC reserves the right to restrict file usage by specific individuals or purposes." (<https://www.gorgoncodex.com/about>, fetched 2026-12-28). This is not a map-image license grant.

### Live game state (already tracked)

- Current area from `ProcessSetArea`
- NPC interactions from `InteractionStarted` events
- Vendor state from `VendorGoldChanged`
- Favor levels from game state

## Feature Areas

### 1. Static Zone Maps

Base map images with fixed POI markers (NPCs, storage, landmarks). Zoom, pan, search. This is the minimum viable version.

### 2. Player Context Overlay

Layer glogger's live data onto the map: current zone highlight, NPC favor coloring, vendor gold status, storage capacity indicators.

### 3. Route Visualization

Show trip planner routes on the map. The trip routing system already calculates multi-zone paths with teleport awareness — visualizing these on connected zone maps would be a natural extension.

### 4. Custom Markers

Let users place their own markers (farming spots, gathering routes, personal notes). Persisted per character.

## Technical Approach

- **Frontend-heavy:** Most work is a map component (Leaflet.js or equivalent) in Vue.
- **Backend:** Minimal — serve/resolve coordinate data from CDN-loaded records and expose map image asset paths/metadata via a Tauri command only if bundling or local caching requires it.
- **Coordinate mapping** is the main technical risk (see feasibility below).

## Feasibility Findings (2026-12-28)

### 1. Do CDN area/NPC records carry x,y,z coordinates?

**Answer: NPC and landmark records do; area and storage-vault records do not.**

| CDN file | Coord field | Coverage (CDN examples) | Shape |
| --- | --- | ---: | --- |
| `areas.json` | none | 0/37 areas | `FriendlyName`, `ShortFriendlyName`, `AdjacentAreas` |
| `npcs.json` | `Pos` | 315/345 NPCs | `"x:<f> y:<f> z:<f>"` string |
| `landmarks.json` | `Loc` | 283/283 landmarks | `"x:<f> y:<f> z:<f>"` string |
| `storagevaults.json` | none | 0/93 vaults (coord fields) | area/NPC linkage + slot metadata only |

Implications:

- NPC markers and landmark markers (portals, meditation pillars, teleportation platforms) can be positioned from CDN data after a world->image transform.
- Area-level map selection can use `AreaName`/area keys, but area bounds/center must come from calibration or derived point extents.
- Storage vault markers have no direct coords; place them by resolving the vault's NPC/area linkage (and accept "area only" when no NPC coord resolves).
- The 30/345 NPCs without `Pos` are a mixed set — work-order signs, altars/pedestals, guild roster, placeholder/dye NPCs, trainer spheres, and named NPCs/services such as `NPC_AuShin`/Au Shin, `NPC_AkhisasRepresentative`/Akhisa's Messenger, and `NPC_Xilloh`/Xill Oh. They need an explicit fallback (omit marker, list-only entry, or area anchor); do not assume they are all non-placed/system objects.

### 2. PG wiki map-image licensing / attribution

**Answer: no clear reuse license is published on the wiki; treat map images as permission-required before bundling.**

- Zone map images are present on the wiki (Category:Zone_Map, 16 files). File pages inspected do not show a license/permission block (example: `File:SerbuleMarkedMap.jpg`, no Licensing section, 574x599 px). The wiki has no `Project:Copyrights` page and only a generic MediaWiki disclaimer page.
- The images depict Elder Game's Project Gorgon world and are community uploads; [INFERENCE] copyright/permission is likely controlled by Elder Game, LLC and/or the individual uploaders, not by a reusable content license.
- The CDN's third-party-use statement applies to CDN JSON data, not wiki map images. Gorgon Codex's about page explicitly notes Elder Game copyright retention and a right to restrict file usage for game data/icons.
- **Attribution / permission recommendation (blocking for shipping assets):** before bundling any wiki/community map image, obtain written permission (Elder Game, and the image author where applicable), record the source URL + author + license/permission terms in-repo, and ship an attribution notice alongside the asset manifest. If permission is not granted, use self-made/commissioned maps or a schematic (non-image) layout instead.

### 3. 3D world -> 2D pixel transform

**Answer: feasible, but calibration data is missing from CDN; use a per-image affine calibration.**

- World coordinates are 3D (`x`, `y`, `z`). [INFERENCE] The vertical axis is `y`; the map plane is `x` (horizontal) and `z` (depth) — inferred from the field names and value ranges, not from a CDN field or cited authoritative source. Image coordinates are pixel `(px, py)` with `py` increasing downward. Verification: the per-image reprojection check below (≥3 calibration points, max/median pixel-error report, reject or adjust maps with non-linear projection or mismatched crop) confirms or corrects the axis mapping before shipping a map.
- CDN provides no map extents, origin, scale, rotation, or image dimensions. Therefore there is no automatic authoritative transform in current data.
- Recommended MVP transform (axis-aligned north-up assumption, to be verified per image):

  ```text
  px = a * x + b
  py = c * z + d    (c is negative when image north = smaller py)
  ```

  `a,b,c,d` are solved per map image by least-squares fit from >=3 calibration points (known world `x,z` from CDN `Pos`/`Loc` matched to manually sampled image `px,py` for the same NPC/landmark/portal). Store coefficients per area/image in a small data file.

- Validation: re-project all remaining known points for the area and report max/median pixel error; reject/adjust maps with non-linear projection or mismatched crop.
- Fallback approximation (calibration bootstrap only): min/max-normalize world `x/z` from known points into image bounds. This is unsafe as the final transform because image padding/crop and unmapped world extents can skew placement.
- Existing precedent: `pg-map` (<https://pg-map.com/>, <https://github.com/Onmogeloos/project-gorgon-interactive-map>, no declared license) stores hand-placed image-space `[y, x]` marker coordinates against bundled PNG map images — no world-coordinate transform. This confirms manual image-space placement works, but it is not a reusable world-coordinate dataset and not directly importable without compatible images + permission.

### 4. Full screen vs overlay panel

**Answer: full-screen view (primary), not an overlay panel.**

- The app already supports both patterns: Data Browser is a full-screen `PaneLayout` nav view (`src/components/DataBrowser/DataBrowser.vue`) and also a modal overlay (`src/components/DataBrowser/DataBrowserOverlay.vue`, Teleport fixed inset overlay with backdrop).
- Map use is interaction-dense (zoom/pan, marker hit targets, search, layer toggles, route lines, future custom markers). A modal inset overlay is cramped and competes for pointer/keyboard/Esc focus; it fits quick lookup, not primary navigation.
- Recommendation: ship the map as a **full-screen nav view** (PaneLayout screen key, same class as other primary screens). Keep the overlay pattern as an optional future "peek" affordance only if a real quick-lookup use case appears; do not start there.
- [INFERENCE] A split layout inside the full-screen view (map canvas + collapsible details side panel) will cover the "panel" need without making the whole map an overlay.

## Decision

- **Coordinates:** CDN is sufficient for NPC and landmark placement (`Pos`/`Loc`, XZ plane). Area/storage-vault coords are not present; storage markers must be derived from linked NPC/area and may be area-level only. Build a small coord-extraction layer (parse `"x:... y:... z:..."`) and a per-area calibration table for image mapping.
- **Map images:** do **not** bundle wiki map images until licensing/permission is resolved. Feasibility is blocked on asset permission, not on coordinate data.
- **Transform:** per-map-image affine calibration (`px=ax+b`, `py=cz+d`) solved from CDN-known reference points manually sampled against the chosen image; validate by reprojection error. No automatic transform is possible from CDN alone.
- **Surface:** full-screen nav view (PaneLayout). Overlay panel rejected as primary surface.

## Remaining Open Questions

- Which map image source is permitted for redistribution in a desktop app (Elder Game-provided, self-made, commissioned, or wiki with explicit permission)?
- Do we need dungeon/interior maps in MVP, or only overworld zones? (Dungeon map coverage is larger and coordinates may be less uniform.)
- For storage vaults with no NPC coord, is area-level grouping acceptable for v1?
- Should landmark/NPC coord parsing live in the Rust CDN loader (typed fields) or be parsed frontend-side from existing raw JSON? (Frontend avoids a Rust data shape change; Rust gives one canonical parse.)
