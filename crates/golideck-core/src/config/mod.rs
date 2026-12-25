//! Configuration model, TOML serialization, and sanitization.

pub mod deck;
pub mod item;
mod running;
mod stack;
pub mod style;
pub mod widget;

use std::path::Path;

use serde::{Deserialize, Serialize};

pub use crate::i18n::LanguageMode;
pub use deck::{
    Deck, DeckMotion, DeckScope, DeckView, DecksConfig, MAIN_DECK, MAX_DECKS, MOTION_MS, SharedPlace,
    WheelKey,
};
pub use item::{Item, ItemKind, RunMode, StackPreview, StackView, is_web_url, scroll_bounds};
pub use running::{
    IndicatorColor, IndicatorShape, IndicatorSide, MinimizedView, RunningConfig, WindowClick,
    WindowList, WindowSort,
};
pub use stack::{FolderOptions, StackShow, StackSort};
pub use style::{
    BlurMode, DockBackground, EffectsConfig, GlassConfig, IconColorMode, IconShape, IconStyle,
    LabelMode, ShowEffect, StackEffect, StyleConfig, ThemeMode, format_color, parse_color,
    try_parse_color,
};
pub use widget::{
    Widget, WidgetAction, WidgetCategory, WidgetLook, WidgetPanel, WidgetsConfig, stepped_volume,
};

