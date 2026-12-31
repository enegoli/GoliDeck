//! Core state structures of [`Dock`], initialization, config application, and icon building.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteTextFormat,
};
use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOPMOST, KillTimer, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetTimer, SetWindowPos,
};
use windows::core::{HSTRING, w};

use super::animation::display_frame_interval;
use super::frame_layout::{FrameLayout, ScrollDir, ScrollHold, matching_ids};
use super::gfx::{Bitmap, Bmp, Gfx, Mask, Surface};
use super::skin::Skin;
use super::tiles::Tile;
use super::undo::{ItemChange, ItemHistory};
use super::decks::{DeckState, LastDeck};
use super::{
    HOTKEY_TOGGLE, TIMER_FULLSCREEN, TIMER_POLL, TIMER_RECYCLE, TIMER_WEB_RETRY, dragdrop, glass,
    hotkey, shapes, stack,
};
use crate::config::{
    Config, ConfigFile, DeckView, Edge, IconStyle, Item, ItemKind, Layering, SaveError,
    SharedPlace, StackPreview, ZoomEffect,
};
use crate::images::ImageLoader;
use crate::live::Hub;
use crate::live::desk::Desk;
use crate::monitors::{self, Monitor};

pub(crate) struct IconRes {
    pub(crate) key: String,
    pub(crate) small: Option<Bmp>,
    pub(crate) large: Option<Bmp>,
    pub(crate) alt_small: Option<Bmp>,
    pub(crate) alt_large: Option<Bmp>,
    /// Preview of a folder stack: a worker is making a new one.
    pub(crate) stale: bool,
    /// Target of the folder stack whose preview this is ("" for any other icon).
    folder: String,
    /// The widget it shows. Its picture is as wide as the tile and is drawn as it is.
    pub(crate) tile: Option<Tile>,
}

impl IconRes {
    pub(super) fn tile(key: String, small: Option<Bmp>, large: Option<Bmp>, tile: Tile) -> Self {
        IconRes {
            key,
            small,
            large,
            alt_small: None,
            alt_large: None,
            stale: false,
            folder: String::new(),
            tile: Some(tile),
        }
    }

    /// Width of the picture in icon sizes.
    pub(crate) fn aspect(&self) -> f32 {
        self.tile.as_ref().map_or(1.0, |t| t.scene.w / t.scene.h)
    }

    /// The picture for drawing at `px`. The small one was made for the `rest` size of the
    /// dock, the large one for its zoom.
    pub(crate) fn picture(&self, px: f32, rest: f32) -> Option<&Bmp> {
        Self::pick(&self.small, &self.large, px, rest)
    }

    /// The same for the second state (a full recycle bin), if it has a picture.
    pub(crate) fn other_picture(&self, px: f32, rest: f32) -> Option<&Bmp> {
        Self::pick(&self.alt_small, &self.alt_large, px, rest)
    }

    fn pick<'a>(small: &'a Option<Bmp>, large: &'a Option<Bmp>, px: f32, rest: f32) -> Option<&'a Bmp> {
        let (first, second) = if px - rest < 0.5 { (small, large) } else { (large, small) };
        first.as_ref().or(second.as_ref())
    }
}

/// What the miniature preview of a container depends on besides its contents.
#[derive(Clone)]
pub(crate) struct MiniLook {
    size: f32,
    zoom: f32,
    scale: f32,
    dark: bool,
    common: IconStyle,
}

/// The picture of an item before its style is applied (library icons get the style's color).
fn picture(
    loader: &ImageLoader,
    item: &Item,
    alt: bool,
    px: u32,
    common: &IconStyle,
) -> Option<IWICBitmapSource> {
    if item.kind.is_divider() {
        return None;
    }
    let image = item.custom_image().unwrap_or(common);
    loader.load_first(&ImageLoader::item_specs(item, alt), px, &image.color)
}

fn plain_bitmap(loader: &ImageLoader, src: &IWICBitmapSource, px: f32) -> Option<Bitmap> {
    let wic = loader.scaled(src, px.round().max(1.0) as u32).ok()?;
    Bitmap::from_wic(&wic)
}

/// An item as it looks on the dock (shape, plate, colors...).
pub(crate) fn styled_icon(
    loader: &ImageLoader,
    item: &Item,
    common: &IconStyle,
    px: f32,
    scale: f32,
) -> Option<Bitmap> {
    let style = item.style_or(common);
    let pic = picture(loader, item, false, px.max(64.0) as u32, common)
        .and_then(|src| plain_bitmap(loader, &src, px));
    if style.is_plain() {
        return pic;
    }
    let n = px.round().max(1.0) as u32;
    Some(shapes::compose_icon(pic.as_ref(), &style, n, scale))
}

/// Small versions of the contents on a plate, like a folder on a phone: at the base and
/// (if there is one) the magnified size.
pub(crate) fn mini_icon(
    loader: &ImageLoader,
    item: &Item,
    contents: &[stack::Entry],
    look: &MiniLook,
) -> (Option<Bitmap>, Option<Bitmap>) {
    let style = item.style_or(&look.common);
    let make = |px: f32| {
        let small = (px * 0.34).round().max(8.0);
        let pics: Vec<Bitmap> = contents
            .iter()
            .filter_map(|entry| {
                let px = small.max(32.0) as u32;
                let src = picture(loader, &entry.picture(), false, px, &look.common)?;
                plain_bitmap(loader, &src, small)
            })
            .collect();
        let preview = shapes::mini_preview(&pics, px.round().max(8.0) as u32, look.dark);
        if style.is_plain() {
            return preview;
        }
        let n = px.round().max(1.0) as u32;
        shapes::compose_icon(Some(&preview), &style, n, look.scale)
    };
    (Some(make(look.size)), (look.zoom > look.size).then(|| make(look.zoom)))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum SlotRef {
    Item(usize),
    Gap,
    /// A removed item shrinking away (index into `Dock::ghosts`).
    Ghost(usize),
    /// Transient group of minimized windows. Not a registered item.
    Minimized,
}

/// A removed item that is still drawn while it shrinks away.
pub(crate) struct Ghost {
    pub(crate) icon: Option<IconRes>,
    pub(crate) separator: bool,
    /// Width of what was there, in icon sizes.
    pub(crate) aspect: f32,
    /// Position in the slot order.
    pub(crate) at: usize,
    pub(crate) started: Instant,
}

/// Geometry derived from config + monitor.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Geom {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub edge: Edge,
    pub scale: f32,
    pub along_len: f32,
    pub thick: f32,
    pub size: f32,
    pub zoom_size: f32,
    pub spacing: f32,
    /// outside margins in px: left, far, right, near(edge side)
    pub out: [f32; 4],
    pub bg_thick: f32,
    pub edge_offset: f32,
    pub label_h: f32,
    pub label_max_w: f32,
}

