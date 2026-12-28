<div align="center">

# RecompHub

**A fast, lightweight, portable desktop launcher to organize and play your PC game ports and recompilations.**

[![Rust](https://img.shields.io/badge/Backend-Rust-dea584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Tauri v2](https://img.shields.io/badge/Framework-Tauri_v2-24C8DB?style=flat-square&logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![React](https://img.shields.io/badge/UI-React_19_+_TypeScript-61DAFB?style=flat-square&logo=react&logoColor=black)](https://react.dev/)
[![Platform](https://img.shields.io/badge/Platform-Windows_10%2F11-0078D4?style=flat-square&logo=windows&logoColor=white)](#requirements)
[![License: MIT](https://img.shields.io/badge/License-MIT-8b5cf6?style=flat-square)](LICENSE)

[Download Portable](https://github.com/FernandoGonzalez416/RecompHub/releases/latest) · [Features](#features) · [Portable Mode](#portable-mode) · [Build from Source](#build-from-source)

</div>

---

## What is RecompHub?

When you keep multiple native PC ports and static recompilations spread across different folders and drives — each with its own layout, launcher, or shortcut — keeping them organized becomes a chore. **RecompHub** gathers them into a single clean visual library with automatic cover art and synopsis fetching, live process tracking, and instant startup from cache.

> **Note:** RecompHub is strictly a local launcher and organizer. It **does not include or distribute games, ROMs, dumps, or any copyrighted material.**

---

## Features

- **Smart executable and shortcut detection**
  - Native Rust parser for Windows `.lnk` (MS-SHLLINK) and `.url` shortcuts without spawning PowerShell.
  - Prioritized BFS scoring engine (up to depth 4) that discovers the right launcher or game executable across arbitrary layouts (`port\`, `Port\`, `Recomp\`, nested zip extractions, or fallback subdirs like `game\`, `app\`, `program\`, `install\`, `client\`).
  - Automatically ignores helper folders (`backup`, `saves`, `logs`, `dump`, `update`, `pkg`, `romfs`, `movies`, `shaders`, `node_modules`, etc.) and build/runtime utilities (`crashpad`, `unitycrashhandler`, `ueprereqsetup`, `qtwebengineprocess`, `unins*`, `zig`, `python`, `ninja`, `glslang`, `hactool`, `xdelta`, `*gen.exe`, etc.).
  - Infers clean game titles from Windows PE `ProductName` / `FileDescription` metadata or executable names when folders have generic names (e.g. `New folder`, `port`, `release`), strips bracketed release tags (`[0100...]`, `(USA)`, `(Update ...)`), and applies proper title casing.
  - Supports both **multi-game collection folders** and **standalone single-port folders**, and lets you combine as many paths as you want.
  - Keeps all discovered candidates per game so you can switch executables in one click (or browse for any `.exe` manually).

- **Automatic cover art, canonical titles, and synopses**
  - Fetches vertical posters with zero setup or API keys (**IMDb** with release-year/platform disambiguation, strict **Steam Store** matching, and **Wikipedia** fallback), preferring square/vertical box art over wide banners.
  - Automatically updates uncustomized display titles to the official canonical name returned by IMDb/Wikipedia while preserving any title edited manually.
  - Optional **SteamGridDB** API key support in **Settings**, plus visual search results, direct URL download, and local image upload.
  - Infers the original console/platform to match the right edition and cover (for example modern remakes vs. original releases).
  - Automatically fetches **game synopses** from Wikipedia (English first, Spanish fallback) with expandable preview and manual editing.

- **Real process tracking (`Play` / `Stop`) and `Now playing` sidebar**
  - Tracks running ports and dynamically switches the button to **Stop** on the library card, detail modal, and a dedicated **Now playing** section in the sidebar.
  - Handles ports that start through an intermediate launcher and spawn a separate executable inside the same folder.
  - Clicking **Stop** cleanly terminates the entire process tree without flashing console windows.

- **Full controller support (XInput)**
  - Zone-based navigation with D-Pad / Left Stick across the exact card grid, sidebar, platform chips, topbar, and modals (with subtle native Win32 audio feedback when moving between game cards).
  - Global return shortcut (**Select / Back / Minus + RB (R1)** by default, configurable in **Settings**) that brings RecompHub back to the **Ready** view even from inside fullscreen/borderless games and focuses **Stop**.
  - Controller buttons: `A` select/open, `B` back/close, `X` Play/Stop, `Y` favorite, `LB/RB` cycle tabs or collections, and `Start` open Settings.

- **Fast, lightweight, and optimized**
  - Native **Rust** + **Tauri v2** backend using Windows WebView2 (no bundled Chromium).
  - Instant startup from local cache (`data\library.json`), non-blocking background scanning (`spawn_blocking`), and near-zero idle GPU/CPU usage.
  - GPU-composited hover animations that respect `prefers-reduced-motion`.
  - Collection filters (`Library`, `Ready`, `Favorites`, `Recent`, `No cover`, `Incomplete`, `Hidden`), platform chips, sorting, and card sizing.
  - Keyboard shortcuts: `/` to focus search and `Escape` to close modals.

---

## Quick Start

1. Download `RecompHub-Portable.zip` from [**Releases**](https://github.com/FernandoGonzalez416/RecompHub/releases/latest).
2. Extract the folder anywhere you like (no installation required).
3. Run `RecompHub.exe`.
4. Click **Select ports folder...** and pick the folder where you keep your ports (you can add more paths or single-game folders later in **Settings**).
5. RecompHub will automatically detect each executable and fetch cover art and synopses.

---

## Portable Mode

As long as `portable.txt` (or a `data\` folder) exists next to `RecompHub.exe`:

- Your library (`library.json`), favorites, notes, play history, synopses, and cover cache (`covers\`) are stored inside **`data\`** next to the executable.
- Moving the folder to another drive or USB automatically repairs cover paths.
- If you delete `portable.txt` (or place the executable in a read-only directory), RecompHub falls back to `%APPDATA%\RecompHub\`.

> **Note about WebView2:** the OS web runtime keeps its own standard internal cache at `%LOCALAPPDATA%\com.recomphub.launcher`. None of your library data or cover art is stored there while portable mode is enabled.

---

## Requirements

- **Windows 10 / 11** (64-bit)
- **Microsoft Edge WebView2 Runtime** (preinstalled on Windows 11 and most Windows 10 systems)

To build from source you also need:
- [Rust](https://www.rust-lang.org/tools/install) (MSVC toolchain)
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with *Desktop development with C++*
- [Node.js](https://nodejs.org/) 18+ and npm

---

## Build from Source

```powershell
# 1. Clone the repository
git clone https://github.com/FernandoGonzalez416/RecompHub.git
cd RecompHub

# 2. Install frontend dependencies
npm install

# 3. Run in development mode (live reload)
.\build.ps1 -Dev

# 4. Build optimized release binary (without installer)
.\build.ps1 -NoBundle

# 5. Run Rust unit tests
cargo test --manifest-path src-tauri/Cargo.toml --lib
```

The compiled binary is written to `src-tauri\target\release\recomp-hub.exe`. To create a portable copy, rename it to `RecompHub.exe` and place an empty `portable.txt` file next to it.

---

## Project Structure

```text
RecompHub/
├── src/                        # React 19 + TypeScript frontend
│   ├── components/
│   │   ├── GameCard.tsx        # Library card with status badge and quick actions
│   │   ├── GameModal.tsx       # Detail modal (executables, cover, synopsis, notes)
│   │   ├── SettingsModal.tsx   # Folder paths, portable status, API key, preferences
│   │   └── Sidebar.tsx         # Collections and primary actions
│   ├── hooks/
│   │   └── useGamepadNav.ts    # Zone-based controller navigation
│   ├── App.tsx                 # Global state, filters, cache, and live events
│   ├── styles.css              # Dark theme optimized for low GPU usage
│   └── types.ts                # Shared TypeScript types
├── src-tauri/                  # Native Rust backend (Tauri v2)
│   ├── src/
│   │   ├── covers.rs           # Cover art fetching (SteamGridDB, IMDb, Steam, Wikipedia)
│   │   ├── gamepad.rs          # Global XInput return hotkey and native nav tick audio
│   │   ├── launcher.rs         # Process launching, monitoring, and stopping
│   │   ├── lib.rs              # IPC commands and application state
│   │   ├── lnk_parser.rs       # Native .lnk and .url shortcut parser
│   │   ├── models.rs           # Serializable data structures (serde)
│   │   ├── scanner.rs          # Smart BFS scanner and platform detection
│   │   ├── storage.rs          # Atomic persistence and portable mode
│   │   └── synopsis.rs         # Batched Wikipedia synopsis fetcher (EN / ES)
│   ├── icons/                  # Application icons
│   └── tauri.conf.json         # Tauri window and security configuration
├── build.ps1                   # Windows build helper script
├── CONTRIBUTING.md             # Contribution guidelines
└── LICENSE                     # MIT License
```

---

## Contributing

Contributions, bug reports, and feature suggestions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a Pull Request.

---

## License

Distributed under the **MIT License**. See [LICENSE](LICENSE) for more information.