use crate::i18n::tr;
use item::is_default;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub fn is_horizontal(self) -> bool {
        matches!(self, Edge::Top | Edge::Bottom)
    }
    pub const ALL: [Edge; 4] = [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right];
    pub fn label(self) -> &'static str {
        match self {
            Edge::Top => tr("Top", "上"),
            Edge::Bottom => tr("Bottom", "下"),
            Edge::Left => tr("Left", "左"),
            Edge::Right => tr("Right", "右"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Layering {
    #[default]
    Topmost,
    Normal,
    Bottom,
}

impl Layering {
    pub const ALL: [Layering; 3] = [Layering::Topmost, Layering::Normal, Layering::Bottom];
    pub fn label(self) -> &'static str {
        match self {
            Layering::Topmost => tr("Always on top", "常に手前"),
            Layering::Normal => tr("Normal", "通常"),
            Layering::Bottom => tr("Always on bottom", "常に奥"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum ZoomEffect {
    None,
    #[default]
    Bubble,
    Plateau,
}

impl ZoomEffect {
    pub const ALL: [ZoomEffect; 3] = [ZoomEffect::None, ZoomEffect::Bubble, ZoomEffect::Plateau];
    pub fn label(self) -> &'static str {
        match self {
            ZoomEffect::None => tr("None", "なし"),
            ZoomEffect::Bubble => tr("Bubble", "バブル"),
            ZoomEffect::Plateau => tr("Plateau (flat top)", "プラトー（頂点が平ら）"),
        }
    }
}

/// Animation of an icon when it is clicked / its application is started.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum ClickEffect {
    None,
    #[default]
    Bounce,
    Pulse,
    /// The icon grows and shrinks back.
    Zoom,
    /// A short glow around the icon.
    Flash,
}

impl ClickEffect {
    pub const ALL: [ClickEffect; 5] = [
        ClickEffect::None,
        ClickEffect::Bounce,
        ClickEffect::Pulse,
        ClickEffect::Zoom,
        ClickEffect::Flash,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ClickEffect::None => tr("None", "なし"),
            ClickEffect::Bounce => tr("Bounce", "バウンス"),
            ClickEffect::Pulse => tr("Pulse (ripple)", "パルス（波紋）"),
            ClickEffect::Zoom => tr("Zoom", "ズーム"),
            ClickEffect::Flash => tr("Flash (glow)", "フラッシュ（発光）"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct PositionConfig {
    /// Device name like `\\.\DISPLAY1`. Takes priority over `monitor_index`.
    pub monitor_name: String,
    pub monitor_index: usize,
    pub edge: Edge,
    /// -100 (start of the edge) .. 0 (center) .. 100 (end of the edge).
    pub centering: i32,
    /// Distance from the screen edge in pixels (negative pushes it off-screen).
    pub edge_offset: i32,
    pub layering: Layering,
    /// Place the dock at the edge of the work area (next to the taskbar).
    pub avoid_taskbar: bool,
}

impl Default for PositionConfig {
    fn default() -> Self {
        Self {
            monitor_name: String::new(),
            monitor_index: 0,
            edge: Edge::Bottom,
            centering: 0,
            edge_offset: 0,
            layering: Layering::Topmost,
            avoid_taskbar: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct IconConfig {
    pub size: u32,
    pub zoom_effect: ZoomEffect,
    pub zoom_size: u32,
    /// How many icons are affected by the magnification.
    pub zoom_width: f32,
    pub zoom_duration_ms: u32,
    /// 0..=100
    pub opacity: u8,
    /// Make icons fully opaque while zoomed.
    pub zoom_opaque: bool,
    /// Extra space between icons in pixels.
    pub spacing: u32,
    /// Most icons shown at once; the others are reached by scrolling. 0 = no limit.
    pub max_visible: u32,
    /// Length of the scroll animation.
    pub scroll_ms: u32,
    /// Clickable arrow buttons at the ends of the scrollable range.
    pub scroll_buttons: bool,
    /// Scroll with the mouse wheel (vertical rotation and horizontal tilt).
    pub scroll_wheel: bool,
    /// Scroll continuously while hovering near the ends of the scrollable range.
    pub scroll_cursor: bool,
}

impl Default for IconConfig {
    fn default() -> Self {
        Self {
            size: 48,
            zoom_effect: ZoomEffect::Bubble,
            zoom_size: 96,
            zoom_width: 4.0,
            zoom_duration_ms: 200,
            opacity: 100,
            zoom_opaque: true,
            spacing: 0,
            max_visible: 0,
            scroll_ms: 220,
            scroll_buttons: true,
            scroll_wheel: true,
            scroll_cursor: false,
        }
    }
}

/// What the dock does while a fullscreen window covers its monitor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FullscreenMode {
    Ignore,
    Hide,
    /// Show it on a monitor without a fullscreen window, or hide it if there is none.
    Move,
}

impl FullscreenMode {
    pub const ALL: [FullscreenMode; 3] = [
        FullscreenMode::Ignore,
        FullscreenMode::Hide,
        FullscreenMode::Move,
    ];
    pub fn label(self) -> &'static str {
        match self {
            FullscreenMode::Ignore => tr("Keep showing", "そのまま表示"),
            FullscreenMode::Hide => tr("Hide", "隠す"),
            FullscreenMode::Move => tr("Show on another monitor", "別のモニターに表示"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct BehaviorConfig {
    pub auto_hide: bool,
    pub auto_hide_delay_ms: u32,
    pub auto_hide_duration_ms: u32,
    /// In "normal" layering: bring the dock to the front when the mouse touches the edge.
    pub popup_on_mouseover: bool,
    pub popup_delay_ms: u32,
    /// In "bottom" layering: come to the front while Windows shows the desktop.
    #[serde(skip_serializing_if = "is_default")]
    pub visible_on_show_desktop: bool,
    pub click_effect: ClickEffect,
    pub lock_items: bool,
    /// Hide the dock while a fullscreen / borderless fullscreen window is shown on its monitor.
    /// Off also disables `move_on_fullscreen`; read both with [`Self::fullscreen_mode`].
    pub hide_on_fullscreen: bool,
    /// Show the dock on another monitor instead. Older versions ignore this and hide it.
    #[serde(skip_serializing_if = "is_default")]
    pub move_on_fullscreen: bool,
    /// Preferred monitor for that (device name). Empty = choose automatically.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fullscreen_monitor: String,
    /// Applications that never count as fullscreen: an executable name ("wallpaper32.exe")
    /// matches that name anywhere, a full path matches only that executable.
    pub fullscreen_ignore: Vec<String>,
    /// e.g. "Ctrl+Alt+R". Empty = disabled.
    pub toggle_hotkey: String,
}

impl Default for BehaviorConfig {
    fn default() -> Self {
        Self {
            auto_hide: false,
            auto_hide_delay_ms: 250,
            auto_hide_duration_ms: 250,
            popup_on_mouseover: false,
            popup_delay_ms: 350,
            visible_on_show_desktop: false,
            click_effect: ClickEffect::Bounce,
            lock_items: false,
            hide_on_fullscreen: true,
            move_on_fullscreen: false,
            fullscreen_monitor: String::new(),
            fullscreen_ignore: Vec::new(),
            toggle_hotkey: "Ctrl+Alt+R".into(),
        }
    }
}

impl BehaviorConfig {
    pub fn fullscreen_mode(&self) -> FullscreenMode {
        match (self.hide_on_fullscreen, self.move_on_fullscreen) {
            (false, _) => FullscreenMode::Ignore,
            (true, false) => FullscreenMode::Hide,
            (true, true) => FullscreenMode::Move,
        }
    }

    pub fn set_fullscreen_mode(&mut self, mode: FullscreenMode) {
        self.hide_on_fullscreen = mode != FullscreenMode::Ignore;
        self.move_on_fullscreen = mode == FullscreenMode::Move;
    }
}

/// Applies to new registrations only. Loading a configuration never resolves links.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum ShortcutMode {
    #[default]
    Automatic,
    Resolve,
    Copy,
    Reference,
}

impl ShortcutMode {
    pub const ALL: [Self; 4] = [Self::Automatic, Self::Resolve, Self::Copy, Self::Reference];

    pub fn label(self) -> &'static str {
        match self {
            Self::Automatic => tr("Automatic (Recommended)", "自動判定（推奨）"),
            Self::Resolve => tr("Resolve Shortcut Target", "リンク先を直接登録"),
            Self::Copy => tr("Copy Shortcut", "ショートカットをコピーして登録"),
            Self::Reference => tr("Reference Original Shortcut", "元のショートカットを参照"),
        }
    }

    fn automatic(&self) -> bool {
        *self == Self::Automatic
    }
}

/// Settings of the settings window and application UI.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct WindowConfig {
    pub theme: ThemeMode,
    /// Translucent glass look (the desktop shows blurred through the window, Windows 11).
    pub glass: bool,
    /// Display language (`auto` follows Windows UI language).
    pub language: LanguageMode,
    #[serde(skip_serializing_if = "ShortcutMode::automatic")]
    pub shortcut_mode: ShortcutMode,
}

impl Default for WindowConfig {
    fn default() -> Self {
        WindowConfig {
            theme: ThemeMode::Auto,
            glass: true,
            language: LanguageMode::Auto,
            shortcut_mode: ShortcutMode::Automatic,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Config {
    pub position: PositionConfig,
    pub icons: IconConfig,
    pub style: StyleConfig,
    pub glass: GlassConfig,
    pub effects: EffectsConfig,
    pub behavior: BehaviorConfig,
    #[serde(skip_serializing_if = "RunningConfig::is_default")]
    pub running: RunningConfig,
    #[serde(skip_serializing_if = "DecksConfig::is_default")]
    pub decks: DecksConfig,
    #[serde(skip_serializing_if = "WidgetsConfig::is_default")]
    pub widgets: WidgetsConfig,
    /// Application preferences shared with the settings window.
    pub settings: WindowConfig,
    /// Common look of the icons (items can override it).
    pub icon_style: IconStyle,
    pub items: Vec<Item>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            position: PositionConfig::default(),
            icons: IconConfig::default(),
            style: StyleConfig::default(),
            glass: GlassConfig::default(),
            effects: EffectsConfig::default(),
            behavior: BehaviorConfig::default(),
            running: RunningConfig::default(),
            decks: DecksConfig::default(),
            widgets: WidgetsConfig::default(),
            icon_style: IconStyle::default(),
            settings: WindowConfig::default(),
            items: vec![
                Item::shortcut(
                    tr("This PC", "PC"),
                    "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
                ),
                Item::shortcut(tr("Documents", "ドキュメント"), "%USERPROFILE%\\Documents"),
                Item::shortcut(tr("Downloads", "ダウンロード"), "%USERPROFILE%\\Downloads"),
                Item::separator(),
                Item {
                    kind: ItemKind::Settings,
                    ..Default::default()
                },
                Item {
                    kind: ItemKind::RecycleBin,
                    title: tr("Recycle Bin", "ごみ箱").into(),
                    ..Default::default()
                },
            ],
        }
    }
}

impl Config {
    /// Parse exactly the text the caller read, including files saved with a UTF-8 BOM.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let text = text.trim_start_matches('\u{feff}');
        if text.lines().all(|line| {
            let line = line.trim();
            line.is_empty() || line.starts_with('#')
        }) {
            return Err("empty configuration".into());
        }
        toml::from_str::<Self>(text)
            .map(Self::sanitized)
            .map_err(|e| e.to_string())
    }

    /// Loads a config file from `path`. Returns `Ok(None)` if it does not exist yet.
    pub fn load_from(path: &Path) -> Result<Option<Config>, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text)
                .map(Some)
                .map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Saves the config atomically to `path`.
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::fs_util::write_atomic(path, text.as_bytes())
    }

    /// Clamps values into sane ranges.
    pub fn sanitized(mut self) -> Self {
        let i = &mut self.icons;
        i.size = i.size.clamp(16, 256);
        i.zoom_size = i.zoom_size.clamp(i.size, 512);
        i.zoom_width = i.zoom_width.clamp(1.0, 12.0);
        i.zoom_duration_ms = i.zoom_duration_ms.min(2000);
        i.opacity = i.opacity.min(100);
        i.spacing = i.spacing.min(64);
        i.max_visible = i.max_visible.min(500);
        i.scroll_ms = i.scroll_ms.min(2000);
        if !i.zoom_width.is_finite() {
            i.zoom_width = 4.0;
        }
        let e = &mut self.effects;
        e.glow_strength = e.glow_strength.min(100);
        e.reflection_opacity = e.reflection_opacity.min(100);
        e.reflection_size = e.reflection_size.clamp(5, 100);
        e.launch_strength = e.launch_strength.clamp(10, 200);
        e.launch_ms = e.launch_ms.clamp(100, 3000);
        e.launch_repeat = e.launch_repeat.clamp(1, 6);
        e.add_remove_ms = e.add_remove_ms.min(2000);
        e.reorder_ms = e.reorder_ms.min(2000);
        e.stack_ms = e.stack_ms.min(2000);
        let g = &mut self.glass;
        g.tint_opacity = g.tint_opacity.min(100);
        g.corner_radius = g.corner_radius.min(64);
        g.border_opacity = g.border_opacity.min(100);
        g.highlight = g.highlight.min(100);
        g.shadow = g.shadow.min(100);
        self.icon_style.sanitize();
        self.running.sanitize();
        self.widgets.sanitize();
        let s = &mut self.style;
        s.skin_opacity = s.skin_opacity.min(100);
        s.outline_opacity = s.outline_opacity.min(100);
        s.shadow_opacity = s.shadow_opacity.min(100);
        s.font_size = if s.font_size.is_finite() {
            s.font_size.clamp(6.0, 72.0)
        } else {
            14.0
        };
        let p = &mut self.position;
        p.centering = p.centering.clamp(-100, 100);
        p.edge_offset = p.edge_offset.clamp(-500, 500);
        let b = &mut self.behavior;
        b.auto_hide_delay_ms = b.auto_hide_delay_ms.min(5000);
        b.auto_hide_duration_ms = b.auto_hide_duration_ms.min(2000);
        b.popup_delay_ms = b.popup_delay_ms.min(5000);
        for item in &mut self.items {
            item::migrate_item(item);
        }
        self.sanitize_decks();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let c = Config::default();
        let text = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(c, back);
    }

    #[test]
    fn save_and_load_with_data_paths() {
        let dir = std::env::temp_dir().join(format!("golideck-cfg-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = crate::paths::DataPaths::new(&dir, &dir);
        let mut c = Config::default();
        c.icons.size = 64;
        c.save_to(&paths.config_path()).unwrap();
        let loaded = Config::load_from(&paths.config_path()).unwrap().unwrap();
        assert_eq!(loaded.icons.size, 64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn icon_plates_default_to_liquid_glass() {
        let mut s = IconStyle::default();
        assert!(s.is_plain() && !s.wants_blur());
        assert!(s.plate_untouched());
        s.shape = IconShape::Rounded;
        assert!(s.wants_blur());
        let mut old = IconStyle {
            bg_color: "#3A7BEA".into(),
            bg_opacity: 100,
            glass: false,
            ..IconStyle::default()
        };
        assert!(old.plate_untouched());
        old.use_liquid_glass();
        assert!(old.glass && old.blur && old.shadow && old.bg_opacity < 100);
        let mine = IconStyle {
            bg_color: "#FF0000".into(),
            ..IconStyle::default()
        };
        assert!(!mine.plate_untouched());
        let opaque = IconStyle {
            shape: IconShape::Circle,
            bg_opacity: 100,
            ..IconStyle::default()
        };
        assert!(!opaque.wants_blur());
    }

    #[test]
    fn old_shortcuts_are_not_converted_on_load() {
        let mut cfg = Config::from_toml("[[items]]\ntarget = 'old.lnk'\n").unwrap();
        assert_eq!(cfg.settings.shortcut_mode, ShortcutMode::Automatic);
        assert_eq!(cfg.items, vec![Item::shortcut("", "old.lnk")]);
        cfg.items[0].description = "メモ".into();
        cfg.items[0].shortcut_note = "Copy".into();
        for mode in ShortcutMode::ALL {
            cfg.settings.shortcut_mode = mode;
            assert_eq!(
                Config::from_toml(&toml::to_string_pretty(&cfg).unwrap()).unwrap(),
                cfg
            );
        }
    }

    #[test]
    fn staying_visible_on_show_desktop_is_opt_in_and_survives_restart() {
        let mut cfg = Config::from_toml("[position]\nlayering = \"bottom\"\n").unwrap();
        assert!(!cfg.behavior.visible_on_show_desktop);
        let saved = toml::to_string_pretty(&cfg).unwrap();
        assert!(!saved.contains("visible_on_show_desktop"));
        cfg.behavior.visible_on_show_desktop = true;
        let back = Config::from_toml(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert_eq!(back, cfg);
    }

    #[test]
    fn key_items_survive_restart_and_stay_in_groups() {
        let mut group = Item::group("Tools");
        group.children.push(Item::keys("", "win + shift+c"));
        let cfg = Config { items: vec![Item::keys("Mute", "VolumeMute"), group], ..Default::default() };
        let text = toml::to_string_pretty(&cfg).unwrap();
        assert!(text.contains("kind = \"keys\"") && text.contains("target = \"VolumeMute\""));
        let back = Config::from_toml(&text).unwrap();
        assert_eq!(back.items, cfg.items);
        assert_eq!(back.items[1].children[0].display_title(), "Win+Shift+C");
        assert!(ItemKind::IN_GROUP.contains(&ItemKind::Keys));
    }

    #[test]
    fn moving_on_fullscreen_is_opt_in_and_survives_restart() {
        for (text, mode) in [
            ("", FullscreenMode::Hide),
            ("hide_on_fullscreen = true", FullscreenMode::Hide),
            ("hide_on_fullscreen = false", FullscreenMode::Ignore),
        ] {
            let old = Config::from_toml(&format!("[behavior]\n{text}\n")).unwrap();
            assert_eq!(old.behavior.fullscreen_mode(), mode);
            let saved = toml::to_string_pretty(&old).unwrap();
            assert!(!saved.contains("move_on_") && !saved.contains("fullscreen_monitor"));
        }
        for mode in FullscreenMode::ALL {
            let mut cfg = Config::default();
            cfg.behavior.set_fullscreen_mode(mode);
            cfg.behavior.fullscreen_monitor = r"\\.\DISPLAY2".into();
            let back = Config::from_toml(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
            assert_eq!(back, cfg);
            assert_eq!(back.behavior.fullscreen_mode(), mode);
            // A version without this option reads the old switch and still hides the dock.
            assert_eq!(back.behavior.hide_on_fullscreen, mode != FullscreenMode::Ignore);
        }
    }

    #[test]
    fn partial_config_uses_defaults() {
        let c = Config::from_toml("\u{feff}[icons]\nsize = 64\n").unwrap();
        assert_eq!(c.icons.size, 64);
        assert_eq!(c.icons.zoom_size, IconConfig::default().zoom_size);
        assert!(!c.items.is_empty());
    }

    #[test]
    fn empty_files_are_not_default_configurations() {
        for text in ["", "  \r\n", "\u{feff}", " # no configuration\n"] {
            assert!(Config::from_toml(text).is_err());
        }
    }

    #[test]
    fn icon_overrides_follow_the_other_shared_part_after_restart() {
        let cfg = Config::from_toml(
            r##"
            [[items]]
            style_scope = "image"
            [items.style]
            color_mode = "mono"
            color = "#112233"
            scale = 72
            opacity = 65
            [[items]]
            kind = "group"
            [[items.children]]
            style_scope = "background"
            [items.children.style]
            shape = "circle"
            shadow = true
            padding = 7
            "##,
        )
        .unwrap();
        let mut back = Config::from_toml(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        back.icon_style = IconStyle {
            shape: IconShape::Rounded,
            bg_color: "#123456".into(),
            live_refraction: true,
            color: "#ABCDEF".into(),
            scale: 85,
            opacity: 80,
            ..Default::default()
        };
        let common = &back.icon_style;
        let image = back.items[0].style_or(common);
        assert!(image.wants_refraction());
        assert_eq!(image.bg_color, common.bg_color);
        assert_eq!((image.scale, image.opacity), (72, 65));
        assert_eq!(image.color_mode, IconColorMode::Mono);
        assert_eq!(image.color, "#112233");
        let background = back.items[1].children[0].style_or(common);
        assert_eq!(background.shape, IconShape::Circle);
        assert!(background.shadow && !background.wants_refraction());
        assert_eq!(background.padding, 7);
        assert_eq!((background.scale, background.opacity), (85, 80));
        assert_eq!(background.color, common.color);
    }

    #[test]
    fn legacy_icon_style_can_return_to_shared_one_part_at_a_time() {
        let mut item: Item =
            toml::from_str("[style]\nshape = 'circle'\ncolor = '#123456'").unwrap();
        assert_eq!(item.custom_background().unwrap().shape, IconShape::Circle);
        assert_eq!(item.custom_image().unwrap().color, "#123456");
        assert!(!toml::to_string(&item).unwrap().contains("style_scope"));

        let mut common = IconStyle::default();
        item.set_style_overrides(&common, false, true);
        assert!(item.custom_background().is_none());
        assert_eq!(item.custom_image().unwrap().color, "#123456");
        common.shape = IconShape::Diamond;
        item.set_style_overrides(&common, true, true);
        assert_eq!(item.custom_background().unwrap().shape, IconShape::Diamond);
        assert_eq!(item.custom_image().unwrap().color, "#123456");
        item.set_style_overrides(&common, true, false);
        common.shape = IconShape::Square;
        assert_eq!(item.style_or(&common).shape, IconShape::Diamond);
        assert_eq!(item.style_or(&common).color, common.color);
        item.set_style_overrides(&common, false, false);
        assert_eq!(item, Item::default());
        assert!(!toml::to_string(&item).unwrap().contains("style"));
        assert!(toml::from_str::<Item>("style_scope = 'invalid'").is_err());
    }

    #[test]
    fn group_roundtrip() {
        let mut c = Config::default();
        let mut s = Item::group("Browsers");
        s.view = StackView::Fan;
        s.children = vec![
            Item::shortcut("A", "C:\\a.exe"),
            Item::web("B", "https://example.com/"),
        ];
        c.items.push(s);
        let mut styled = Item::command("Services", "services.msc");
        styled.admin = true;
        styled.style = Some(IconStyle {
            shape: IconShape::Squircle,
            ..Default::default()
        });
        c.items.push(styled);
        let text = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(c, back);
        assert_eq!(text.matches("view =").count(), 1);
        assert_eq!(text.matches("admin =").count(), 1);
    }

    #[test]
    fn folder_options_are_per_stack_and_old_files_stay_as_they_are() {
        let old = "[[items]]\nkind = \"stack\"\ntarget = 'C:\\Tools'\nview = \"fan\"\n";
        let mut cfg = Config::from_toml(old).unwrap();
        assert_eq!(cfg.items[0].folder, FolderOptions::default());
        assert!(cfg.items[0].folder.folders_first && !cfg.items[0].folder.navigate);
        assert!(!toml::to_string_pretty(&cfg).unwrap().contains("folder"));

        let mut downloads = Item::stack("Downloads", r"C:\Downloads");
        downloads.view = StackView::List;
        downloads.folder = FolderOptions {
            sort: StackSort::Modified,
            descending: true,
            folders_first: false,
            show: StackShow::Files,
            extensions: "PDF、xlsx".into(),
            show_modified: true,
            show_size: true,
            navigate: true,
        };
        let mut group = Item::group("Tools");
        group.children = vec![Item::shortcut("b", "b"), Item::shortcut("a", "a")];
        cfg.items.extend([downloads, group]);
        let back = Config::from_toml(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert_eq!(back, cfg);
        assert_eq!(back.items[0].view, StackView::Fan);
        assert_eq!(back.items[0].folder, FolderOptions::default());

        // One changed option does not reset the others to something else than the default.
        let one = Config::from_toml(&format!("{old}[items.folder]\nsort = \"size\"\n")).unwrap();
        assert_eq!(
            one.items[0].folder,
            FolderOptions { sort: StackSort::Size, ..Default::default() }
        );
        assert!(Config::from_toml(&format!("{old}[items.folder]\nsort = \"color\"\n")).is_err());
    }

    #[test]
    fn old_stacks_become_groups() {
        let text = "[[items]]\nkind = \"stack\"\ntitle = \"S\"\n\n[[items.children]]\nkind = \"shortcut\"\ntitle = \"a\"\ntarget = \"a\"\n\n\
                    [[items]]\nkind = \"stack\"\ntitle = \"F\"\ntarget = 'C:\\x'\n";
        let c = toml::from_str::<Config>(text).unwrap().sanitized();
        assert_eq!(c.items[0].kind, ItemKind::Group);
        assert_eq!(c.items[0].children.len(), 1);
        assert_eq!(c.items[1].kind, ItemKind::Stack);
        assert!(c.items[1].is_folder_stack());
    }

    #[test]
    fn nested_groups_are_flattened() {
        let mut inner = Item::group("inner");
        inner.children = vec![Item::shortcut("x", "x")];
        let folder = Item::stack("folder", "C:\\f");
        let mut outer = Item::group("outer");
        outer.children = vec![Item::shortcut("a", "a"), Item::separator(), inner, folder];
        let mut plain = Item::shortcut("p", "p");
        plain.children = vec![Item::shortcut("junk", "junk")];
        let c = Config {
            items: vec![outer, plain],
            ..Default::default()
        }
        .sanitized();
        let titles: Vec<_> = c.items[0]
            .children
            .iter()
            .map(|i| i.title.as_str())
            .collect();
        assert_eq!(titles, ["a", "x", "folder"]);
        assert_eq!(c.items[0].children[2].kind, ItemKind::Shortcut);
        assert!(c.items[1].children.is_empty());
    }

    #[test]
    fn web_urls() {
        assert!(is_web_url("https://example.com"));
        assert!(!is_web_url("C:\\x"));
        assert_eq!(
            Item::shortcut("x", "http://a.example/").web_url(),
            Some("http://a.example/")
        );
        assert_eq!(Item::shortcut("x", "C:\\a.exe").web_url(), None);
    }

    #[test]
    fn colors() {
        assert_eq!(parse_color("#FF8000"), [255, 128, 0]);
        assert_eq!(format_color([1, 2, 255]), "#0102FF");
        assert_eq!(parse_color("junk"), [255, 255, 255]);
        assert_eq!(try_parse_color("#ああ"), None);
    }

    #[test]
    fn dock_background_compat_and_none() {
        let def = Config::default();
        assert_eq!(def.style.background_mode(), DockBackground::Glass);

        let legacy: Config = toml::from_str("[style]\nskin = \"Aero\"\n").unwrap();
        assert_eq!(legacy.style.background_mode(), DockBackground::Skin);

        let mut no_bg = legacy.clone();
        no_bg.style.background = Some(DockBackground::None);
        let text = toml::to_string_pretty(&no_bg).unwrap();
        assert!(text.contains("background = \"none\""));
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.style.background_mode(), DockBackground::None);
        assert_eq!(back.style.skin, "Aero");
    }

    #[test]
    fn scroll_options_and_boundary_roundtrip() {
        let mut c = Config::default();
        c.icons.max_visible = 6;
        c.icons.scroll_buttons = true;
        c.icons.scroll_wheel = false;
        c.icons.scroll_cursor = true;
        c.items.insert(1, Item::scroll_boundary());
        c.items.push(Item::scroll_boundary());
        let text = toml::to_string_pretty(&c).unwrap();
        let back = toml::from_str::<Config>(&text).unwrap().sanitized();
        assert!(back.icons.scroll_buttons);
        assert!(!back.icons.scroll_wheel);
        assert!(back.icons.scroll_cursor);
        assert_eq!(back.items[1].kind, ItemKind::ScrollBoundary);
        assert!(back.items[1].kind.is_divider());
        let legacy: Config = toml::from_str("[icons]\nmax_visible = 8\n").unwrap();
        assert!(legacy.icons.scroll_buttons);
        assert!(legacy.icons.scroll_wheel);
        assert!(!legacy.icons.scroll_cursor);
    }

    #[test]
    fn scroll_bounds_splits_prefix_middle_suffix() {
        assert_eq!(scroll_bounds(&[0, 0, 0], |&x| x == 1), (0, 3));
        assert_eq!(scroll_bounds(&[0, 1, 0, 0], |&x| x == 1), (2, 4));
        assert_eq!(scroll_bounds(&[0, 1, 0, 0, 1, 0], |&x| x == 1), (2, 4));
        assert_eq!(scroll_bounds(&[0, 1, 1, 0], |&x| x == 1), (2, 2));
        let mut g = Item::group("G");
        g.children = vec![Item::shortcut("a", "a"), Item::scroll_boundary()];
        let c = Config {
            items: vec![g],
            ..Default::default()
        }
        .sanitized();
        assert_eq!(c.items[0].children.len(), 1);
    }
}