pub(crate) struct Press {
    pub(crate) item: usize,
    pub(crate) x: i32,
    pub(crate) y: i32,
    /// The button of a widget that was pressed, if it was one.
    pub(super) spot: Option<usize>,
}

pub(crate) struct Drag {
    /// Index in `Config::items`.
    pub(crate) item: usize,
    /// Place among the other shown items.
    pub(crate) insert: usize,
    pub(crate) off: bool,
    /// Stack the item would be put into when released.
    pub(crate) onto: Option<usize>,
}

/// `Onto` has an index of `Config::items`, `Insert` a place among the shown items.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum DropAt {
    None,
    Onto(usize),
    Insert(usize),
}

/// Where new items go: `at` is a place among all items of the deck. It holds although
/// another deck may be shown by the time a file dialog closes.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Spot {
    pub(crate) deck: String,
    pub(crate) at: usize,
}

pub(crate) struct ExtDrag {
    pub(crate) data: Vec<dragdrop::Dropped>,
    pub(crate) at: DropAt,
    pub(crate) keys: u32,
    pub(crate) folder_probes: HashMap<String, Arc<OnceLock<bool>>>,
}

impl ExtDrag {
    /// Paths of the dropped files and folders (not links or apps).
    pub(crate) fn files(&self) -> Vec<String> {
        self.data
            .iter()
            .filter(|d| d.is_file())
            .map(|d| d.target.clone())
            .collect()
    }
}

pub(crate) enum Action {
    OpenSettings(Option<usize>),
    /// Opens a tab of the settings window.
    OpenPage(&'static str),
    /// Opens a list of the decks at this point of the screen.
    DeckMenu((i32, i32)),
    /// Opens the settings window with a new item of this kind, inserted at the spot.
    NewItem(ItemKind, Spot),
    PickFiles(Spot),
    PickFolder(Spot),
    /// Picks the folder of a new folder stack.
    PickStackFolder(Spot),
    Quit,
}

pub(crate) struct MenuReq {
    pub(crate) revision: u64,
    pub(super) edits: super::menu::MenuEdits,
    pub(crate) item: Option<usize>,
    pub(crate) spot: Spot,
    /// The ids of the decks in the order of the menu.
    pub(crate) decks: Vec<String>,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) monitors: Vec<Monitor>,
}

pub struct Dock {
    pub(crate) hwnd: HWND,
    pub(crate) cfg: Config,
    /// The id of the shown deck, and of the one that is on its way in.
    pub(crate) deck: String,
    /// The items of that deck. Everything that is drawn or clicked comes from here.
    pub(crate) view: DeckView,
    pub(super) deck_state: DeckState,
    pub(super) last_deck_change: Option<Instant>,
    /// One deck gives way to another one.
    pub(super) transition: Option<super::transition::Transition>,
    pub(super) notice: Option<super::notice::Notice>,
    /// The window that a pressed widget is meant for (None inside: there is none).
    pub(super) window_before: Option<Option<super::running::Window>>,
    /// The latest widget whose result was seen.
    pub(super) widget_shown: u64,
    /// What an offscreen dock would have asked of Windows.
    #[cfg(test)]
    pub(super) jobs: Vec<super::widgets::Job>,
    pub(crate) config_file: ConfigFile,
    pub(crate) item_revision: u64,
    pub(super) registration: Option<super::input::PendingRegistration>,
    pub(super) item_history: ItemHistory,
    pub(crate) gfx: Gfx,
    pub(crate) loader: ImageLoader,
    pub(crate) skin: Skin,
    pub(crate) skin_bmps: Option<(Option<Bmp>, Option<Bmp>)>,
    pub(crate) icons: Vec<Option<IconRes>>,
    pub(crate) text_format: Option<IDWriteTextFormat>,
    /// Rasterized labels: (text mask, width, height).
    pub(crate) label_cache: HashMap<usize, (Rc<Mask>, f32, f32)>,
    /// The monitor the dock is on: the configured one, or `refuge`.
    pub(crate) monitor: Option<Monitor>,
    /// Monitor the dock moved to while a fullscreen window covers the configured one.
    /// Never saved.
    pub(super) refuge: Option<String>,
    pub(crate) geom: Geom,
    pub(crate) layout: FrameLayout,

