# Data Browser — Achievements

## Overview

The Achievements tab (`src/components/DataBrowser/AchievementBrowser.vue`) lists CDN achievement definitions and shows the selected achievement's description and icon metadata.

## Layout

- **Left pane (`PaneLayout`)** — search input (`Search achievements…`) plus a filtered achievement list; selecting a row marks it active and records Data Browser history.
- **Right pane** — selected achievement name/id, optional description, and icon metadata; an italic prompt is shown until an achievement is selected.
- **Sidebar** — shared Data Browser History / Favorites / Pinned sidebar.

## Search and Filtering

Uses the shared `useDataBrowserSearch` composable over all achievements with unified-search syntax. The text fields are `name`, `description`, and `id`; there are no dropdown filters.

## Data Source

Achievements are loaded into the frontend Data Browser store alongside the other CDN types and resolved through the shared `gameDataStore`; no separate Rust query command is needed.
