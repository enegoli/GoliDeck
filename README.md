# GoliDeck

<img src="assets/golideck-256.png" width="128" alt="GoliDeck icon">

**English** | [日本語](README.ja.md)

A lightweight application dock for Windows 10 / 11 (x64), inspired by RocketDock and written from scratch in Rust. Released under the [MIT License](LICENSE).

The application UI (dock context menu, settings window, and installer) is available in **English**, **Japanese**, **Simplified Chinese**, **Korean** and **Turkish** — it automatically follows your Windows display language and can also be switched anytime under **Settings → General → Language**.

![A dock with widgets for the time, weather, volume, playing track and more, and the open Quick Settings panel](assets/readme/hero-en.webp)

*Apps and widgets on one dock. A click opens a panel to change the volume, brightness and more on the spot*

![GoliDeck hover magnification demo](assets/demo-dock.gif)

*Hover magnification demo (custom monochrome Liquid Glass icons with reflections)*

**Contents**: [Download](#download) · [Getting Started](#getting-started) · [Features](#features) · [Looks](#looks) · [Usage](#usage) · [Decks](#decks) · [Widgets](#widgets) · [Groups & Folder Stacks](#folder-stacks) · [Settings Window](#settings-window) · [Building & Verification](#building--verification)

> The pictures on this page are drawn by GoliDeck itself (the dock is placed over a background image). Track names, weather, PC load and the like are samples.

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
>   Get-FileHash .\GoliDeck-Setup-0.2.1.exe -Algorithm SHA256
>   ```
> - If you prefer not to run prebuilt binaries, you can build from source yourself (see [Building & Verification](#building--verification)) and run `scripts\security-harness.ps1` to audit the compiled binary's Win32 PE import table against `security\allowed-imports.txt`.

## Getting Started

1. Run the installer, or extract the portable edition and start `GoliDeck.exe`. If you use RocketDock, read [Migrating from RocketDock](#installation--migrating-from-rocketdock) first
2. Drop the apps, files and folders you use often from Explorer onto the dock. Drop web pages from the address bar of your browser
3. Right-click the dock and choose **Add Item → Widget** to add a clock, the weather, the volume and more
4. Right-click → **Dock Settings** to adjust position, size and look. Changes show on the dock right away

## Features

- Place the dock on any screen edge (top, bottom, left, right) on any monitor, with smooth bubble or plateau magnification on hover
- Pin apps, files, folders, web pages (with automatic page title and favicon fetching), Run-dialog style commands (`cmd`, `regedit`, `ms-settings:`, `shell:startup`, etc.), and keyboard shortcuts such as those of PowerToys
- [Decks](#decks): separate sets of items for one dock. Switch with a right-click, Shift+wheel or hotkeys, keep shared items at the start or end of every deck, and choose from twelve transitions
- [Widgets](#widgets): live tiles for the time, weather, PC load, playing track and more. A click opens a panel on the dock to change the volume, brightness, timers or notes without opening Windows Settings
- Unlimited items with horizontal mouse-wheel scrolling when a maximum visible count is set, plus optional scroll boundaries to pin items to the ends
- Built-in **Groups** (combine multiple items under a single icon) and **Stacks** (display a folder's contents in a fan, grid or list popup, equivalent to RocketDock's Stacks Docklet, with sorting, filtering, search and optional browsing of subfolders)
- Translucent Liquid Glass-style default background, plus native support for RocketDock skins (`Background.png` / `Separator.png` and `.ini`)
- Configurable hover glow, reflections, click bounce, and add/remove/reorder/show-hide animations, with a one-click Lightweight Mode to disable them all
- Custom icons from images (`png`, `ico`, `svg`, `jpg`), `exe`/`dll` resources, or an integrated icon library (Lucide, Material Symbols, Tabler Icons, Fluent UI System Icons, Simple Icons) with global and per-item styling (colors, backgrounds, shapes, borders, shadows, glass)
- Optional running-app indicators and window actions (activate, minimize, list). Both start off so a click still launches the item. Inbox launchers such as Notepad still match the Store app they open
- Hides automatically or moves to another monitor while a fullscreen or borderless-fullscreen window covers the dock's monitor, with a configurable exclusion list
- Automatic one-time import of existing RocketDock settings on first launch (items, position, skins, fonts, auto-hide, etc.)
- Lightweight CPU software rendering for the dock (no resident GPU context needed; ~3–6 MB Private Working Set while idle — see [Memory Usage](#memory-usage)), single standalone executable, no Visual C++ Redistributable required

### Looks

![A dock at the left edge of the screen, and a dock in the light theme with colored widgets](assets/readme/looks-en.webp)

*Left: at the left edge of the screen, where wide widgets become square. Right: light theme, colored widgets and names always shown*

![A dock without a background, with all icons in monochrome glass](assets/screenshot-dock.png)

*All icons in monochrome glass, with reflections turned on*

| To change | Go to |
| --- | --- |
| Place (top, bottom, left, right, monitor) | **Dock → Position** |
| Background of the dock (glass, skin, none) and its theme | **Dock → Background** |
| Size, spacing and magnification of icons | **Icons → Size & Opacity**, **On Hover** |
| Names (on hover, always, never) | **Icons → Item Labels** |
| Shape, color and glass finish of all icons | **Icons → Shared Icon Look** |
| Color, opacity and corners of widgets | **Widgets → Look of All Widgets** |

### Memory Usage

The dock renders using a lightweight software renderer without keeping a GPU context resident. A few seconds after the last movement it also frees the picture it draws into:

- **Metric:** Private Working Set (the "Memory" column in Windows Task Manager's Processes tab)
- **Measured example:** **~4.6 MB** Private Working Set (~7.7 MB committed private bytes) while idle with the settings window closed
- **Measurement conditions:** Windows 11 (x64), 2560×1440 at 100% DPI, 22 items (19 icons + 3 separators), 50 px base icon size (98 px zoomed), reflections enabled, Lightweight Mode off
- **Typical range:** ~3 MB with a single item, plus about 0.1 MB for each further icon at these sizes. While the dock moves, its picture adds about 1.5 MB on a 2560 px wide screen. Actual usage varies with item count, icon/zoom size, and monitor DPI
- **Live widgets:** Widgets that show values read them only while they are on the visible dock. A dock with 17 different ones used about 15 MB and 0.7% of one CPU core while idle on the same PC. Without them the dock stays at the values above
- **Settings window:** Opens as a separate process (`GoliDeck.exe --settings`, rendered with `egui`/OpenGL), so its memory is allocated only while the settings window is open and released immediately on close

## Usage

| Action | Behavior |
| --- | --- |
| Click an icon | Launch item. With window management on, a click can also activate, minimize, or list windows. Shift+click always launches a new instance |
| Drag | Reorder items; drag outside the dock to remove (hold `Ctrl` while items are locked) |
| Drop from Explorer | Add file, folder, or shortcut to the dock |
| Drop browser address bar / link | Add as a web page item (automatically fetches title and favicon) |
| Mouse wheel | Scroll horizontally when a maximum visible item count is configured (auto-scrolls near edges while reordering) |
| `Shift` + mouse wheel | Up: previous deck, down: next deck (with two or more decks; the key and direction can be changed, or the function turned off) |
| Right-click | Item settings, add items (app/file, folder, web page, command, keyboard shortcut, widget, group, stack, etc.), decks, edge, monitor, auto-hide, fullscreen behavior, settings window, quit |
| `Ctrl+Alt+R` (configurable) | Toggle dock visibility (temporarily shows the dock even while hidden by a fullscreen app) |

Open the settings window from the dock's right-click menu ("Dock Settings") or by running `GoliDeck.exe --settings`. Changes apply live and are saved shortly after. While the settings window is open, the dock stays visible even if auto-hide is enabled.

- With **Lock Items** enabled, hold **Ctrl** while right-clicking to remove an item from the dock or a group, move it from a group to the dock, or undo/redo a dock edit. Release Ctrl once the menu opens. You can still edit items in Settings.
- Press **Esc** during a dock item drag to cancel. Right-click the dock for **Undo Dock Item Change** or **Redo Dock Item Change** after adding, removing, reordering or grouping registrations. GoliDeck keeps up to 16 saved dock changes within an estimated 1 MiB shared budget. A new edit discards redo. Oversized changes, restarts or changing the item list elsewhere (including previews and fetched web titles) clear history. File copies, moves and recycling are never included.
- **Items → Target → Check path** runs on demand without launching or changing anything. For a missing `.exe` under `%ProgramFiles%`, GoliDeck may show an **unverified** same-name entry under that root from machine-wide Windows App Paths. This is not proof of identity. The check does not inspect `.lnk` contents, resolve bare program names or check UNC or `shell:` targets. Check disconnected drives and the publisher first, then choose a replacement manually and review its arguments and working folder.
- Use the **Open Folder** button in a folder stack's popup to open the folder shown there in Explorer. It is also there when the folder is empty. See [Folder Stacks](#folder-stacks) for views, sorting, search and subfolders.
- In **Icons → Item Labels**, choose **On hover** (default), **Always show**, or **Never show**. Existing settings are preserved. On horizontal docks, long always-visible names are shortened to fit the icon spacing.
- To open dropped files or URLs with an app or to specify a custom browser, use an `.exe`, a `.com`, or a `.lnk` pointing directly to one. GoliDeck does not pass these arguments to command hosts such as PowerShell and `cmd.exe`, batch files, or unresolved shortcuts. Ordinary shortcut clicks are unaffected.
- **Keyboard Shortcut** items press keys together when clicked. Join them with `+`, as in `Win+Shift+C`, up to eight keys including modifiers. Common Windows shortcuts and the PowerToys defaults can be picked from a list; if you changed a shortcut in PowerToys, enter the same keys here.
  - Letters, digits, signs, `F1`–`F24` and names such as `Up`, `PageDown`, `PrintScreen` or `MediaPlayPause` work. Signs follow the current keyboard layout. For any other key, enter its hexadecimal virtual-key code, such as `0xC0`. Write `RCtrl` or `RAlt` for the right-hand key.
  - The keys go to the app you were using. Windows does not deliver them while an app that runs as administrator has the focus, and never accepts `Ctrl+Alt+Delete` this way.
- If a shortcut cannot accept a drop or a stack's folder is unavailable, GoliDeck displays the reason when you drop the file.
- Missing page titles are retried after 24 hours, even when the favicon is already cached. Automatic retries leave custom titles alone.
- Page and icon downloads use a WinHTTP feature available since Windows 10 version 21H1. If the destination IP cannot be pinned, GoliDeck skips the download. You can still open saved URLs.

### Decks

A deck is a set of items on the dock. With separate decks for, say, work and development, one dock serves both. Settings from older versions appear as a single deck, and nothing looks or behaves differently until you add a second one.

![One dock showing the decks Work, Development and Media in turn](assets/readme/decks-en.webp)

*The same dock with three decks. From the top: Work, Development and Media. The two items on the left and Settings on the right are shared by all decks*

- **Create and manage** decks in **Settings → Decks** (right-click → **Decks → Manage Decks**): create, duplicate, rename, reorder and delete. The last deck cannot be deleted. Deleting a deck also removes the items that only it has. The confirmation shows how many, and how many widgets lose their destination. Files and programs are never deleted. **Undo** in the settings window restores the deck until that window is closed.
- **Switch** with right-click → **Decks**, `Shift`+wheel over the dock, a deck widget, or hotkeys for the previous, next or a specific deck (not assigned by default). The settings window tells you when a hotkey is already used by something else or refused by Windows.
- **Shared items**: right-click an item and choose **Shown On → Start of all decks** or **End of all decks** to show it in the same place on every deck. It is one item, so an edit applies to all decks. **This deck only** moves it back into the deck on screen. This is separate from scroll boundaries, which pin items while the dock scrolls.
- **Move and copy** items to another deck with **Shown On** in the right-click menu or on the **Items** tab. A copy, including the contents of a group, can be edited independently.
- Position, background and behavior of the dock are the same for all decks. The dock starts with the deck that was shown last, and remembers the scroll position of each deck until it quits.
- Switching never rewrites `config.toml` and uses no undo steps.

Choose the transition in **Decks → Transition**. Each scope remembers its own motion and duration (100–600 ms). The preview uses sample icons and does not switch the real dock.

| Transition scope | What moves | Motions (default in bold) |
| --- | --- | --- |
| Deck items only (default) | Only the items of the deck. Shared items and the background stay still | **Slide** (220 ms), Crossfade, Zoom, Wave, Flip, Card Stack, None |
| Entire dock | Everything including the background. Turn off **Include shared items** to leave them out while it moves | **Revolver** (320 ms), Slide, Crossfade, Zoom, Lift, Carousel, None |

Decks change at once with **None**, in Lightweight Mode, while the dock is hidden, and when animation effects are turned off in Windows.

### Widgets

Widgets are live tiles on the dock. Add them under **Settings → Widgets**, which shows every widget with a preview, or with right-click → **Add Item → Widget**. They can be in a deck, among the shared items or in a group, and the same one can be added several times with different options.

![Panels that open from widgets: Sound, Now Playing, System, Weather, Calendar and To-Do](assets/readme/widgets-en.webp)

*Some of the panels. Top: Sound, Now Playing, System. Bottom: Weather, Calendar, To-Do*

| Category | With a panel or live values | One click |
| --- | --- | --- |
| Clock & Calendar | Clock, Analog Clock, Date, Calendar, This Week, World Clock, Day / Month / Year Progress | |
| Volume & Microphone | Volume, Volume Mixer, Microphone | Volume Up, Volume Down (1–20% per click, 5% by default), Mute Sound, Mute Microphone |
| Media | Now Playing | Play / Pause, Previous Track, Next Track, Stop Playback |
| PC Status | PC Overview, CPU, Memory, GPU, Network Speed, Storage, Battery | Task Manager |
| Display & Network | Quick Settings, Brightness, Display Controls | Dark Mode, Wi-Fi, Bluetooth, Keep Screen On |
| Tools | Weather, Timer, Stopwatch, Pomodoro, To-Do List, Memo | Clipboard History, Emoji & Symbols, Windows Search |
| Decks | | Previous Deck, Next Deck, Go to Deck, Deck List |
| Window | | Minimize Window, Maximize / Restore, Always on Top, Snap Left, Snap Right |
| Desktop | | Show Desktop, Task View, Screen Snip (Windows 10 version 1809 or later), Notifications |

- **Panels**: click a tile to open its panel beside the dock. The sound panel has the volume of the PC and of each app, mute, and the playback device. Click the tile again, click elsewhere or press **Esc** to close it. The gear opens the matching page of Windows Settings if you need more.
- **Mouse wheel**: over a Volume, Microphone or Brightness tile, the wheel changes the value directly. Over other items it works as before.
- **Look**: tiles are clear liquid glass by default. **Settings → Widgets → Look of All Widgets** changes them to colored tiles or none, and sets the glass color (automatic, white, black or any other), opacity, corners, the color of text and signs, and the opacity of the panels. Panels take the glass color, too.
- **Look of a single widget**: click it in the list at the top of the Widgets tab and turn on **Own look for this widget**. Shape, color, opacity, border and shadow then belong to it alone. Its size and content stay the same.
- **Blur**: when Windows cannot blur the background (transparency effects off, or Lightweight Mode), the automatic opacity is higher so that tiles stay readable. **Bend the Desktop** blurs and refracts what is behind the tiles even with transparency effects off. It is off by default, uses more CPU, and reads the dock area into memory only. While it is on, supported screenshots and screen sharing omit the dock.
- **Small tiles**: wide tiles can be made square, and on a dock at the left or right edge they always are.
- A widget acts only when you click it or turn the wheel over it. Adding, editing, searching, reordering, switching decks or starting GoliDeck never runs it. It does not accept dropped files.
- Window widgets act on the window you used right before the dock. Windows does not allow this for windows of apps that run as administrator. If a widget could not do its work, the dock briefly says why.
- Volume and microphone widgets control the default devices of Windows. The mute button of a meeting app is separate.
- **Brightness** works on laptop screens and on external monitors that support DDC/CI. **Wi-Fi** and **Bluetooth** need such an adapter in the PC. A control that this PC does not have is shown as unavailable.
- **Dark Mode** switches apps and the taskbar together. A second click restores what was there before, also a mix of light and dark.
- **Weather** asks [Open-Meteo](https://open-meteo.com/) every 30 minutes while the widget is on the dock. Only the rounded coordinates of the city you chose from the list are sent; your location is not read. No account is needed. Without this widget there is no such request.
- **Memo** and **To-Do List** are saved as plain text in `notes.toml` in the data folder. A running timer, stopwatch or Pomodoro ends with GoliDeck.
- **Go to Deck** keeps its destination when that deck is renamed or moved. If the deck is deleted, the widget stops working until you choose another one with **Edit Widget**.

### Folder Stacks

![A group as a fan, a folder stack as a grid, and a search in a stack](assets/readme/stacks-en.webp)

*From the left: a group (fan), a folder stack (grid), and a search by name in the stack*

Each stack has its own settings under **Items**. Existing stacks keep their look and behavior: Auto view, folders first, by name, all entries, and subfolders open in Explorer.

| Setting | Choices (default first) |
| --- | --- |
| View style | Auto (fan up to 10 entries, then grid) / Fan / Grid / List |
| Show in stack | Files and folders / Files only / Folders only |
| File extensions | Empty = all. `PDF`, `xlsx` and `.png` all work, in any case, separated by commas or spaces. Folders are not affected |
| Sort by | Name / Date modified / Type / Size, ascending or descending |
| Folders first | On / Off, independent of the sort order |
| Click on a subfolder | Open as usual / Browse in the stack |
| List columns | Date modified and size, both off. The total size of a folder is not calculated |

- **Search**: press **Ctrl+F** or the search button in an open stack and type part of a name. Only the folder on screen is searched. Use the arrow keys and **Enter** to open. **Esc** first belongs to the IME, then ends the search, then closes the stack. Results are shown as a list, and the text is never saved.
- **Browse in the stack**: a subfolder replaces the contents of the popup. Go back with **Alt+Left** or **Back**, or click a parent in the breadcrumbs. Selection, scroll position and search come back with the folder. A stack always opens at its registered folder and never goes above it. Links and junctions to folders open in Explorer.
- Files dropped on the stack icon always go to the registered folder, whatever the popup shows.
- Sorting and searching cover the whole folder. 150 entries are shown at first; **Show More** or scrolling with the arrow keys continues. Reading stops at 100,000 entries or after 15 seconds. The popup then says that only a part is shown and offers **Try Again** and **Open Folder**.
- Long names keep their end and extension. Point at a shortened name to see all of it.
- The miniature preview on the dock shows the first 9 entries by the saved settings. Searching and browsing do not change it.
- Entries marked offline or recall-on-access/open use a generic icon without reading the file. Slow folders are read in the background, so the dock stays usable.
- If notifications stop after a drive disconnects, reconnect and reopen the stack, or press **F5** in the popup. GoliDeck retries the missing watch for that folder only, subject to the existing watch limit.

### Automatic Shortcut Resolution

Add a regular `.lnk` or web `.url` to the dock or a group. **Once the direct target is saved, check it in Items and test the launcher. You can then delete the desktop shortcut.** Keep the application, document or folder itself. Direct registrations do not inherit Windows link tracking.

Choose a policy for new items in **General → Automatic Shortcut Resolution** (`shortcut_mode` under `[settings]`). First-run RocketDock migration uses Automatic; later imports use the selected policy and keep custom names and icons. Dynamic folder stacks are not converted.

- **Automatic (Recommended)** `automatic`: store the destination, arguments, working folder, window state and elevation flag without copying ordinary shortcuts. For Installer links, special launch data or download protection, try a managed copy. If copying fails or the source is damaged or unavailable, keep the original reference. Check the method and reason in the item editor. **Do not delete a referenced original.**
- **Resolve Shortcut Target** `resolve`: stop and explain if direct registration cannot preserve the launch behavior.
- **Copy Shortcut** `copy`: save a local link under `shortcuts\` in the data folder. GoliDeck refuses to copy a `.lnk` that relies solely on a relative path because moving it could change its destination. A copy can still depend on intermediate links or an installed application.
- **Reference Original Shortcut** `reference`: keep pointing to the source file.

If the shortcut file itself is on a network share, GoliDeck skips inspection and copying. Automatic keeps the original reference. A local shortcut that points to a shared file or folder can still register its UNC destination directly.

Dropped or picked filenames such as `%OS%.lnk` are literal. Typed paths still expand `%variables%`. Direct registration also supports recognized AppsFolder entries without arguments, selected Windows shell locations and numeric Steam game links. AppsFolder links with arguments are not converted because Explorer cannot pass those arguments on fallback.

Existing registrations never change on upgrade. Use **Items → Resolve Shortcut Target** for one, or **General → Convert existing shortcuts** to review targets, arguments and failures, including group members. **Back up and convert** writes a `.bak` before changing eligible items. Keep previews, profiles and backups private: they can include sensitive arguments.

Standalone icon images are saved under `icons\` when possible. EXE/DLL resource icons retain their path and index. Undo and recovery can still need managed files, so GoliDeck does not delete them automatically. Before manual cleanup, close both processes and back up the whole profile including history. Remove only copies no longer needed by any restore point.

### Settings Window

The settings window is organized into seven tabs (switching to a two-column layout when widened), with a search bar at the top to jump directly to any setting:

| Widgets | Decks |
| --- | --- |
| [![Widgets tab of the settings window](assets/readme/settings-widgets-en.webp)](assets/readme/settings-widgets-en.webp) | [![Decks tab of the settings window](assets/readme/settings-decks-en.webp)](assets/readme/settings-decks-en.webp) |
| **Icons** | **Dock** |
| [![Icons tab of the settings window](assets/readme/settings-icons-en.webp)](assets/readme/settings-icons-en.webp) | [![Dock tab of the settings window](assets/readme/settings-dock-en.webp)](assets/readme/settings-dock-en.webp) |

*Click a picture to enlarge it*

| Tab | Contents |
| --- | --- |
| Items | Item list (drag to reorder or drag into a group), add/duplicate/remove, lock items on dock, edit item properties and per-item appearance |
| Decks | Create, duplicate, rename, reorder and delete decks, wheel and hotkeys for switching, deck name display, transition scope, motion and duration with a preview |
| Widgets | A gallery of all widgets with previews, categories and search; the look of all widgets (glass color, opacity, corners, text color, panels); and the options and own look of the selected widget |
| Icons | Size, spacing, opacity, hover zoom and glow, labels, shared icon styling, click and stack/group animations, add/remove/reorder animations |
| Running | Running-app indicators, window actions, minimized-window display, and the window list. Both features start off |
| Dock | Monitor and screen edge, visible item count and scrolling, background (glass / skin / none), theme and reflection, z-order / auto-hide / hotkey, fullscreen behavior |
| General | Language (Match Windows / English / Japanese / Simplified Chinese / Korean / Turkish), settings theme (light/dark/system, optional translucent backdrop on Windows 11 22H2+), start with Windows, lightweight mode, RocketDock import, config folder, licenses |

Under **Items → Appearance**, turn on **Customize icon image** and leave **Customize icon background** off to recolor one icon while keeping its background in sync with **Icons → Shared Icon Look**. You can also override just the background. Existing per-item styles keep both switches on.

**Dock → Background → Live refraction** (off by default, Windows 10 version 2004 or later) bends moving windows and video along the glass rim. Select **Glass (default)** with **Blur** or **Acrylic** and turn off Lightweight mode. It works independently of Windows transparency effects.

**Icons → Shared Icon Look → Live icon refraction** (off by default) bends the scene at each icon's rim and adds a moving reflection on hover. Select a background shape, set its opacity below 100%, and enable **Glass finish** and **Background blur**. Override it per item under **Items → Appearance**. It works even with no dock background.

Both options require Windows 10 version 2004 or later and pause in Lightweight mode. While fully visible, the dock samples the rectangle enclosing the enabled background and icon plates into memory, normally checking for changes every 50 ms. Nothing is saved or transmitted. Moving backgrounds use more CPU. To prevent visual feedback, the dock is omitted from supported screenshots and screen sharing while either effect is active. If sampling fails, normal rendering is used.

### Configuration & Portable Mode

- **Standard mode:** Stored in `%APPDATA%\GoliDeck` (`config.toml`, `icons\`, `shortcuts\`, `skins\`, `golideck.log`, `state.toml` with the deck shown last, `notes.toml` with the memo and to-do list, `iconlib.toml`, and `cache\`)
- **Portable mode:** Place an empty file named `portable` next to `GoliDeck.exe` (pre-included in the Portable ZIP release) to store all configuration and caches in the executable's directory
- Relative paths in item targets and icon paths resolve relative to this data directory
- **General → Migration & Config Files → Back up saved settings** writes a numbered `.bak` or reuses the most recent identical backup. **Restore previous settings** offers a full configuration from automatic history. Existing bytes are backed up to `.bak` first. A change during confirmation cancels the restore.
- **Browse automatic backups** shows up to five slots with modification time (UTC), size, dock item count and icon size. Invalid and identical snapshots cannot be selected. Resolve unsaved edits first. Do not edit the snapshot header.
- When `config.toml.no-history` stops rotation, older snapshots may no longer be the preceding version. For a healthy current file, use **Browse automatic backups** instead of **Restore previous settings**. Missing or damaged files still qualify for recovery at startup.
- **General → Licenses → Preview diagnostics** shows a local snapshot of display and settings state. Review it before copying. Nothing is sent automatically.
- If `config.toml` is missing, empty or malformed at startup, GoliDeck offers a readable automatic backup when available. Only restore trusted settings: they may contain commands and URLs. Without a restore, missing files follow first-run setup. For unreadable files, GoliDeck attempts a `.bad` copy and pauses automatic saving until repaired or moved. Unsaved edits can be discarded on reload or used to overwrite after a backup.
- Ordinary saves that change an existing configuration keep its previous TOML in `config.toml.previous` and the first pre-change copy per UTC day in one of three rotating `config.toml.daily.0`–`.2` slots (day number modulo three). A staged `.pending` copy is also checked after interruptions. Snapshots start with a management comment. Create an empty `config.toml.no-history` to stop rotation. Files that would change on reserialization (including comments, unknown keys and legacy formats) are separately preserved in `.bak`. Numbered `.bak` and `.bad` files are not automatically deleted.
- If saving fails, check free space, permissions and conflicting history filenames. Before a manual restore, update or migration, close both processes and back up both source and destination. Copy a trusted `.bak` to `config.toml` to restore manually. For migration also copy `icons\`, `skins\`, `iconlib.toml`, `notes.toml`, any needed library icon cache, skins by the executable and external assets. These are **not** in TOML history. Review configuration, backups, logs and `--fs-check` output for private information before sharing.
- Concurrent dock and Settings edits to separate sections (such as item order and icon size) are merged automatically. If edits to the same section conflict, Settings offers the same choice; the dock cancels the operation and displays a warning.
- Importing RocketDock settings backs up an existing `config.toml` as `config.toml.bak` (or `.bak.1`, etc.) before replacing it. With automatic history enabled, **Restore previous settings** can immediately undo an import or confirmed conflict overwrite that changed a readable configuration.
- Place RocketDock-compatible skins in `%APPDATA%\GoliDeck\skins\<skin-name>\` (or `skins\<skin-name>\` next to `GoliDeck.exe`)

### Offline migration (source tree only)

Close the dock and Settings. Use only stable, private, trusted local directories; destination parents must already exist. Preview each command first, then repeat it with `-Apply` to create a **new** directory. Never overwrite a live profile.

```powershell
.\scripts\transfer-profile.ps1 Backup "$env:APPDATA\GoliDeck" D:\DeckBackup
# After applying the backup, on the destination PC:
.\scripts\transfer-profile.ps1 Restore D:\DeckBackup C:\RestoredDeck
```

The script copies `config.toml`, optional `iconlib.toml` and `notes.toml`, managed copies in `shortcuts`, and supported images and INI files in `icons` and `skins`. Use `-ConfigOnly` for just `config.toml`. Back up external assets, referenced originals and any required cache separately. Check the preview for omissions. A SHA-256 manifest checks integrity, not authorship, TOML semantics or image validity. No registration is launched or rewritten. Reparse/offline entries are rejected; limits are 8 levels, 4,096 visited entries, 64 MiB per file and 256 MiB total. Verify the new directory before switching profiles. Keep the original separately for rollback. For a portable setup, add the trusted application and `portable` marker separately.

### Show Desktop

With **Layering** set to **Always on bottom**, Show desktop (`Win+D` or the end of the taskbar) also covers the dock. Turn on **Settings → Dock → Show & Hide → Stay visible on Show desktop** to bring the dock to the front for that time. It goes back to the bottom when the windows return or a new one opens. This option is off by default.

### Fullscreen Behavior

Choose what the dock does while a normal foreground window covers its entire monitor (excluding maximized windows with a title bar) in **Settings → Dock → Fullscreen** or from the right-click menu. Small always-on-top windows and click-through overlays are ignored.

- **Hide** (default): hides the dock.
- **Show on another monitor**: temporarily moves the dock to a monitor without a fullscreen window and returns it afterwards. Pick the destination under **Monitor during fullscreen**; **Automatic** prefers the primary monitor. If the chosen monitor is unavailable, another free one is used, and with none free the dock is hidden. The dock's configured monitor is not changed.
- **Keep showing**: does nothing.

Apps such as wallpaper utilities can be added to the exclusion list on the same card (by selecting a running process, browsing an `.exe`, or typing a process name/path).

## Installation & Migrating from RocketDock

1. If you use RocketDock, exit it and disable RocketDock's "Run at Startup" option (both default to the `Ctrl+Alt+R` toggle hotkey)
2. Download and run `GoliDeck-Setup-<version>.exe` from [Releases](https://github.com/enegoli/GoliDeck/releases/latest)
   - Or extract `GoliDeck-<version>-portable-x64.zip` anywhere, launch `GoliDeck.exe`, and optionally enable "Start with Windows" in Settings → General

## Installer & Portable Packaging

The installer performs a per-user installation to `%LOCALAPPDATA%\Programs\GoliDeck` without administrator privileges. Installer language automatically follows Windows UI language (English / Japanese / Simplified Chinese / Korean / Turkish).

- Creates a **`GoliDeck` folder in the Start Menu** containing **GoliDeck** and **GoliDeck Settings** (desktop shortcut is optional)
- Optional "Start GoliDeck when Windows starts" task (synced with the same toggle in Settings)
- Installs `LICENSE.txt` and `THIRD-PARTY-LICENSES.txt` alongside `GoliDeck.exe` (also accessible from Settings → General)
- On upgrade, gracefully closes any running GoliDeck instance, cleans up legacy top-level Start Menu shortcuts if present, updates files, and restarts the dock
- The installer stops an upgrade or uninstall if the dock or Settings window is still detected after the close request. Resolve pending edits or conflicts and close both windows before retrying. See [verification scope and remaining manual checks (Japanese)](docs/quality-2026-12-13.ja.md).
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

Both builders check the executable's PE header for x64, even with `-SkipBuild`. The portable builder packages only four named files in a fresh staging directory and verifies the ZIP before publishing it locally. Neither the architecture check nor SHA-256 proves publisher identity.

## Building & Verification

Prerequisites: **Rust** (`rustup`) and **Visual Studio** "Desktop development with C++" workload (MSVC toolchain + Windows SDK).

```powershell
# Release build (default: target\release\GoliDeck.exe)
cargo build --locked --release

# Run workspace tests
cargo test --locked --workspace

# Development: locked workspace tests, required regression results and strict Clippy
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/security-harness.ps1 -Quick

# CI and release candidates: Windows integration, release build, PE check, rendering and ZIP
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/security-harness.ps1 -Deep

# Settings soak (requires a local Windows desktop with OpenGL)
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/settings-soak.ps1 -Cycles 30

# Use a running test dock's PID and a new CSV. Choose 24, 72 or 168 hours.
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/dock-soak.ps1 -ProcessId 1234 -Hours 24 -OutputPath .\dock-24h.csv
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/summarize-soak.ps1 -Path .\dock-24h.csv
```

For releases, match CI's Windows 2025 and Rust `1.100.1-x86_64-pc-windows-msvc`. Record `git rev-parse HEAD` from a clean checkout, `rustc -Vv`, MSVC and Windows SDK versions. Run `-Deep` and build packages without `-SkipBuild`, which can reuse stale files. Publish the adjacent `.sha256` files (package and bundled EXE hashes) with the source commit. Compare each file with `Get-FileHash -Algorithm SHA256 <file>`. Matching hashes alone prove neither origin nor reproducibility. **General → View official releases** opens the project's releases page on request; GoliDeck does not download or install updates.

For a long run, keep the machine awake. A zero exit status and `final=1` indicate sampling completed. The CSV tracks `missed_samples` and `max_gap_ms`. A missed sampling slot, a gap of at least two intervals, or finishing at least one interval late fails the run and preserves the partial CSV. `scripts/settings-soak.ps1 -CheckSampler` runs a short sampler check against an isolated settings window.

The summary checks the new CSV format, reports median, maximum and delta, and derives interval CPU use (100% = one core). Compare private bytes, total working set, handles, threads, GDI and USER objects at equivalent idle points after repeated operations. Process I/O is not physical disk traffic. Measure private working set, GPU, disk and wakeups separately with Task Manager or WPR.

Missing or ignored required tests fail the run. `-RenderSmoke` compares resting and hovered label states on all four edges in a temporary portable instance. Without flags, the harness includes the release build and PE check but skips rendering. Outside `-Quick`, it also runs `cargo-audit` if installed.

[Windows CI](.github/workflows/quality.yml) runs `-Deep` for pull requests and pushes to `main`. This includes `-RenderSmoke`, synthetic transfer and sampler checks, and ten offline Windows tests: forced termination of an isolated test writer, COM lifetime, folder watch recovery, WIC, icons on network shares, shortcut parsing, checks on drop targets, window messaging, WinHTTP setup without sending a request, and text decoding. It builds a temporary portable ZIP without replacing release artifacts and checks its file list, empty marker, license notices and executable SHA-256. Check the actual distribution archive with `scripts/verify-portable.ps1 -Zip <zip> -Exe <verified-exe>`. Separately, `scripts/test-installer.ps1 -Exe <verified-exe>` requires Inno Setup 6 and checks an isolated build and its hashes, not installation.

The separate settings soak resizes an isolated debug settings window and sends scroll input, checking frame widths, config preservation and clean exit. Growth of more than 128 MiB private memory or 128 handles between warmup and shutdown fails the test. This catches large changes, not all leaks or long-running dock issues. The [GoliDeck project skill](.cursor/skills/golideck-quality/SKILL.md) documents independent review and manual checks in Japanese.

Security & runtime hardening:
- The C runtime is statically linked (`.cargo\config.toml`) and DLL resolution is restricted to `System32` (`/DEPENDENTLOADFLAG:0x800` in `build.rs`), preventing DLL hijacking from the executable's directory. The first thing `main` does is apply the same limit to every DLL that Windows loads by name later (`SetDefaultDllDirectories`). Shell extensions still find the DLLs next to them, but not ones found only through `PATH`
- `scripts\security-harness.ps1` audits the compiled `GoliDeck.exe` PE Import Address Table against `security\allowed-imports.txt` and enforces static rules in `crates/golideck-core/tests/security_guard.rs`

App icon assets live in `assets\golideck.svg` (40 px+) and `assets\golideck-small.svg` (32 px and below). Run `assets\make-icon.ps1` (uses headless Microsoft Edge) to regenerate `assets\golideck.ico`, which `build.rs` embeds into the binary.

Developer command-line arguments:

| Argument | Description |
| --- | --- |
| `--settings [--item N]` | Open settings window (optionally selecting 0-based item `N`) |
| `--settings --page <tab>` | Open settings at a specific tab (`items` / `decks` / `icons` / `running` / `dock` / `general`) |
| `--settings --new <web\|command\|keys\|widget\|group\|shortcut> --at N` | Open the new-item dialog at position `N` |
| `--settings --deck <id>` | Open settings with that deck selected for editing (the ID is in `[[decks.list]]` of `config.toml`) |
| `--import-rocketdock` | Re-import RocketDock settings into `config.toml` |
| `--render-test out.png [0..1] [top\|bottom\|left\|right]` | Render a dock frame to PNG |
| `--stack-test out.png N [top\|bottom\|left\|right] [--path a\b] [--search text]` | Render stack item `N` open to PNG, optionally in a subfolder or while searching |
| `--fs-check out.txt` | Write fullscreen detection diagnostics for each monitor |

## Differences from RocketDock (Not Implemented)

- Third-party Docklet plugins (Stacks Docklet functionality is built in as Stacks)
- Removing windows from the Windows taskbar or hiding them outside the standard minimize behavior

## Feedback & Bug Reports

Found a bug or have a feature idea? Please open an issue on [GitHub Issues](https://github.com/enegoli/GoliDeck/issues) using the Bug Report or Feature Request template (both English and Japanese are welcome).

## License

GoliDeck is licensed under the [MIT License](LICENSE) (Copyright (c) 2026 enegolin).

- **Third-party crates:** License notices for Rust crates linked into `GoliDeck.exe` are collected by `installer\third-party-licenses.ps1` and shipped as `THIRD-PARTY-LICENSES.txt`.
- **Icon library:** Icons chosen in the built-in icon picker are downloaded on demand from the Iconify API (`api.iconify.design`) and remain subject to each icon set's license (Lucide: ISC, Material Symbols: Apache 2.0, Tabler Icons: MIT, Fluent UI System Icons: MIT, Simple Icons: CC0 1.0). Brand logos in Simple Icons are trademarks of their respective owners.
- **Weather data:** The Weather widget uses data by [Open-Meteo.com](https://open-meteo.com/), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
- **Trademarks:** GoliDeck is an independent open-source project and is not affiliated with RocketDock or Punk Labs. All product names and trademarks belong to their respective owners.