    // dynamic state
    pub(crate) mouse_along: f32,
    pub(super) mouse_cross: f32,
    pub(crate) hovering: bool,
    pub(crate) tracking_leave: bool,
    pub(crate) zoom: f32,
    pub(crate) reveal: f32,
    pub(crate) reveal_state: bool,
    pub(crate) edge_since: Option<Instant>,
    pub(crate) leave_since: Option<Instant>,
    pub(crate) popped: bool,
    pub(crate) last_update: Instant,
    pub(crate) window_visible: bool,
    pub(crate) needs_redraw: bool,
    pub(crate) full_present: bool,
    pub(crate) last_dirty: Option<RECT>,
    /// When the last frame was drawn.
    pub(super) last_render: Instant,
    pub(crate) press: Option<Press>,
    pub(crate) drag: Option<Drag>,
    pub(crate) ext_drag: Option<ExtDrag>,
    pub(crate) effects: HashMap<usize, Instant>,
    pub(crate) modal_open: bool,
    pub(crate) user_hidden: bool,
    pub(crate) fs_active: bool,
    pub(crate) fs_override: bool,
    /// Windows shows the desktop above all windows and the dock stays in front of it.
    pub(super) desktop_shown: bool,
    pub(super) desktop_marker: Option<super::desktop::Marker>,
    /// As far as known: asking Windows can take long, see `recycle`.
    pub(crate) recycle_full: bool,
    pub(super) recycle: super::recycle::Watcher,
    pub(crate) hotkey_registered: bool,
    /// The window of another program that last had the focus.
    pub(super) last_foreground: isize,
    pub(crate) reload_msg: u32,
    pub(crate) settings_msg: u32,
    pub(crate) deck_msg: u32,
    pub(crate) hotkey_msg: u32,
    pub(crate) taskbar_msg: u32,
    /// The settings window is open: the dock stays shown (and on top) while it is edited.
    pub(crate) settings_open: bool,
    /// Change notifications of the skin folders and of folder stacks.
    pub(crate) watches: Vec<crate::watch::DirWatch>,
    /// Watches signaled since the last debounce timer.
    pub(crate) watch_hits: Vec<crate::watch::WatchKind>,
    /// Sites whose title / icon is being fetched.
    pub(crate) web_pending: HashSet<String>,
    /// Stable identity of every item (follows it when items are added, removed, moved).
    pub(crate) ids: Vec<u64>,
    pub(crate) next_id: u64,
    /// Items growing in: id -> start.
    pub(crate) appear: HashMap<u64, Instant>,
    pub(crate) ghosts: Vec<Ghost>,
    /// Displayed position of every item from the start of the contents (glides to the target).
    pub(crate) content_pos: HashMap<u64, f32>,
    /// Some item is still gliding to its place.
    pub(crate) gliding: bool,
    /// The next config change adds items without the grow-in animation (they are dropped
    /// into a gap that is already open) / removes the item without a shrinking ghost.
    pub(crate) instant_change: bool,
    /// Scroll offset (px) along the dock and where it is heading.
    pub(crate) scroll: f32,
    pub(crate) scroll_target: f32,
    pub(crate) scroll_starting: bool,
    pub(crate) last_edge_scroll: Option<ScrollDir>,
    pub(crate) wheel_accum: i32,
    /// Active scroll button press (for click-and-hold repeat scrolling).
    pub(crate) scroll_hold: Option<ScrollHold>,
    /// Blur behind the glass background.
    pub(crate) backdrop: glass::Backdrop,
    pub(crate) live_glass: glass::refraction::LiveGlass,
    /// Don't sample stale screen coordinates while a display change settles.
    pub(crate) layout_pending: bool,
    /// Glass plates of icons drawn in the last frame that want the desktop blurred
    /// behind them (window coordinates).
    pub(crate) icon_blur: Vec<glass::BlurRegion>,
    /// Dark glass (from the theme setting or Windows).
    pub(crate) dark: bool,
    /// Pre-built glass background: (key, bitmap, padding).
    pub(crate) glass_bmp: Option<(String, Bmp, f32)>,
    /// Pre-built glow: (key, bitmap).
    pub(crate) glow_bmp: Option<(String, Bmp)>,
    /// Window opacity of the last presented frame (fade transitions).
    pub(crate) last_alpha: u8,
    pub(crate) frame_interval: Duration,
    /// test mode: render without a visible window
    pub(crate) offscreen: bool,

    // stack popup
    pub(crate) stack_hwnd: HWND,
    pub(crate) stack_surf: Surface,
    pub(crate) stack: Option<stack::Popup>,
    /// A popup playing its closing animation (no longer interactive).
    pub(crate) stack_closing: Option<stack::Popup>,
    pub(crate) stack_icons: HashMap<String, Option<Bmp>>,
    /// Reads folders and icons for stacks in the background.
    pub(super) stack_jobs: stack::Jobs,
    /// Edit control of an open search.
    pub(super) stack_field: Option<stack::Field>,
    /// Folders on other than fixed disks: a worker finds out whether they can be watched.
    pub(super) probing: Vec<std::path::PathBuf>,
    /// Values of the widgets, and what shows them.
    pub(super) tiles: super::tiles::Tiles,
    /// The open panel of a widget.
    pub(super) panel: Option<super::panel::Panel>,
    /// Shared running-window index. Empty and unhooked while both features are off.
    pub(super) running: super::running::Tracker,
    /// Transient minimized-window group icon. Never stored in Config.
    pub(crate) minimized_icon: Option<(u32, usize, Bmp)>,
    pub(crate) windows_hwnd: HWND,
    pub(super) window_list: Option<super::window_list::Picker>,
    /// Blur behind the window list. Kept hidden between openings.
    pub(super) windows_backdrop: Rc<RefCell<glass::Backdrop>>,
}

