//! Shared running-app indicators and window management.

use serde::{Deserialize, Deserializer, Serialize};

use super::try_parse_color;
use crate::i18n::tr;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum IndicatorShape {
    #[default]
    Dot,
    Line,
    Pill,
    Dots,
    Triangle,
    Ring,
    Highlight,
    Glow,
    Badge,
}

impl IndicatorShape {
    pub const ALL: [Self; 9] = [
        Self::Dot,
        Self::Line,
        Self::Pill,
        Self::Dots,
        Self::Triangle,
        Self::Ring,
        Self::Highlight,
        Self::Glow,
        Self::Badge,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dot => tr("Dot", "点"),
            Self::Line => tr("Line", "線"),
            Self::Pill => tr("Pill", "カプセル"),
            Self::Dots => tr("Dots", "複数の点"),
            Self::Triangle => tr("Triangle", "三角形"),
            Self::Ring => tr("Ring", "リング"),
            Self::Highlight => tr("Highlight", "ハイライト"),
            Self::Glow => tr("Glow", "グロー"),
            Self::Badge => tr("Badge", "バッジ"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum IndicatorSide {
    #[default]
    Auto,
    Edge,
    Center,
    Top,
    Bottom,
    Left,
    Right,
}

impl IndicatorSide {
    pub const ALL: [Self; 7] = [
        Self::Auto,
        Self::Edge,
        Self::Center,
        Self::Top,
        Self::Bottom,
        Self::Left,
        Self::Right,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => tr("Automatic", "自動"),
            Self::Edge => tr("Toward screen edge", "画面の端側"),
            Self::Center => tr("Toward screen center", "画面の中央側"),
            Self::Top => tr("Top", "上"),
            Self::Bottom => tr("Bottom", "下"),
            Self::Left => tr("Left", "左"),
            Self::Right => tr("Right", "右"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum IndicatorColor {
    #[default]
    Theme,
    Fixed,
    Icon,
}

impl IndicatorColor {
    pub const ALL: [Self; 3] = [Self::Theme, Self::Fixed, Self::Icon];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => tr("Theme", "テーマ"),
            Self::Fixed => tr("Fixed", "固定色"),
            Self::Icon => tr("Icon", "アイコン"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum WindowClick {
    #[default]
    Launch,
    Activate,
    Toggle,
    List,
    Cycle,
}

impl WindowClick {
    pub const ALL: [Self; 5] = [
        Self::Launch,
        Self::Activate,
        Self::Toggle,
        Self::List,
        Self::Cycle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Launch => tr("Launch new", "新規起動"),
            Self::Activate => tr("Activate", "手前に表示"),
            Self::Toggle => tr("Activate / minimize", "表示・最小化を切り替え"),
            Self::List => tr("List multiple windows", "複数のとき一覧を表示"),
            Self::Cycle => tr("Cycle through windows", "順に切り替え"),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum MinimizedView {
    #[default]
    Registered,
    Group,
    Unregistered,
}

impl MinimizedView {
    pub const ALL: [Self; 3] = [Self::Registered, Self::Group, Self::Unregistered];

    pub fn label(self) -> &'static str {
        match self {
            Self::Registered => tr("Registered apps only", "登録アプリのみ"),
            Self::Group => tr("Group all minimized windows", "すべて専用グループに表示"),
            Self::Unregistered => tr(
                "Group unregistered apps only",
                "未登録のみ専用グループに表示",
            ),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum WindowList {
    #[default]
    Text,
    Details,
    Strip,
    Grid,
    Icons,
}

impl WindowList {
    pub const ALL: [Self; 5] = [
        Self::Text,
        Self::Details,
        Self::Strip,
        Self::Grid,
        Self::Icons,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Text => tr("Text", "テキスト"),
            Self::Details => tr("Details", "詳細"),
            Self::Strip => tr("Thumbnail strip", "サムネイル（横一列）"),
            Self::Grid => tr("Thumbnail grid", "サムネイル（グリッド）"),
            Self::Icons => tr("Icons", "アイコン"),
        }
    }

    /// Do not overwrite the user's choice when Lightweight Mode is toggled.
    pub fn effective(self, lightweight: bool) -> Self {
        if lightweight && matches!(self, Self::Strip | Self::Grid) {
            Self::Icons
        } else {
            self
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum WindowSort {
    #[default]
    Recent,
    Title,
    Minimized,
}

impl WindowSort {
    pub const ALL: [Self; 3] = [Self::Recent, Self::Title, Self::Minimized];

    pub fn label(self) -> &'static str {
        match self {
            Self::Recent => tr("Most recent first", "最近使った順"),
            Self::Title => tr("Title", "タイトル順"),
            Self::Minimized => tr("Minimized first", "最小化を先に表示"),
        }
    }
}

// TOML integers are signed. Saturate before narrowing so even an out-of-range
// number can be sanitized without rejecting unrelated settings.
fn read_size<'de, D: Deserializer<'de>>(de: D) -> Result<u32, D::Error> {
    Ok(i64::deserialize(de)?.clamp(0, u32::MAX as i64) as u32)
}

fn read_opacity<'de, D: Deserializer<'de>>(de: D) -> Result<u8, D::Error> {
    Ok(read_size(de)?.min(100) as u8)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct RunningConfig {
    pub indicator: bool,
    pub shape: IndicatorShape,
    pub side: IndicatorSide,
    pub inside: bool,
    pub color_mode: IndicatorColor,
    pub color: String,
    #[serde(deserialize_with = "read_opacity")]
    pub opacity: u8,
    #[serde(deserialize_with = "read_size")]
    pub size: u32,
    #[serde(deserialize_with = "read_size")]
    pub gap: u32,
    pub active: bool,
    pub minimized: bool,
    pub count: bool,

    pub management: bool,
    pub click: WindowClick,
    pub minimized_view: MinimizedView,
    pub list: WindowList,
    /// Glass color of the list. Empty follows the light or dark theme.
    pub list_color: String,
    /// 0 is clear and 100 is opaque.
    #[serde(deserialize_with = "read_opacity")]
    pub list_opacity: u8,
    #[serde(deserialize_with = "read_size")]
    pub icon_size: u32,
    #[serde(deserialize_with = "read_size")]
    pub thumbnail_size: u32,
    #[serde(deserialize_with = "read_size")]
    pub spacing: u32,
    /// Windows per page, not a limit on the number of accessible windows.
    #[serde(deserialize_with = "read_size")]
    pub limit: u32,
    #[serde(deserialize_with = "read_size")]
    pub columns: u32,
    pub titles: bool,
    pub close_button: bool,
    pub sort: WindowSort,
    pub current_monitor: bool,
    pub only_minimized: bool,
    /// Zero disables opening the list on hover.
    #[serde(deserialize_with = "read_size")]
    pub hover_ms: u32,
    pub hover_multiple: bool,
}

impl Default for RunningConfig {
    fn default() -> Self {
        Self {
            indicator: false,
            shape: IndicatorShape::Dot,
            side: IndicatorSide::Auto,
            inside: false,
            color_mode: IndicatorColor::Theme,
            color: "#FFFFFF".into(),
            opacity: 100,
            size: 5,
            gap: 2,
            active: true,
            minimized: true,
            count: false,
            management: false,
            click: WindowClick::Launch,
            minimized_view: MinimizedView::Registered,
            list: WindowList::Text,
            list_color: String::new(),
            list_opacity: 50,
            icon_size: 32,
            thumbnail_size: 160,
            spacing: 8,
            limit: 10,
            columns: 3,
            titles: true,
            close_button: true,
            sort: WindowSort::Recent,
            current_monitor: false,
            only_minimized: false,
            hover_ms: 0,
            hover_multiple: true,
        }
    }
}

impl RunningConfig {
    pub(super) fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub(super) fn sanitize(&mut self) {
        if try_parse_color(&self.color).is_none() {
            self.color = Self::default().color;
        }
        if try_parse_color(&self.list_color).is_none() {
            self.list_color.clear();
        }
        self.opacity = self.opacity.min(100);
        self.list_opacity = self.list_opacity.min(100);
        self.size = self.size.clamp(2, 16);
        self.gap = self.gap.min(12);
        self.icon_size = self.icon_size.clamp(16, 64);
        self.thumbnail_size = self.thumbnail_size.clamp(96, 320);
        self.spacing = self.spacing.clamp(2, 24);
        self.limit = self.limit.clamp(1, 30);
        self.columns = self.columns.clamp(1, 8);
        if self.hover_ms != 0 {
            self.hover_ms = self.hover_ms.clamp(300, 2000);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::*;

    #[test]
    fn lightweight_only_substitutes_thumbnail_views() {
        for choice in WindowList::ALL {
            let expected = match choice {
                WindowList::Strip | WindowList::Grid => WindowList::Icons,
                WindowList::Text | WindowList::Details | WindowList::Icons => choice,
            };
            assert_eq!(choice.effective(true), expected);
            assert_eq!(choice.effective(false), choice);
        }
    }

    #[test]
    fn running_is_opt_in_and_survives_restart() {
        let old = "[icons]\nsize = 72\n[[items]]\ntarget = 'old.lnk'\n";
        let mut cfg = Config::from_toml(old).unwrap();
        assert_eq!(cfg.running, RunningConfig::default());
        assert!(!cfg.running.indicator && !cfg.running.management);
        assert_eq!(cfg.running.click, WindowClick::Launch);
        assert_eq!(cfg.running.list, WindowList::Text);
        assert_eq!(cfg.running.hover_ms, 0);
        assert!(!toml::to_string_pretty(&cfg).unwrap().contains("[running]"));

        cfg.running = RunningConfig {
            indicator: true,
            shape: IndicatorShape::Ring,
            side: IndicatorSide::Right,
            inside: true,
            color_mode: IndicatorColor::Fixed,
            color: "#123abc".into(),
            opacity: 70,
            size: 13,
            gap: 7,
            active: false,
            minimized: false,
            count: true,
            management: true,
            click: WindowClick::List,
            minimized_view: MinimizedView::Unregistered,
            list: WindowList::Grid,
            list_color: "#204060".into(),
            list_opacity: 35,
            icon_size: 41,
            thumbnail_size: 220,
            spacing: 17,
            limit: 20,
            columns: 6,
            titles: false,
            close_button: false,
            sort: WindowSort::Minimized,
            current_monitor: true,
            only_minimized: true,
            hover_ms: 780,
            hover_multiple: false,
        };
        for enabled in [true, false] {
            cfg.running.indicator = enabled;
            cfg.running.management = enabled;
            cfg.effects.lightweight = !enabled;
            let saved = toml::to_string_pretty(&cfg).unwrap();
            let back = Config::from_toml(&saved).unwrap();
            assert_eq!(back, cfg);
            assert_eq!(back.icons.size, 72);
            assert_eq!(back.items, [Item::shortcut("", "old.lnk")]);
        }
    }

    #[test]
    fn running_bounds_and_invalid_color_are_sanitized_without_changing_other_sections() {
        let cfg = Config::from_toml(
            "items = []\n[running]\nopacity = 999\nsize = -1\ngap = 100\ncolor = '#ああ'\n\
             list_color = 'blue'\nlist_opacity = 400\n\
             icon_size = 0\nthumbnail_size = 500\nspacing = 1\nlimit = 0\ncolumns = 99\nhover_ms = 1",
        )
        .unwrap();
        assert!(cfg.items.is_empty());
        let r = &cfg.running;
        assert_eq!((r.opacity, r.size, r.gap), (100, 2, 12));
        assert_eq!(r.color, RunningConfig::default().color);
        assert_eq!((r.list_color.as_str(), r.list_opacity), ("", 100));
        assert_eq!((r.icon_size, r.thumbnail_size, r.spacing), (16, 320, 2));
        assert_eq!((r.limit, r.columns, r.hover_ms), (1, 8, 300));
        assert_eq!(cfg.clone().sanitized(), cfg);

        let r = Config::from_toml(
            "[running]\nopacity = -1\nsize = 99\ngap = -1\nicon_size = 65\nthumbnail_size = 0\n\
             spacing = 99\nlimit = 4294967296\ncolumns = 0\nhover_ms = 9999",
        )
        .unwrap()
        .running;
        assert_eq!((r.opacity, r.size, r.gap), (0, 16, 0));
        assert_eq!((r.icon_size, r.thumbnail_size, r.spacing), (64, 96, 24));
        assert_eq!((r.limit, r.columns, r.hover_ms), (30, 1, 2000));
        for bad in ["click = 'unknown'", "management = 1", "size = 'large'"] {
            assert!(Config::from_toml(&format!("[running]\n{bad}")).is_err());
        }
    }
}
