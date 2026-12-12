# GoliDeck

<img src="assets/golideck-256.png" width="128" alt="GoliDeck icon">

**English** | [日本語](README.ja.md)

A lightweight application dock for Windows 10 / 11 (x64), inspired by RocketDock and written from scratch in Rust. Released under the [MIT License](LICENSE).

The application UI (dock context menu, settings window, and installer) supports both **English** and **Japanese** — it automatically follows your Windows display language and can also be switched anytime under **Settings → General → Language**.

## Features

- Place the dock on any screen edge (top, bottom, left, right) on any monitor, with smooth bubble or plateau magnification on hover
- Pin apps, files, folders, web pages (with automatic page title and favicon fetching), and Run-dialog style commands (`cmd`, `regedit`, `ms-settings:`, `shell:startup`, etc.)
- Unlimited items with horizontal mouse-wheel scrolling when a maximum visible count is set, plus optional scroll boundaries to pin items to the ends
- Built-in **Groups** (combine multiple items under a single icon) and **Stacks** (display a folder's contents in a fan or grid popup, equivalent to RocketDock's Stacks Docklet)
- Translucent Liquid Glass-style default background, plus native support for RocketDock skins (`Background.png` / `Separator.png` and `.ini`)
- Configurable hover glow, reflections, click bounce, and add/remove/reorder/show-hide animations, with a one-click Lightweight Mode to disable them all
- Custom icons from images (`png`, `ico`, `svg`, `jpg`), `exe`/`dll` resources, or an integrated icon library (Lucide, Material Symbols, Tabler Icons, Fluent UI System Icons, Simple Icons) with global and per-item styling (colors, backgrounds, shapes, borders, shadows, glass)
- Automatic disable when a fullscreen or borderless-fullscreen window covers the dock's monitor, with a configurable exclusion list
- Automatic one-time import of existing RocketDock settings on first launch (items, position, skins, fonts, auto-hide, etc.)
- Lightweight software rendering for the dock (no GPU context needed, ~5–7 MB resident memory in Task Manager), single standalone executable, no Visual C++ Redistributable required

## Usage

| Action | Behavior |
| --- | --- |
| Click an icon | Launch item (drop files/folders onto an icon to open with that app, copy/move to a folder, or send to the Recycle Bin) |
| Drag | Reorder items; drag outside the dock to remove (hold `Ctrl` while items are locked) |
| Drop from Explorer | Add file, folder, or shortcut to the dock |
| Drop browser address bar / link | Add as a web page item (automatically fetches title and favicon) |
| Mouse wheel | Scroll horizontally when a maximum visible item count is configured (auto-scrolls near edges while reordering) |
| Right-click | Item settings, add items (app/file, folder, web page, command, group, stack, etc.), edge, monitor, auto-hide, fullscreen disable, settings window, quit |
| `Ctrl+Alt+R` (configurable) | Toggle dock visibility (temporarily shows the dock even while suppressed by a fullscreen app) |

Open the settings window from the dock's right-click menu ("Dock Settings") or by running `GoliDeck.exe --settings`. Changes apply live and are saved shortly after. While the settings window is open, the dock stays visible even if auto-hide is enabled.

### Settings Window

The settings window is organized into four tabs (switching to a two-column layout when widened), with a search bar at the top to jump directly to any setting:

| Tab | Contents |
| --- | --- |
| Items | Item list (drag to reorder or drag into a group), add/duplicate/remove, lock items on dock, edit item properties and per-item appearance |
| Icons | Size, spacing, opacity, hover zoom and glow, labels, shared icon styling, click and stack/group animations, add/remove/reorder animations |
| Dock | Monitor and screen edge, visible item count and scrolling, background (glass / skin / none), theme and reflection, z-order / auto-hide / hotkey, fullscreen suppression |
| General | Language (Match Windows / English / Japanese), settings theme (light/dark/system, optional translucent backdrop on Windows 11 22H2+), start with Windows, lightweight mode, RocketDock import, config folder, licenses |

### Configuration & Portable Mode