impl Dock {
    pub(crate) fn new(
        hwnd: HWND,
        cfg: Config,
        config_file: ConfigFile,
        offscreen: bool,
    ) -> windows::core::Result<Self> {
        let gfx = Gfx::new()?;
        let loader = ImageLoader::with_factory(gfx.wic.clone());
        let skin = Skin::load_for(&loader, &cfg.style);
        // An offscreen dock watches nothing and saves nothing.
        let (hub, desk) = if offscreen {
            (Hub::default(), Desk::default())
        } else {
            (Hub::new(hwnd), Desk::load(crate::paths::data_dir().join("notes.toml")))
        };
        let last = LastDeck::load(&config_file);
        let deck = last.choose(&cfg);
        let view = cfg.deck_view(&deck, cfg.decks.shows_shared());
        let mut d = Dock {
            hwnd,
            cfg,
            deck,
            view,
            deck_state: DeckState::new(last),
            last_deck_change: None,
            transition: None,
            notice: None,
            window_before: None,
            widget_shown: 0,
            #[cfg(test)]
            jobs: Vec::new(),
            config_file,
            item_revision: 0,
            registration: None,
            item_history: ItemHistory::default(),
            gfx,
            loader,
            skin,
            skin_bmps: None,
            icons: Vec::new(),
            text_format: None,
            label_cache: HashMap::new(),
            monitor: None,
            refuge: None,
            geom: Geom::default(),
            layout: FrameLayout::default(),
            mouse_along: 0.0,
            mouse_cross: 0.0,
            hovering: false,
            tracking_leave: false,
            zoom: 0.0,
            reveal: 0.0,
            reveal_state: false,
            edge_since: None,
            leave_since: None,
            popped: false,
            last_update: Instant::now(),
            window_visible: false,
            needs_redraw: true,
            full_present: true,
            last_dirty: None,
            last_render: Instant::now(),
            press: None,
            drag: None,
            ext_drag: None,
            effects: HashMap::new(),
            modal_open: false,
            user_hidden: false,
            fs_active: false,
            fs_override: false,
            desktop_shown: false,
            desktop_marker: None,
            recycle_full: false,
            recycle: super::recycle::Watcher::default(),
            hotkey_registered: false,
            last_foreground: unsafe { GetForegroundWindow() }.0 as isize,
            reload_msg: crate::ipc::reload_message(),
            settings_msg: crate::ipc::settings_message(),
            deck_msg: crate::ipc::deck_message(),
            hotkey_msg: crate::ipc::hotkey_message(),
            taskbar_msg: unsafe {
                windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(w!(
                    "TaskbarCreated"
                ))
            },
            settings_open: false,
            watches: Vec::new(),
            watch_hits: Vec::new(),
            web_pending: HashSet::new(),
            ids: Vec::new(),
            next_id: 1,
            appear: HashMap::new(),
            ghosts: Vec::new(),
            content_pos: HashMap::new(),
            gliding: false,
            instant_change: false,
            scroll: 0.0,
            scroll_target: 0.0,
            scroll_starting: false,
            last_edge_scroll: None,
            wheel_accum: 0,
            scroll_hold: None,
            backdrop: glass::Backdrop::new(),
            live_glass: glass::refraction::LiveGlass::default(),
            layout_pending: false,
            icon_blur: Vec::new(),
            dark: false,
            glass_bmp: None,
            glow_bmp: None,
            last_alpha: 255,
            frame_interval: display_frame_interval(),
            offscreen,
            stack_hwnd: HWND::default(),
            stack_surf: Surface::new(),
            stack: None,
            stack_closing: None,
            stack_icons: HashMap::new(),
            stack_jobs: stack::Jobs::new(),
            stack_field: None,
            probing: Vec::new(),
            tiles: super::tiles::Tiles::new(hub, desk),
            panel: None,
            running: super::running::Tracker::default(),
            minimized_icon: None,
            windows_hwnd: HWND::default(),
            window_list: None,
            windows_backdrop: Rc::new(RefCell::new(glass::Backdrop::new())),
        };
        d.ids = (1..=d.cfg.items.len() as u64).collect();
        d.next_id = d.ids.len() as u64 + 1;
        d.dark = glass::is_dark(d.cfg.glass.theme);
        // A picture that is drawn only once needs the answer now.
        if offscreen {
            d.recycle_full = super::recycle::query_full();
        } else {
            d.ask_recycle();
        }
        d.relayout();
        d.reload_icons();
        Ok(d)
    }

