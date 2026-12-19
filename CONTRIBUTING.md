# Contributing to glogger

Thanks for your interest in contributing to glogger! This document covers everything you need to get started.

## Prerequisites

- [Git](https://git-scm.com/downloads)
- [Node.js 24+](https://nodejs.org) (LTS; `package.json` engines require `>=24`)
- [Rust + rustup](https://rustup.rs) + Visual Studio C++ build tools (Windows)
- [npm](https://www.npmjs.com/) (comes with Node.js)

## Getting Started

```bash
git clone https://github.com/Glogger-Team/glogger.git
cd glogger
npm install
npm run tauri dev
```

This starts the app in development mode with hot-reload for the Vue frontend.

### Headless Linux (SSH / no desktop)

On a Linux box without a GNOME/Wayland session, Tauri uses WebKitGTK — there is
no CDP endpoint; automation runs over WebDriver (Xvfb + `tauri-driver` +
`WebKitWebDriver`). Install the prerequisites and drive the real app with:

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev \
  patchelf xvfb imagemagick webkitgtk-webdriver   # Ubuntu 24.04: webkit2gtk-driver
cargo install tauri-driver --locked

python scripts/glogger-headless.py start --build
python scripts/glogger-headless.py shot /tmp/glogger.png
python scripts/glogger-headless.py eval 'document.title'
python scripts/glogger-headless.py stop
```

See [docs/headless-linux.md](docs/headless-linux.md) for the command list, dev
loop, profile setup, and limitations.

## Project Structure

- `src/` — Vue 3 frontend (TypeScript, Tailwind CSS)
- `src-tauri/src/` — Rust backend (Tauri 2, SQLite, log parsing)
- `docs/` — Architecture docs, feature specs, and plans
- `test_data/` — Sanitized game log datasets for integration tests

See [docs/index.md](docs/index.md) for a full documentation map.

## Running Tests

**Rust unit tests** (fast; count comes from the command output):

```bash
cd src-tauri
cargo test --lib
```

The slow survey-replay suite was retired with the Player.log pipeline; survey
coverage now lives in the normal unit tests (`cargo test --lib survey`).

## Commit Message Conventions

We use prefixed commit messages for changelog generation. The recognized
prefixes are `feat:`, `fix:`, `impv:`, `docs:`, `test:`, and `build:`;
`scripts/check-commit-msg.py` warns (it does not block) on other prefixes,
and `release:`/`Merge` commits are exempt from the warning.

Examples:

```text
feat: add recipe browser with ingredient search
fix: survey session not ending when leaving area
impv: faster item tooltip loading with cached lookups
```

## Pull Request Process

1. Fork the repo and create a feature branch from `main`
2. Make your changes, following the conventions in [AGENTS.md](AGENTS.md)
3. Run `cargo test --lib` and `npm run build` to verify nothing is broken
4. Open a PR with a clear description of what changed and why
5. PRs are reviewed by the maintainers before merging

## Code Conventions

- **Vue**: Composition API with `<script setup lang="ts">`. Template first, then script block.
- **Rust**: Standard formatting (`cargo fmt`). Tests go in `#[cfg(test)]` modules inline.
- **Layout**: Screen components use `PaneLayout` as the root element.
- **Entity references**: Use shared inline components (`ItemInline`, `NpcInline`, etc.) for game entities.
- **State**: Backend-owned. Game state lives in Rust + SQLite, not in Vue components.
- **Log parsing**: Chat.log status lines go through `ChatStatusParser` in feature dispatch — never parse raw log lines in feature code. Player.log carries session signals only (login, chat-log path, area).

## Architecture Overview

glogger tails Project: Gorgon's `Player.log` and `Chat.log` files in real time, parsing events through a Rust pipeline:

```text
Player.log ──→ session signals (login/path/area) ──┐
Chat.log ────→ ChatStatusParser ───────────────────┤
                                                   ▼
                                    Feature Coordinators → SQLite → Vue Frontend
```

The [architecture docs](docs/architecture/) cover the event pipeline, data flow, database schema, and UI patterns in detail.

## Questions?

Open an issue if you're unsure about anything. We're happy to help point you in the right direction.
