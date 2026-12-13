# GoliDeck

<img src="assets/golideck-256.png" width="128" alt="GoliDeck icon">

**English** | [日本語](README.ja.md)

A lightweight application dock for Windows 10 / 11 (x64), inspired by RocketDock and written from scratch in Rust. Released under the [MIT License](LICENSE).

The application UI (dock context menu, settings window, and installer) supports both **English** and **Japanese** — it automatically follows your Windows display language and can also be switched anytime under **Settings → General → Language**.

![GoliDeck hover magnification demo](assets/demo-dock.gif)

*Hover magnification demo (custom monochrome Liquid Glass icons with reflections)*

![GoliDeck dock screenshot](assets/screenshot-dock.png)

## Download

Download the latest release from [GitHub Releases](https://github.com/enegoli/GoliDeck/releases/latest):

| Edition | File | Recommended for |
| --- | --- | --- |
| **Installer** | `GoliDeck-Setup-<version>.exe` | Most users. Per-user install to `%LOCALAPPDATA%\Programs\GoliDeck` (no admin privileges required), Start Menu shortcuts, optional auto-start, clean upgrades and uninstall via Windows Settings → Apps. |
| **Portable** | `GoliDeck-<version>-portable-x64.zip` | USB drives or users who prefer no installer. Extract and run `GoliDeck.exe` — includes an empty `portable` marker file so all config, icons, skins, and caches stay inside the extracted folder. |

> [!NOTE]
> **Windows Defender SmartScreen warning**
>
> Because GoliDeck is an independent open-source project distributed without a paid code-signing certificate, Windows Defender SmartScreen may display **"Windows protected your PC"** on first launch.
>
> - To run the downloaded installer or executable, click **"More info"** → **"Run anyway"**.
> - You can verify file integrity against `SHA256SUMS.txt` attached to each release:
>   ```powershell
>   Get-FileHash .\GoliDeck-Setup-0.1.3.exe -Algorithm SHA256
>   ```
> - If you prefer not to run prebuilt binaries, you can build from source yourself (see [Building & Verification](#building--verification)) and run `scripts\security-harness.ps1` to audit the compiled binary's Win32 PE import table against `security\allowed-imports.txt`.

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
- Lightweight CPU software rendering for the dock (no resident GPU context needed; ~5–8 MB Private Working Set while idle — see [Memory Usage](#memory-usage)), single standalone executable, no Visual C++ Redistributable required

### Memory Usage

The dock renders using a lightweight software renderer without keeping a GPU context resident:

- **Metric:** Private Working Set (the "Memory" column in Windows Task Manager's Processes tab)
- **Measured example:** **~7.5 MB** Private Working Set (~9.1 MB committed private bytes) while idle with the settings window closed
- **Measurement conditions:** Windows 11 (x64), 2560×1440 at 100% DPI, 22 items (19 icons + 3 separators), 50 px base icon size (98 px zoomed), reflections enabled, Lightweight Mode off
- **Typical range:** ~5–7 MB with fewer items or Lightweight Mode enabled; actual usage varies with item count, icon/zoom size, reflections/blur, and monitor DPI
- **Settings window:** Opens as a separate process (`GoliDeck.exe --settings`, rendered with `egui`/OpenGL), so its memory is allocated only while the settings window is open and released immediately on close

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

- In **Icons → Item Labels**, choose **On hover** (default), **Always show**, or **Never show**. Existing settings are preserved. On horizontal docks, long always-visible names are shortened to fit the icon spacing.
- To open dropped files or URLs with an app or to specify a custom browser, use an `.exe`, a `.com`, or a `.lnk` pointing directly to one. GoliDeck does not pass these arguments to command hosts such as PowerShell and `cmd.exe`, batch files, or unresolved shortcuts. Ordinary shortcut clicks are unaffected.
- If a shortcut cannot accept a drop or a stack's folder is unavailable, GoliDeck displays the reason when you drop the file.
- Missing page titles are retried after 24 hours, even when the favicon is already cached. Automatic retries leave custom titles alone.
- Page and icon downloads use a WinHTTP feature available since Windows 10 version 21H1. If the destination IP cannot be pinned, GoliDeck skips the download. You can still open saved URLs.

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
- **Portable mode:** Place an empty file named `portable` next to `GoliDeck.exe` (pre-included in the Portable ZIP release) to store all configuration and caches in the executable's directory
- Relative paths in item targets and icon paths resolve relative to this data directory
- If `config.toml` is empty or unreadable at startup, GoliDeck tries to preserve it as `config.toml.bad` (or `.bad.1`, etc.) in the same folder and pauses automatic saving. GoliDeck reloads the repaired file. If there are unsaved edits in Settings, you can either reload the file or back it up to `.bak` and overwrite it with your edits.
- Concurrent dock and Settings edits to separate sections (such as item order and icon size) are merged automatically. If edits to the same section conflict, Settings offers the same choice; the dock cancels the operation and displays a warning.
- Importing RocketDock settings backs up an existing `config.toml` as `config.toml.bak` (or `.bak.1`, etc.) before replacing it.
- Place RocketDock-compatible skins in `%APPDATA%\GoliDeck\skins\<skin-name>\` (or `skins\<skin-name>\` next to `GoliDeck.exe`)

### Fullscreen Suppression

When a normal foreground window covers the entire monitor where the dock resides (excluding maximized windows with a title bar), the dock automatically hides. Small always-on-top windows and click-through overlays are ignored. Apps such as wallpaper utilities can be added to the exclusion list in Settings → Dock → Fullscreen (by selecting a running process, browsing an `.exe`, or typing a process name/path).

## Installation & Migrating from RocketDock

1. If you use RocketDock, exit it and disable RocketDock's "Run at Startup" option (both default to the `Ctrl+Alt+R` toggle hotkey)
2. Download and run `GoliDeck-Setup-<version>.exe` from [Releases](https://github.com/enegoli/GoliDeck/releases/latest)
   - Or extract `GoliDeck-<version>-portable-x64.zip` anywhere, launch `GoliDeck.exe`, and optionally enable "Start with Windows" in Settings → General

## Installer & Portable Packaging

The installer performs a per-user installation to `%LOCALAPPDATA%\Programs\GoliDeck` without administrator privileges. Installer language automatically follows Windows UI language (English / Japanese).

- Creates a **`GoliDeck` folder in the Start Menu** containing **GoliDeck** and **GoliDeck Settings** (desktop shortcut is optional)
- Optional "Start GoliDeck when Windows starts" task (synced with the same toggle in Settings)
- Installs `LICENSE.txt` and `THIRD-PARTY-LICENSES.txt` alongside `GoliDeck.exe` (also accessible from Settings → General)
- On upgrade, gracefully closes any running GoliDeck instance, cleans up legacy top-level Start Menu shortcuts if present, updates files, and restarts the dock
- Uninstall via **Settings → Apps**; asks at the end whether to delete `%APPDATA%\GoliDeck` (kept by default)

### Building Release Packages

Building the installer requires the build prerequisites below plus **Inno Setup 6** (`winget install JRSoftware.InnoSetup`):

| Target | Command | Output (`target\installer\`) |
| --- | --- | --- |
| Public installer (default) | `powershell -ExecutionPolicy Bypass -File installer\build-installer.ps1` | `GoliDeck-Setup-<version>.exe` |
| Portable ZIP | `powershell -ExecutionPolicy Bypass -File installer\build-portable.ps1` | `GoliDeck-<version>-portable-x64.zip` |
| Personal PC installer (bundles local skins & config) | `powershell -ExecutionPolicy Bypass -File installer\build-installer.ps1 -Personal` | `GoliDeck-Setup-<version>-personal.exe` |

By default, `build-installer.ps1` and `build-portable.ps1` produce clean redistributable packages without local skins or settings. Pass `-Personal` (or `-IncludeSkins` / `-IncludeSettings` individually) only when creating an installer for your own machines — do **not** redistribute `-personal` installers because your config may contain local paths/usernames and third-party skins carry their own authors' rights.

All release packages automatically bundle `LICENSE.txt` and `THIRD-PARTY-LICENSES.txt` (generated from `cargo tree` and crate license texts by `installer\third-party-licenses.ps1`).

## Building & Verification

Prerequisites: **Rust** (`rustup`) and **Visual Studio** "Desktop development with C++" workload (MSVC toolchain + Windows SDK).

```powershell
# Release build -> target\release\GoliDeck.exe
cargo build --release

# Run workspace tests
cargo test --workspace

# Development: locked workspace tests, required regression results and strict Clippy
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/security-harness.ps1 -Quick

# CI and release candidates: Windows integration, release build, PE check, rendering and ZIP
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/security-harness.ps1 -Deep

# Settings soak (requires a local Windows desktop with OpenGL)
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/settings-soak.ps1 -Cycles 30
```

Missing or ignored required tests fail the run. `-RenderSmoke` compares resting and hovered label states on all four edges in a temporary portable instance. Without flags, the harness includes the release build and PE check but skips rendering. Outside `-Quick`, it also runs `cargo-audit` if installed.

[Windows CI](.github/workflows/quality.yml) runs `-Deep` for pull requests and pushes to `main`. This includes `-RenderSmoke` plus four Windows integration tests: WIC, window messaging, WinHTTP setup without sending a request, and text decoding. It builds a temporary portable ZIP without replacing release artifacts and checks its file list, empty marker, license notices and executable SHA-256. Check the actual distribution archive with `scripts/verify-portable.ps1 -Zip <zip> -Exe <verified-exe>`.

The separate settings soak resizes an isolated debug settings window and sends scroll input, checking frame widths, config preservation and clean exit. Growth of more than 128 MiB private memory or 128 handles between warmup and shutdown fails the test. This catches large changes, not all leaks or long-running dock issues. The [GoliDeck project skill](.cursor/skills/golideck-quality/SKILL.md) documents independent review and manual checks in Japanese.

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

## Feedback & Bug Reports

Found a bug or have a feature idea? Please open an issue on [GitHub Issues](https://github.com/enegoli/GoliDeck/issues) using the Bug Report or Feature Request template (both English and Japanese are welcome).

## License

GoliDeck is licensed under the [MIT License](LICENSE) (Copyright (c) 2026 enegolin).

- **Third-party crates:** License notices for Rust crates linked into `GoliDeck.exe` are collected by `installer\third-party-licenses.ps1` and shipped as `THIRD-PARTY-LICENSES.txt`.
- **Icon library:** Icons chosen in the built-in icon picker are downloaded on demand from the Iconify API (`api.iconify.design`) and remain subject to each icon set's license (Lucide: ISC, Material Symbols: Apache 2.0, Tabler Icons: MIT, Fluent UI System Icons: MIT, Simple Icons: CC0 1.0). Brand logos in Simple Icons are trademarks of their respective owners.
- **Trademarks:** GoliDeck is an independent open-source project and is not affiliated with RocketDock or Punk Labs. All product names and trademarks belong to their respective owners.