    pub(crate) fn start(&mut self) {
        self.apply_runtime_settings();
        self.register_deck_hotkeys();
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_RECYCLE, 2000, None);
            SetTimer(Some(self.hwnd), TIMER_WEB_RETRY, 3_600_000, None);
        }
        self.reveal_state = !self.cfg.behavior.auto_hide;
        self.reveal = if self.cfg.behavior.auto_hide {
            0.0
        } else {
            1.0
        };
        self.refresh_watches();
        self.fetch_web_info();
        // The settings window may already be open (dock restarted from it).
        if crate::ipc::settings_window_open() {
            self.set_settings_open(true);
        }
        self.check_fullscreen();
        self.configure_tracking(true);
        // Usually known by now, so the first picture is already the right one.
        self.finish_recycle();
        self.needs_redraw = true;
        self.frame();
    }

    /// Hotkey, timers and layering, which depend on the config.
    pub(crate) fn apply_runtime_settings(&mut self) {
        unsafe {
            if self.hotkey_registered {
                let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_TOGGLE);
                self.hotkey_registered = false;
            }
            if let Some((mods, vk)) = hotkey::parse(&self.cfg.behavior.toggle_hotkey) {
                match RegisterHotKey(Some(self.hwnd), HOTKEY_TOGGLE, mods, vk) {
                    Ok(()) => self.hotkey_registered = true,
                    Err(e) => crate::util::log(&format!(
                        "hotkey '{}' unavailable: {e}",
                        self.cfg.behavior.toggle_hotkey
                    )),
                }
            }
            SetTimer(Some(self.hwnd), TIMER_POLL, 50, None);
            if self.cfg.behavior.hide_on_fullscreen || self.watches_desktop() {
                SetTimer(Some(self.hwnd), TIMER_FULLSCREEN, 1000, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_FULLSCREEN);
            }
            if !self.cfg.behavior.hide_on_fullscreen {
                self.fs_active = false;
            }
        }
        self.check_desktop();
        self.apply_layering();
    }

    pub(crate) fn apply_layering(&self) {
        if self.offscreen {
            return;
        }
        let after = match self.cfg.position.layering {
            // While it is being edited the dock stays above the settings window.
            _ if self.settings_open => HWND_TOPMOST,
            Layering::Topmost => HWND_TOPMOST,
            Layering::Normal => {
                if self.popped {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                }
            }
            Layering::Bottom if self.desktop_shown => HWND_TOPMOST,
            Layering::Bottom => HWND_BOTTOM,
        };
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// The configured monitor, wherever the dock is shown right now.
    pub(super) fn home_monitor(&self, mons: &[Monitor]) -> Option<Monitor> {
        let p = &self.cfg.position;
        monitors::pick(mons, &p.monitor_name, p.monitor_index)
    }

    /// Recomputes window geometry from the config and the monitor.
    pub(crate) fn relayout(&mut self) {
        self.finish_transition();
        let mons = monitors::enumerate();
        let refuge = self.refuge.as_deref();
        let mon = refuge
            .and_then(|name| mons.get(monitors::index_of(&mons, name)?).cloned())
            .or_else(|| self.home_monitor(&mons));
        let Some(mon) = mon else {
            self.layout_pending = true;
            self.live_glass.stop(self.hwnd);
            self.cancel_layout_input();
            return;
        };
        self.layout_pending = false;
        let scale = mon.scale();
        let p = &self.cfg.position;
        let area = if p.avoid_taskbar {
            mon.work
        } else {
            mon.bounds
        };
        let ic = &self.cfg.icons;
        let size = (ic.size as f32 * scale).round();
        let zoom_size = if ic.zoom_effect == ZoomEffect::None {
            size
        } else {
            (ic.zoom_size as f32 * scale).round().max(size)
        };
        let o = self.skin.outside;
        // outside: left, top(far), right, bottom(near)
        let out = [
            (o[0] * scale).round(),
            (o[1] * scale).round(),
            (o[2] * scale).round(),
            (o[3] * scale).round(),
        ];
        let bg_thick = out[3] + size + out[1];
        let edge_offset = (p.edge_offset as f32 * scale).round();
        let label_h = (self.cfg.style.font_size * scale * 1.6).ceil() + 8.0;
        let label_max_w = (320.0 * scale).round();
        let eo_pos = edge_offset.max(0.0);
        let bounce = size * 0.6;
        let thick = if p.edge.is_horizontal() {
            eo_pos + out[3] + zoom_size + (label_h + 8.0).max(bounce) + 6.0
        } else {
            eo_pos + out[3] + zoom_size + (label_max_w + 16.0).max(bounce) + 6.0
        };
        let thick = thick.max(eo_pos + bg_thick + 2.0).ceil();
        let aw = (area.right - area.left) as f32;
        let ah = (area.bottom - area.top) as f32;
        let t = thick as i32;
        let (x, y, w, h, along_len) = match p.edge {
            Edge::Bottom => (area.left, area.bottom - t, area.right - area.left, t, aw),
            Edge::Top => (area.left, area.top, area.right - area.left, t, aw),
            Edge::Left => (area.left, area.top, t, area.bottom - area.top, ah),
            Edge::Right => (area.right - t, area.top, t, area.bottom - area.top, ah),
        };
        let old_scale = self.geom.scale;
        let old_size = self.geom.size;
        let old_zoom = self.geom.zoom_size;
        let geometry = Geom {
            x,
            y,
            w,
            h,
            edge: p.edge,
            scale,
            along_len,
            thick,
            size,
            zoom_size,
            spacing: (ic.spacing as f32 * scale).round(),
            out,
            bg_thick,
            edge_offset,
            label_h,
            label_max_w,
        };
        // Color-only style previews and skin reloads can leave every hit
        // target unchanged. Don't interrupt a drag just for those redraws.
        if self.geom != geometry {
            self.cancel_layout_input();
            self.geom = geometry;
        }
        self.monitor = Some(mon);
        if let Err(e) = self.gfx.ensure_size(w, h) {
            crate::util::log(&format!("resize failed: {e}"));
        }
        if old_scale != scale || old_size != size || old_zoom != zoom_size {
            self.reload_icons();
        }
        self.reload_text();
        self.full_present = true;
        self.needs_redraw = true;
        self.last_dirty = None;
    }

    pub(crate) fn reload_text(&mut self) {
        let s = &self.cfg.style;
        let px = (s.font_size * self.geom.scale.max(0.5)).max(6.0);
        let weight = if s.font_bold {
            DWRITE_FONT_WEIGHT_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        let style = if s.font_italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let family = if s.font_family.trim().is_empty() {
            crate::i18n::current().text_font()
        } else {
            s.font_family.trim()
        };
        self.text_format = unsafe {
            self.gfx
                .dwrite
                .CreateTextFormat(
                    &HSTRING::from(family),
                    None,
                    weight,
                    style,
                    DWRITE_FONT_STRETCH_NORMAL,
                    px,
                    &HSTRING::from(crate::i18n::current().locale()),
                )
                .ok()
        };
        if let Some(f) = &self.text_format {
            unsafe {
                let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                if let Ok(sign) = self.gfx.dwrite.CreateEllipsisTrimmingSign(f) {
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    let _ = f.SetTrimming(&trimming, &sign);
                }
            }
        }
        self.label_cache.clear();
    }

    pub(crate) fn icon_key(&self, item: &Item) -> String {
        let alt = item.kind == ItemKind::RecycleBin && self.recycle_full;
        let style = item.style_or(&self.cfg.icon_style);
        let preview = if item.kind.is_container() && item.preview == StackPreview::Mini {
            // Children can inherit the library color even if the group overrides it.
            format!(
                "{:?}{:?}{}|{}",
                item.children,
                item.folder.preview_conditions(),
                self.dark,
                self.cfg.icon_style.color
            )
        } else if item.kind == ItemKind::Widget {
            item.widget.action.clone()
        } else {
            String::new()
        };
        format!(
            "{:?}|{}|{}|{}|{}|{}|{}|{:?}|{:?}|{}",
            item.kind,
            item.icon,
            item.icon2,
            item.target,
            self.geom.size,
            self.geom.zoom_size,
            alt,
            style,
            item.preview,
            preview
        )
    }

    pub(crate) fn make_bitmap(&self, src: &IWICBitmapSource, px: f32) -> Option<Bmp> {
        self.make_plain_bitmap(src, px).map(Rc::new)
    }

    pub(crate) fn make_plain_bitmap(&self, src: &IWICBitmapSource, px: f32) -> Option<Bitmap> {
        plain_bitmap(&self.loader, src, px)
    }

    fn load_picture(&self, item: &Item, alt: bool, px: u32) -> Option<IWICBitmapSource> {
        picture(&self.loader, item, alt, px, &self.cfg.icon_style)
    }

    fn mini_look(&self) -> MiniLook {
        let size = self.geom.size.max(16.0);
        MiniLook {
            size,
            zoom: self.geom.zoom_size.max(size),
            scale: self.geom.scale.max(0.5),
            dark: self.dark,
            common: self.cfg.icon_style.clone(),
        }
    }

    /// Reading the folder can take long: its preview is made in the background.
    fn previews_later(&self, item: &Item) -> bool {
        !self.offscreen && item.is_folder_stack() && item.preview == StackPreview::Mini
    }

    /// Asks for the previews that are missing or outdated. `changed`: items whose folder
    /// has just changed.
    pub(super) fn request_previews(&self, changed: &[usize]) {
        if self.offscreen {
            return;
        }
        let mut wanted: Vec<stack::Request<String, stack::PreviewJob>> = Vec::new();
        for (i, (item, icon)) in self.cfg.items.iter().zip(&self.icons).enumerate() {
            let Some(icon) = icon.as_ref().filter(|r| r.stale) else {
                continue;
            };
            let again = changed.contains(&i);
            if let Some(same) = wanted.iter_mut().find(|w| w.key == icon.key) {
                same.again |= again;
                continue;
            }
            wanted.push(stack::Request {
                key: icon.key.clone(),
                job: stack::PreviewJob {
                    item: item.clone(),
                    look: self.mini_look(),
                },
                again,
            });
        }
        // Shares and removable drives, which may not answer, come last.
        wanted.sort_by_cached_key(|w| {
            !crate::shortcuts::fixed_disk(&stack::folder_of(&w.job.item))
        });
        self.stack_jobs.previews.request(wanted);
    }

    pub(super) fn set_preview(&mut self, key: &str, small: Option<Bitmap>, large: Option<Bitmap>, outdated: bool) {
        let (small, large) = (small.map(Rc::new), large.map(Rc::new));
        for icon in self.icons.iter_mut().flatten().filter(|r| r.key == key) {
            icon.small = small.clone();
            icon.large = large.clone();
            icon.stale = outdated;
            self.needs_redraw = true;
        }
    }

    /// Builds the bitmaps of one item at the base and the magnified size.
    fn build_icon(&self, item: &Item, key: String) -> IconRes {
        let size = self.geom.size.max(16.0);
        let zoom = self.geom.zoom_size.max(size);
        let scale = self.geom.scale.max(0.5);
        let style = item.style_or(&self.cfg.icon_style);
        let plain = style.is_plain();
        let load_px = zoom.max(64.0) as u32;
        let mini = item.kind.is_container() && item.preview == StackPreview::Mini;
        let make = |pic: Option<Bitmap>, px: f32| -> Option<Bmp> {
            if plain {
                return pic.map(Rc::new);
            }
            let n = px.round().max(1.0) as u32;
            Some(Rc::new(shapes::compose_icon(
                pic.as_ref(),
                &style,
                n,
                scale,
            )))
        };
        if mini {
            let stale = self.previews_later(item);
            let contents = if stale {
                Vec::new()
            } else if item.is_folder_stack() {
                stack::preview_entries(item, &AtomicBool::new(false))
            } else {
                stack::group_entries(item, stack::PREVIEW_ENTRIES)
            };
            let (small, large) = mini_icon(&self.loader, item, &contents, &self.mini_look());
            return IconRes {
                small: small.map(Rc::new),
                large: large.map(Rc::new),
                alt_small: None,
                alt_large: None,
                key,
                folder: if stale { item.target.clone() } else { String::new() },
                stale,
                tile: None,
            };
        }
        let mut picture = item.clone();
        if item.kind.is_container() && item.preview == StackPreview::Folder {
            picture.icon = crate::images::STACK_ICON.into();
        }
        let main = self.load_picture(&picture, false, load_px);
        let alt = if item.kind == ItemKind::RecycleBin && self.recycle_full {
            self.load_picture(&picture, true, load_px)
        } else {
            None
        };
        let mk = |s: &Option<IWICBitmapSource>, px: f32| {
            let pic = s.as_ref().and_then(|s| self.make_plain_bitmap(s, px));
            if pic.is_none() && plain {
                return None;
            }
            make(pic, px)
        };
        IconRes {
            small: mk(&main, size),
            large: if zoom > size { mk(&main, zoom) } else { None },
            alt_small: mk(&alt, size),
            alt_large: if zoom > size { mk(&alt, zoom) } else { None },
            key,
            stale: false,
            folder: String::new(),
            tile: None,
        }
    }

    /// (Re)loads item images, reusing ones whose source did not change.
    pub(crate) fn reload_icons(&mut self) {
        // What the spare ones show may be what has just changed.
        self.deck_state.spare.clear();
        self.load_icons(HashMap::new());
        crate::util::compact_heap();
    }

    /// Loads the images of the shown items, only. Returns those that are not needed.
    pub(super) fn load_icons(&mut self, mut old: HashMap<String, IconRes>) -> HashMap<String, IconRes> {
        for r in std::mem::take(&mut self.icons).into_iter().flatten() {
            old.insert(r.key.clone(), r);
        }
        let items = self.cfg.items.clone();
        let mut shown = vec![false; items.len()];
        for &i in &self.view.items {
            shown[i] = true;
        }
        let mut icons = Vec::with_capacity(items.len());
        for (i, (item, shown)) in items.iter().zip(shown).enumerate() {
            if item.kind.is_divider() || !shown {
                icons.push(None);
                continue;
            }
            let key = self.icon_key(item);
            // What a tile showed when its deck was seen last is old by now.
            if let Some(tile) = self.build_tile(Some(i), item, key.clone()) {
                icons.push(Some(tile));
                continue;
            }
            if let Some(r) = old.remove(&key) {
                icons.push(Some(r));
                continue;
            }
            // The former preview of a folder stays until a worker has made the new one.
            let former = |r: &&IconRes| !r.folder.is_empty() && r.folder == item.target;
            if self.previews_later(item)
                && let Some(r) = old.values().find(former)
            {
                icons.push(Some(IconRes {
                    key,
                    small: r.small.clone(),
                    large: r.large.clone(),
                    alt_small: None,
                    alt_large: None,
                    stale: true,
                    folder: r.folder.clone(),
                    tile: None,
                }));
                continue;
            }
            icons.push(Some(self.build_icon(item, key)));
        }
        self.icons = icons;
        self.tiles_changed();
        self.request_previews(&[]);
        self.needs_redraw = true;
        old
    }

    /// A miniature preview includes the theme in its cache key. Other icon
    /// sources need no refresh on a system color change.
    pub(crate) fn sync_theme(&mut self) {
        let dark = glass::is_dark(self.cfg.glass.theme);
        if self.dark != dark {
            self.dark = dark;
            self.glass_bmp = None;
            self.needs_redraw = true;
            self.refresh_tiles(|_| true);
            self.refresh_panel();
            if self
                .cfg
                .items
                .iter()
                .any(|i| i.kind.is_container() && i.preview == StackPreview::Mini)
            {
                self.reload_icons();
            }
        }
    }

    /// Applies a new configuration (from the settings window or a menu command).
    /// Only the parts that changed are redone, so live previews from the settings
    /// window (sent on every slider step) stay cheap.
    pub(crate) fn apply_config(&mut self, cfg: Config) {
        self.install_config(cfg, ItemChange::External);
    }

    fn install_config(&mut self, cfg: Config, change: ItemChange) {
        crate::i18n::apply(cfg.settings.language);
        if cfg == self.cfg {
            return;
        }
        // Its pictures show the former items and look.
        self.finish_transition();
        self.close_stack();
        // The shown deck may have been removed.
        let deck = match cfg.deck_index(&self.deck) {
            Some(_) => self.deck.clone(),
            None => cfg.deck_after_loss(&self.cfg, &self.deck),
        };
        let view = self.view_of(&cfg, &deck);
        let same_decks = (0..cfg.deck_count().max(self.cfg.deck_count()))
            .all(|i| self.cfg.deck_index(cfg.deck_id(i)).is_some() && cfg.deck_index(self.cfg.deck_id(i)).is_some());
        let items_differ = self
            .item_history
            .observe(&self.cfg.items, &cfg.items, change);
        if !same_decks {
            self.item_history.clear();
        }
        // Also when only the choice of what is shown has changed.
        let list_changed = items_differ || view != self.view || deck != self.deck;
        if list_changed {
            self.item_revision = self.item_revision.wrapping_add(1);
            self.cancel_layout_input();
            self.layout.invalidate_item_hits();
            // Another deck is not an edit of this one.
            self.instant_change |= deck != self.deck || cfg.decks.scope != self.cfg.decks.scope;
            self.track_item_changes(&cfg.items, &view);
        }
        let old = std::mem::replace(&mut self.cfg, cfg);
        if deck != self.deck {
            self.deck = deck;
            self.scroll = 0.0;
            self.scroll_target = 0.0;
            self.deck_changed();
        }
        self.view = view;
        if old.decks != self.cfg.decks {
            self.register_deck_hotkeys();
        }
        let new = &self.cfg;
        let skin_changed =
            old.style.skin != new.style.skin || old.style.background_mode() != new.style.background_mode();
        let layout_changed = old.position != new.position || old.icons != new.icons;
        let geometry_changed = layout_changed || old.style != new.style;
        if geometry_changed
            || new.effects.lightweight
            || old.glass.live_refraction != new.glass.live_refraction
            || old.icon_style != new.icon_style
            || list_changed
            || glass::refraction::enabled(&old) != glass::refraction::enabled(new)
        {
            self.live_glass.stop(self.hwnd);
        }
        // Tiles are light or dark, like the background of the dock.
        let look_changed = old.icon_style != new.icon_style
            || old.glass != new.glass
            || old.widgets != new.widgets
            || old.style.background_mode() != new.style.background_mode();
        let items_changed = list_changed || look_changed;
        let behavior_changed =
            old.behavior != new.behavior || old.position.layering != new.position.layering;
        let fullscreen_changed = old.position != new.position
            || old.behavior.fullscreen_mode() != new.behavior.fullscreen_mode()
            || old.behavior.fullscreen_monitor != new.behavior.fullscreen_monitor
            || old.behavior.fullscreen_ignore != new.behavior.fullscreen_ignore;
        if skin_changed {
            self.skin = Skin::load_for(&self.loader, &self.cfg.style);
            self.skin_bmps = None;
        }
        if old.glass != new.glass || skin_changed {
            self.dark = glass::is_dark(self.cfg.glass.theme);
            self.glass_bmp = None;
        }
        if old.effects != new.effects {
            self.glow_bmp = None;
            if !self.cfg.effects.add_remove_on() {
                self.appear.clear();
                self.ghosts.clear();
            }
        }
        self.label_cache.clear();
        if old.behavior.auto_hide != self.cfg.behavior.auto_hide {
            self.reveal_state = !self.cfg.behavior.auto_hide;
        }
        if old.position.layering != self.cfg.position.layering {
            self.popped = false;
        }
        // Centering, scrolling and zoom also move slots within a fixed window.
        if layout_changed || (!old.behavior.lock_items && self.cfg.behavior.lock_items) {
            self.cancel_layout_input();
        }
        if geometry_changed || old.settings.language != self.cfg.settings.language {
            self.relayout();
        }
        if items_changed {
            self.reload_icons();
            self.refresh_watches();
        }
        if behavior_changed {
            self.apply_runtime_settings();
            if old.behavior.toggle_hotkey != self.cfg.behavior.toggle_hotkey {
                self.register_deck_hotkeys();
            }
        }
        if fullscreen_changed {
            self.check_fullscreen();
        }
        let tracking_changed = old.running.indicator != self.cfg.running.indicator
            || old.running.management != self.cfg.running.management
            || old.running.minimized_view != self.cfg.running.minimized_view
            || list_changed;
        if tracking_changed || old.running != self.cfg.running {
            self.close_window_list();
            self.configure_tracking(list_changed || tracking_changed);
            if old.running.management != self.cfg.running.management
                || old.running.minimized_view != self.cfg.running.minimized_view
            {
                self.relayout();
            }
        }
        self.needs_redraw = true;
    }

    /// Follows the items from the current list to `new`: they keep their identity (so
    /// moved items glide to their new place), new ones grow in, removed ones shrink away.
    /// `view` tells which ones will be shown: moving to another deck looks like leaving.
    fn track_item_changes(&mut self, new: &[Item], view: &DeckView) {
        let old = &self.cfg.items;
        let ids = matching_ids(old, new);
        let animate =
            self.cfg.effects.add_remove_on() && self.window_visible && !self.instant_change;
        let flags = |view: &DeckView, n: usize| {
            let mut shown = vec![false; n];
            for &i in &view.items {
                shown[i] = true;
            }
            shown
        };
        let (shown_before, shown_now) = (flags(&self.view, old.len()), flags(view, new.len()));
        let mut new_ids = Vec::with_capacity(new.len());
        let mut kept = vec![false; old.len()];
        for (i, m) in ids.iter().enumerate() {
            let id = match *m {
                Some(j) => {
                    kept[j] = shown_now[i];
                    self.ids.get(j).copied().unwrap_or(0)
                }
                None => {
                    self.next_id += 1;
                    self.next_id - 1
                }
            };
            if animate && shown_now[i] && !m.is_some_and(|j| shown_before[j]) {
                self.appear.insert(id, Instant::now());
            }
            new_ids.push(id);
        }
        // Removed items: a ghost at the place where they were.
        let mut survivors_before = 0;
        for &j in &self.view.items {
            if kept[j] {
                survivors_before += 1;
                continue;
            }
            if let Some(id) = self.ids.get(j) {
                self.content_pos.remove(id);
                self.appear.remove(id);
            }
            if animate && self.ghosts.len() < 32 {
                let icon = self.icons.get_mut(j).and_then(|s| s.take());
                self.ghosts.push(Ghost {
                    aspect: icon.as_ref().map_or(1.0, IconRes::aspect),
                    icon,
                    separator: old[j].kind.is_divider(),
                    at: survivors_before,
                    started: Instant::now(),
                });
            }
        }
        self.ids = new_ids;
        self.instant_change = false;
        self.needs_redraw = true;
    }

    /// Returns true only when this operation actually wrote the item list.
    pub(crate) fn modify_config(&mut self, f: impl FnOnce(&mut Config)) -> bool {
        let mut edit = self.cfg.clone();
        f(&mut edit);
        self.commit_config(edit.sanitized(), ItemChange::Edit)
    }

    pub(super) fn replay_item_edit(&mut self, change: ItemChange) {
        let Some(step) = self.item_history.next(change) else {
            return;
        };
        let mut edit = self.cfg.clone();
        step.apply(&mut edit.items);
        let at = step.start();
        // The deck that the step changes, if that is not the one on screen.
        let deck_at = |cfg: &Config| {
            let item = cfg.items.get(at)?;
            (item.shared == SharedPlace::No).then(|| item.deck_id().to_string())
        };
        let deck = if edit.items.len() < self.cfg.items.len() {
            deck_at(&self.cfg)
        } else {
            deck_at(&edit)
        };
        if self.commit_config(edit, change)
            && let Some(deck) = deck
        {
            self.go_to_deck(&deck);
        }
    }

    /// Only a successful, user-initiated list change creates an Undo or Redo.
    /// A preview, reload or automatic title update invalidates obsolete indices.
    pub(super) fn commit_config(&mut self, edit: Config, change: ItemChange) -> bool {
        let message = match self.config_file.save_with_item_status(&self.cfg, &edit) {
            Ok((saved, wrote_items)) => {
                self.install_config(saved, change.saved(wrote_items));
                self.fetch_web_info();
                return wrote_items;
            }
            Err(SaveError::Conflict) => {
                crate::util::log("dock edit cancelled: config changed");
                if let Ok(Some(c)) = self.config_file.load(false) {
                    self.apply_config(c);
                }
                crate::i18n::tr(
                    "The configuration changed. The dock edit was cancelled to protect the file. Check the dock and try again.",
                    "設定ファイルが変更されたため、ドックでの変更を取り消しました。内容を確認してからもう一度操作してください。",
                )
            }
            Err(SaveError::Io(e)) => {
                crate::util::log(&format!("saving config failed: {:?}", e.kind()));
                crate::i18n::tr(
                    "Dock changes were not saved. Check config.toml, backup files, free space and permissions.",
                    "ドックの変更を保存できませんでした。config.toml、履歴ファイル、空き容量とアクセス権を確認してください。",
                )
            }
        };
        self.instant_change = false;
        Self::warn(message.into());
        false
    }

    pub(super) fn warn(message: String) {
        static WARNING_OPEN: AtomicBool = AtomicBool::new(false);
        // Background updates can also save. Avoid a nested message loop in the window procedure.
        if WARNING_OPEN.swap(true, Ordering::Relaxed) {
            return;
        }
        let warning = std::thread::Builder::new().spawn(move || {
            rfd::MessageDialog::new()
                .set_title("GoliDeck")
                .set_level(rfd::MessageLevel::Warning)
                .set_description(message)
                .show();
            WARNING_OPEN.store(false, Ordering::Relaxed);
        });
        if warning.is_err() {
            WARNING_OPEN.store(false, Ordering::Relaxed);
        }
    }
}