- **Standard mode:** Stored in `%APPDATA%\GoliDeck` (`config.toml`, `icons\`, `skins\`, `golideck.log`, `iconlib.toml`, and `cache\`)
- **Portable mode:** Place an empty file named `portable` next to `GoliDeck.exe` to store all configuration and caches in the executable's directory
- Relative paths in item targets and icon paths resolve relative to this data directory
- Place RocketDock-compatible skins in `%APPDATA%\GoliDeck\skins\<skin-name>\` (or `skins\<skin-name>\` next to `GoliDeck.exe`)

### Fullscreen Suppression

When a normal foreground window covers the entire monitor where the dock resides (excluding maximized windows with a title bar), the dock automatically hides. Small always-on-top windows and click-through overlays are ignored. Apps such as wallpaper utilities can be added to the exclusion list in Settings → Dock → Fullscreen (by selecting a running process, browsing an `.exe`, or typing a process name/path).

## Installation & Migrating from RocketDock

1. If you use RocketDock, exit it and disable RocketDock's "Run at Startup" option (both default to the `Ctrl+Alt+R` toggle hotkey)
2. Run the installer `GoliDeck-Setup-<version>.exe` (see **Installer** below)
   - Or copy `GoliDeck.exe` anywhere (for example `%LOCALAPPDATA%\Programs\GoliDeck`), launch it, and enable "Start with Windows" in Settings → General

## Installer

The installer performs a per-user installation to `%LOCALAPPDATA%\Programs\GoliDeck` without administrator privileges. Installer language automatically follows Windows UI language (English / Japanese).

- Creates a **`GoliDeck` folder in the Start Menu** containing **GoliDeck** and **GoliDeck Settings** (desktop shortcut is optional)
- Optional "Start GoliDeck when Windows starts" task (synced with the same toggle in Settings)
- Installs `LICENSE.txt` and `THIRD-PARTY-LICENSES.txt` alongside `GoliDeck.exe` (also accessible from Settings → General)
- On upgrade, gracefully closes any running GoliDeck instance, cleans up legacy top-level Start Menu shortcuts if present, updates files, and restarts the dock
- Uninstall via **Settings → Apps**; asks at the end whether to delete `%APPDATA%\GoliDeck` (kept by default)

### Building the Installer

Requires the build prerequisites below plus **Inno Setup 6** (`winget install JRSoftware.InnoSetup`):

| Target | Command | Output (`target\installer\`) |
| --- | --- | --- |
| Public distribution (default) | `powershell -ExecutionPolicy Bypass -File installer\build-installer.ps1` | `GoliDeck-Setup-<version>.exe` |
| Personal PC copy (bundles local skins & config) | `powershell -ExecutionPolicy Bypass -File installer\build-installer.ps1 -Personal` | `GoliDeck-Setup-<version>-personal.exe` |

By default, `build-installer.ps1` produces a clean redistributable installer without local skins or settings. Pass `-Personal` (or `-IncludeSkins` / `-IncludeSettings` individually) only when creating an installer for your own machines — do **not** redistribute `-personal` installers because your config may contain local paths/usernames and third-party skins carry their own authors' rights.

Both builds automatically bundle `LICENSE.txt` and `THIRD-PARTY-LICENSES.txt` (generated from `cargo tree` and crate license texts by `installer\third-party-licenses.ps1`). Because the binary is unsigned, Windows Defender SmartScreen may show a warning on first launch ("More info" → "Run anyway").

## Building & Verification

Prerequisites: **Rust** (`rustup`) and **Visual Studio** "Desktop development with C++" workload (MSVC toolchain + Windows SDK).

```powershell
# Release build -> target\release\GoliDeck.exe
cargo build --release

# Run workspace tests
cargo test --workspace

# Run the full verification harness (core tests, workspace tests, clippy -D warnings, release build, PE IAT allowlist audit)
powershell -ExecutionPolicy Bypass -File scripts\security-harness.ps1
```

Security & runtime hardening:
- The C runtime is statically linked (`.cargo\config.toml`) and DLL resolution is restricted to `System32` (`/DEPENDENTLOADFLAG:0x800` in `build.rs`), preventing DLL hijacking from the executable's directory
- `scripts\security-harness.ps1` audits the compiled `GoliDeck.exe` PE Import Address Table against `security\allowed-imports.txt` and enforces static rules in `crates/golideck-core/tests/security_guard.rs`

App icon assets live in `assets\golideck.svg` (40 px+) and `assets\golideck-small.svg` (32 px and below). Run `assets\make-icon.ps1` (uses headless Microsoft Edge) to regenerate `assets\golideck.ico`, which `build.rs` embeds into the binary.

Developer command-line arguments:

| Argument | Description |
| --- | --- |
| `--settings [--item N]` | Open settings window (optionally selecting 0-based item `N`) |
| `--settings --page <tab>` | Open settings at a specific tab (`items` / `icons` / `dock` / `general`) |
| `--settings --new <web\|command\|group\|shortcut> --at N` | Open the new-item dialog at position `N` |
| `--import-rocketdock` | Re-import RocketDock settings into `config.toml` |
| `--render-test out.png [0..1] [top\|bottom\|left\|right]` | Render a dock frame to PNG |
| `--stack-test out.png N [top\|bottom\|left\|right]` | Render stack item `N` open to PNG |
| `--fs-check out.txt` | Write fullscreen detection diagnostics for each monitor |

## Differences from RocketDock (Not Implemented)

- Third-party Docklet plugins (Stacks Docklet functionality is built in as Stacks)
- Running-application indicators and minimizing windows to the dock

## License

GoliDeck is licensed under the [MIT License](LICENSE) (Copyright (c) 2026 enegolin).

- **Third-party crates:** License notices for Rust crates linked into `GoliDeck.exe` are collected by `installer\third-party-licenses.ps1` and shipped as `THIRD-PARTY-LICENSES.txt`.
- **Icon library:** Icons chosen in the built-in icon picker are downloaded on demand from the Iconify API (`api.iconify.design`) and remain subject to each icon set's license (Lucide: ISC, Material Symbols: Apache 2.0, Tabler Icons: MIT, Fluent UI System Icons: MIT, Simple Icons: CC0 1.0). Brand logos in Simple Icons are trademarks of their respective owners.
- **Trademarks:** GoliDeck is an independent open-source project and is not affiliated with RocketDock or Punk Labs. All product names and trademarks belong to their respective owners.
