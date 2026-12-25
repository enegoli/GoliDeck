//! The built-in pictures of widgets.

use golideck_core::weather::Sky;

use crate::config::{Widget, WidgetAction, WidgetCategory};

/// Marks an image source as one of these pictures. The action follows.
pub const PREFIX: &str = "widget:";

pub fn spec(widget: &Widget) -> String {
    format!("{PREFIX}{}", widget.action().map_or("", WidgetAction::key))
}

const SPEAKER: &str = r#"<path d="M3.5 9.5v5H7l4.5 4v-13L7 9.5z" fill="currentColor"/>"#;
const MIC: &str = r#"<rect x="9" y="2.5" width="6" height="11.5" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3.5"/>"#;
const SUN: &str = r#"<circle cx="12" cy="12" r="4.2"/><path d="M12 2.5v2.2M12 19.3v2.2M2.5 12h2.2M19.3 12h2.2M5.3 5.3l1.5 1.5M17.2 17.2l1.5 1.5M5.3 18.7l1.5-1.5M17.2 6.8l1.5-1.5"/>"#;
const PAGE: &str = r#"<rect x="3.5" y="5" width="17" height="15.5" rx="2.6"/><path d="M3.5 9.5h17M8 2.8v3.4M16 2.8v3.4"/>"#;
const FRAME: &str = r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/>"#;
const SCREEN: &str =
    r#"<rect x="3" y="4" width="18" height="12.5" rx="2"/><path d="M8.5 20.5h7M12 16.5v4"/>"#;

/// Lines on a field of 24 x 24.
fn glyph(action: Option<WidgetAction>) -> String {
    use WidgetAction::*;
    let Some(action) = action else {
        let mark = "M8.5 9a3.5 3.5 0 1 1 5 3.2c-1 .5-1.5 1.1-1.5 2.3M12 18.4v.2";
        return format!(r#"<path d="{mark}"/>"#);
    };
    match action {
        DeckPrevious => {
            r#"<rect x="9.5" y="4.5" width="11.5" height="15" rx="2.2"/><path d="M5.5 8.5L2 12l3.5 3.5"/>"#.into()
        }
        DeckNext => {
            r#"<rect x="3" y="4.5" width="11.5" height="15" rx="2.2"/><path d="M18.5 8.5L22 12l-3.5 3.5"/>"#.into()
        }
        DeckGo => {
            r#"<rect x="3" y="7.5" width="13" height="13" rx="2.2"/><path d="M8 3.5h10.8a2.2 2.2 0 0 1 2.2 2.2v10.8"/><circle cx="9.5" cy="14" r="2" fill="currentColor"/>"#.into()
        }
        DeckList => {
            r#"<path d="M9.5 6H21M9.5 12H21M9.5 18H21M4 6h.2M4 12h.2M4 18h.2"/>"#.into()
        }
        VolumeUp => format!(r#"{SPEAKER}<path d="M15.5 12h6.5M18.75 8.75v6.5"/>"#),
        VolumeDown => format!(r#"{SPEAKER}<path d="M15.5 12h6.5"/>"#),
        VolumeMute => format!(r#"{SPEAKER}<path d="M16 9.25l5.5 5.5M21.5 9.25l-5.5 5.5"/>"#),
        MicMute => {
            r#"<rect x="9" y="2.5" width="6" height="11.5" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3.5M3.5 3.5l17 17"/>"#.into()
        }
        MediaPlay => {
            r#"<path d="M3.5 5.5v13l9.5-6.5z" fill="currentColor"/><path d="M16.5 6v12M21 6v12"/>"#.into()
        }
        MediaPrevious => {
            r#"<path d="M19.5 5.5v13L9.5 12z" fill="currentColor"/><path d="M5 5.5v13"/>"#.into()
        }
        MediaNext => {
            r#"<path d="M4.5 5.5v13l10-6.5z" fill="currentColor"/><path d="M19 5.5v13"/>"#.into()
        }
        MediaStop => {
            r#"<rect x="6" y="6" width="12" height="12" rx="1.5" fill="currentColor"/>"#.into()
        }
        WindowMinimize => format!(r#"{FRAME}<path d="M8 15.5h8"/>"#),
        WindowMaximize => format!(
            r#"{FRAME}<path d="M13.5 8h3.5v3.5M17 8l-3.5 3.5M10.5 16H7v-3.5M7 16l3.5-3.5"/>"#
        ),
        WindowTopmost => {
            r#"<path d="M8.5 3.5h7l-1 6.5 3.5 4H6l3.5-4zM12 14v7"/>"#.into()
        }
        WindowLeft => {
            format!(r#"{FRAME}<rect x="6" y="7" width="5" height="10" rx=".6" fill="currentColor"/>"#)
        }
        WindowRight => {
            format!(r#"{FRAME}<rect x="13" y="7" width="5" height="10" rx=".6" fill="currentColor"/>"#)
        }
        ShowDesktop => SCREEN.into(),
        TaskView => {
            r#"<rect x="3" y="5.5" width="10.5" height="13" rx="1.8"/><path d="M17.5 5.5H21v4.5h-3.5zM17.5 14H21v4.5h-3.5z"/>"#.into()
        }
        Snip => {
            r#"<path d="M4 8.5V6a2 2 0 0 1 2-2h2.5M15.5 4H18a2 2 0 0 1 2 2v2.5M20 15.5V18a2 2 0 0 1-2 2h-2.5M8.5 20H6a2 2 0 0 1-2-2v-2.5M8.5 12h7M12 8.5v7"/>"#.into()
        }
        TaskManager => format!(r#"{FRAME}<path d="M6 13h2.5L10.5 8.5l3 7.5 2-3H18"/>"#),
        VolumeMixer => {
            r#"<path d="M6 4v16M12 4v16M18 4v16"/><circle cx="6" cy="15" r="2" fill="currentColor"/><circle cx="12" cy="8" r="2" fill="currentColor"/><circle cx="18" cy="13" r="2" fill="currentColor"/>"#.into()
        }
        DisplaySettings => {
            format!(r#"{SCREEN}<circle cx="12" cy="10.25" r="2.4" fill="currentColor"/>"#)
        }
        Clock => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5.2l3.4 2"/>"#.into(),
        AnalogClock => {
            r#"<circle cx="12" cy="12" r="9"/><path d="M12 3.5v2M12 18.5v2M3.5 12h2M18.5 12h2M12 12l3.2-4M12 12l-2.6-1.5"/>"#.into()
        }
        Date => format!(r#"{PAGE}<path d="M7.5 13h9M7.5 16.75h5.5"/>"#),
        Calendar => format!(
            r#"{PAGE}<path d="M7.8 13h.2M12 13h.2M16.2 13h.2M7.8 17h.2M12 17h.2"/>"#
        ),
        Week => {
            r#"<rect x="2.5" y="6.5" width="19" height="11" rx="2.4"/><path d="M6.3 11v2.5M17.7 11v2.5"/><circle cx="12" cy="12.2" r="2.3" fill="currentColor"/>"#.into()
        }
        WorldClock => {
            r#"<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c5.4 5 5.4 13 0 18M12 3c-5.4 5-5.4 13 0 18"/>"#.into()
        }
        DayProgress => {
            r#"<path d="M3 18.5h18M6.5 18.5a5.5 5.5 0 0 1 11 0M12 5v3M4.6 9.6l1.8 1.8M19.4 9.6l-1.8 1.8"/>"#.into()
        }
        MonthProgress => {
            format!(r#"{PAGE}<path d="M7.5 15h9" stroke-opacity=".4"/><path d="M7.5 15h5"/>"#)
        }
        YearProgress => r#"<path d="M12 3a9 9 0 1 1-8.6 6.4M12 7.5v4.7l3 1.8"/>"#.into(),
        Volume => format!(r#"{SPEAKER}<path d="M15 9a4.2 4.2 0 0 1 0 6M17.8 6.2a8.2 8.2 0 0 1 0 11.6"/>"#),
        Microphone => MIC.into(),
        NowPlaying => {
            r#"<path d="M9 18V5.8L19.5 3.5v12.2"/><circle cx="6.4" cy="18" r="2.6" fill="currentColor"/><circle cx="16.9" cy="15.7" r="2.6" fill="currentColor"/>"#.into()
        }
        System => r#"<path d="M4.6 18.5a9 9 0 1 1 14.8 0M12 14l4-5"/><circle cx="12" cy="14" r="1.6" fill="currentColor"/>"#.into(),
        Cpu => {
            r#"<rect x="6" y="6" width="12" height="12" rx="2"/><rect x="9.8" y="9.8" width="4.4" height="4.4" rx=".6" fill="currentColor"/><path d="M9.5 2.8V6M14.5 2.8V6M9.5 18v3.2M14.5 18v3.2M2.8 9.5H6M2.8 14.5H6M18 9.5h3.2M18 14.5h3.2"/>"#.into()
        }
        Memory => {
            r#"<path d="M3 7h18v3.2a1.8 1.8 0 0 0 0 3.6V17H3v-3.2a1.8 1.8 0 0 0 0-3.6zM8 10.2v3.4M12 10.2v3.4M16 10.2v3.4"/>"#.into()
        }
        Gpu => {
            r#"<rect x="3.5" y="6" width="17.5" height="11" rx="2"/><circle cx="12.2" cy="11.5" r="2.7"/><path d="M3.5 3.5V21M8 17v3M13 17v3"/>"#.into()
        }
        Network => {
            r#"<path d="M8 19V5M4 9l4-4 4 4M16 5v14M12 15l4 4 4-4"/>"#.into()
        }
        Storage => {
            r#"<path d="M5.5 5h13l2.5 8v4.5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V13zM3 13h18M16.8 16.3h.2"/>"#.into()
        }
        Battery => {
            r#"<rect x="2.5" y="7" width="16.5" height="10" rx="2.6"/><path d="M22 10.8v2.4"/><rect x="5.3" y="9.8" width="7.5" height="4.4" rx=".8" fill="currentColor"/>"#.into()
        }
        QuickSettings => {
            r#"<rect x="2.5" y="4.5" width="19" height="6.4" rx="3.2"/><rect x="2.5" y="13.4" width="19" height="6.4" rx="3.2"/><circle cx="17.9" cy="7.7" r="1.5" fill="currentColor"/><circle cx="6.1" cy="16.6" r="1.5" fill="currentColor"/>"#.into()
        }
        Brightness => SUN.into(),
        DarkMode => {
            r#"<circle cx="12" cy="12" r="9"/><path d="M12 3a9 9 0 0 1 0 18z" fill="currentColor"/>"#.into()
        }
        Wifi => {
            r#"<path d="M2.8 9.3a13.2 13.2 0 0 1 18.4 0M6.2 13a8.4 8.4 0 0 1 11.6 0M9.4 16.5a3.9 3.9 0 0 1 5.2 0M12 20v.1"/>"#.into()
        }
        Bluetooth => r#"<path d="M6.5 7.2L17 16.6 12 21V3l5 4.4L6.5 16.8"/>"#.into(),
        KeepAwake => {
            r#"<path d="M5 9.5h11.5v5.2a4.8 4.8 0 0 1-4.8 4.8H9.8A4.8 4.8 0 0 1 5 14.7zM16.5 11h1.6a2.4 2.4 0 0 1 0 4.8h-1.8M8.5 3.5v2.8M12.8 3.5v2.8"/>"#.into()
        }
        Weather => sky(Sky::Partly, true),
        Timer => {
            r#"<path d="M6 3h12M6 21h12M7.5 3v3.5c0 3 4.5 3.6 4.5 5.5s-4.5 2.5-4.5 5.5V21M16.5 3v3.5c0 3-4.5 3.6-4.5 5.5s4.5 2.5 4.5 5.5V21"/>"#.into()
        }
        Stopwatch => {
            r#"<circle cx="12" cy="13.5" r="7.8"/><path d="M9.5 2.5h5M12 2.5v3M12 13.5V9.3M18.6 6l1.4 1.4"/>"#.into()
        }
        Pomodoro => {
            r#"<path d="M12 7.5c5.2-2.4 9 .8 9 5.6 0 4.6-4 7.9-9 7.9s-9-3.3-9-7.9c0-4.8 3.8-8 9-5.6zM12 7.5c0-2.4 1-4 3-5M12 7.5c-1.6-1.6-3.4-2-5.2-1.6"/>"#.into()
        }
        Todo => {
            r#"<path d="M3.2 6.2l1.6 1.6 2.8-3M3.2 16.4L4.8 18l2.8-3M11.5 6.5H21M11.5 16.8H21"/>"#.into()
        }
        Memo => {
            r#"<path d="M5 3.5h14v10.8L13.3 20.5H5zM19 14.3h-5.7v6.2M8.5 8h7M8.5 11.7h4"/>"#.into()
        }
        Clipboard => {
            r#"<path d="M8.5 5H6a1.5 1.5 0 0 0-1.5 1.5V19A1.5 1.5 0 0 0 6 20.5h12a1.5 1.5 0 0 0 1.5-1.5V6.5A1.5 1.5 0 0 0 18 5h-2.5"/><rect x="8.5" y="3" width="7" height="4" rx="1.2"/><path d="M8.5 12h7M8.5 15.8h4.5"/>"#.into()
        }
        Emoji => {
            r#"<circle cx="12" cy="12" r="9"/><path d="M8 14.2a4.8 4.8 0 0 0 8 0M9 9.2v.3M15 9.2v.3"/>"#.into()
        }
        Search => r#"<circle cx="10.5" cy="10.5" r="7"/><path d="M15.8 15.8L21 21"/>"#.into(),
        Notifications => {
            r#"<path d="M5 16.5c1.4-1.3 1.8-3 1.8-6a5.2 5.2 0 0 1 10.4 0c0 3 .4 4.7 1.8 6zM10 20a2.2 2.2 0 0 0 4 0"/>"#.into()
        }
    }
}

fn sky(sky: Sky, daylight: bool) -> String {
    const CLOUD: &str = r#"<path d="M7 15.5a3.8 3.8 0 0 1 .4-7.6 5.2 5.2 0 0 1 10-.2 3.9 3.9 0 0 1 .1 7.8z"/>"#;
    const MOON: &str = r#"<path d="M20 14.6A8.4 8.4 0 0 1 9.4 4a8.4 8.4 0 1 0 10.6 10.6z"/>"#;
    match sky {
        Sky::Clear if daylight => SUN.into(),
        Sky::Clear => MOON.into(),
        Sky::Partly if daylight => {
            r#"<path d="M9 3v1.6M3 9h1.6M4.8 4.8l1.1 1.1M13.2 4.8l-1.1 1.1M5.7 11.6a4 4 0 1 1 7.2-3.4"/><path d="M9.6 20a3.6 3.6 0 0 1 .3-7.2 4.9 4.9 0 0 1 9.3 1 3.2 3.2 0 0 1-.7 6.2z"/>"#.into()
        }
        Sky::Partly => {
            r#"<path d="M14.4 7.4A5.8 5.8 0 0 1 9 2.8a5.8 5.8 0 0 0-3.4 9"/><path d="M9.6 20a3.6 3.6 0 0 1 .3-7.2 4.9 4.9 0 0 1 9.3 1 3.2 3.2 0 0 1-.7 6.2z"/>"#.into()
        }
        Sky::Cloudy => {
            r#"<path d="M7 18.5a4.3 4.3 0 0 1 .4-8.6 5.8 5.8 0 0 1 11.1.6 4 4 0 0 1-.9 8z"/>"#.into()
        }
        Sky::Fog => r#"<path d="M4 7h11M8 11h12M4 15h13M9 19h10"/>"#.into(),
        Sky::Drizzle => format!(r#"{CLOUD}<path d="M9 19v1.6M14.5 19v1.6"/>"#),
        Sky::Rain => format!(r#"{CLOUD}<path d="M8.6 18.5l-1.2 3M12.8 18.5l-1.2 3M17 18.5l-1.2 3"/>"#),
        Sky::Snow => format!(r#"{CLOUD}<path d="M8 19.2v.1M12 19.2v.1M16 19.2v.1M10 22v.1M14 22v.1"/>"#),
        Sky::Thunder => format!(r#"{CLOUD}<path d="M12.6 13.5l-2.6 4h3.4l-2 4"/>"#),
    }
}

/// Signs inside of widgets and their panels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Sign {
    Widget(WidgetAction),
    Sky { sky: Sky, daylight: bool },
    /// A speaker with 0, 1 or 2 waves.
    Speaker(u8),
    Pause,
    Play,
    Device,
    Gear,
    Left,
    Right,
    Check,
    Plus,
    Cross,
    Refresh,
    Skip,
    Flag,
    Bolt,
    Project,
    App,
    Down,
    Up,
}

impl Sign {
    fn lines(self) -> String {
        match self {
            Sign::Widget(action) => glyph(Some(action)),
            Sign::Sky { sky: s, daylight } => sky(s, daylight),
            Sign::Speaker(0) => SPEAKER.into(),
            Sign::Speaker(1) => format!(r#"{SPEAKER}<path d="M15 9a4.2 4.2 0 0 1 0 6"/>"#),
            Sign::Speaker(_) => glyph(Some(WidgetAction::Volume)),
            Sign::Pause => {
                r#"<rect x="6" y="5" width="4" height="14" rx="1" fill="currentColor"/><rect x="14" y="5" width="4" height="14" rx="1" fill="currentColor"/>"#.into()
            }
            Sign::Play => r#"<path d="M7.5 5v14l11-7z" fill="currentColor"/>"#.into(),
            Sign::Device => {
                r#"<path d="M4 14.5V12a8 8 0 0 1 16 0v2.5"/><rect x="3" y="14" width="4.6" height="6.5" rx="1.6" fill="currentColor"/><rect x="16.4" y="14" width="4.6" height="6.5" rx="1.6" fill="currentColor"/>"#.into()
            }
            Sign::Gear => {
                r#"<circle cx="12" cy="12" r="3.1"/><circle cx="12" cy="12" r="6.6"/><path d="M12 5.4V2.8M12 21.2v-2.6M5.4 12H2.8M21.2 12h-2.6M7.3 7.3L5.5 5.5M18.5 18.5l-1.8-1.8M7.3 16.7l-1.8 1.8M18.5 5.5l-1.8 1.8"/>"#.into()
            }
            Sign::Left => r#"<path d="M14.5 6l-6 6 6 6"/>"#.into(),
            Sign::Right => r#"<path d="M9.5 6l6 6-6 6"/>"#.into(),
            Sign::Check => r#"<path d="M5 12.5l4.7 4.7L19.2 7.5"/>"#.into(),
            Sign::Plus => r#"<path d="M12 5v14M5 12h14"/>"#.into(),
            Sign::Cross => r#"<path d="M6 6l12 12M18 6L6 18"/>"#.into(),
            Sign::Refresh => r#"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3M19.7 3.5v4.2h-4.2"/>"#.into(),
            Sign::Skip => r#"<path d="M5 5.5v13l9.5-6.5zM18.5 5.5v13" fill="currentColor"/>"#.into(),
            Sign::Flag => r#"<path d="M5.5 21V4M5.5 4.5h12.8l-3 4 3 4H5.5"/>"#.into(),
            Sign::Bolt => r#"<path d="M13 2.5L5.5 13.5H12l-1 8 7.5-11H12z" fill="currentColor"/>"#.into(),
            Sign::Project => {
                r#"<rect x="2.5" y="4" width="13" height="9.5" rx="1.8"/><path d="M19 8.5h.7a1.8 1.8 0 0 1 1.8 1.8v7.9a1.8 1.8 0 0 1-1.8 1.8H9.8A1.8 1.8 0 0 1 8 18.2v-.7"/>"#.into()
            }
            Sign::App => r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2.6"/><path d="M3.5 9h17"/>"#.into(),
            Sign::Down => r#"<path d="M12 4v15M6 13l6 6 6-6"/>"#.into(),
            Sign::Up => r#"<path d="M12 20V5M6 11l6-6 6 6"/>"#.into(),
        }
    }

    pub fn svg(self) -> String {
        frame("", "", self.lines(), "currentColor", 1.9)
    }
}

fn frame(attributes: &str, back: &str, lines: String, line: &str, width: f32) -> String {
    format!(
        r#"<svg viewBox="0 0 24 24"{attributes}>{back}<g fill="none" stroke="{line}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round">{lines}</g></svg>"#
    )
}

/// Color of the tiles of a category.
pub fn category_color(category: Option<WidgetCategory>) -> [u8; 3] {
    match category {
        Some(WidgetCategory::Clock) => [0x3a, 0x62, 0xd8],
        Some(WidgetCategory::Sound) => [0x0f, 0x9a, 0x89],
        Some(WidgetCategory::Media) => [0x8a, 0x4b, 0xc4],
        Some(WidgetCategory::System) => [0x5a, 0x66, 0x72],
        Some(WidgetCategory::Connect) => [0x1c, 0x86, 0xb8],
        Some(WidgetCategory::Tools) => [0xc9, 0x4f, 0x7c],
        Some(WidgetCategory::Deck) => [0x5b, 0x62, 0xe8],
        Some(WidgetCategory::Window) => [0x1f, 0x7f, 0xdb],
        Some(WidgetCategory::Desktop) => [0xd9, 0x73, 0x0d],
        None => [0x8b, 0x8f, 0x94],
    }
}

fn plate_color(category: Option<WidgetCategory>) -> String {
    let [r, g, b] = category_color(category);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// White on a plate in the color of the category, or only the lines in a color that the
/// user has chosen.
pub fn svg(key: &str, plate: bool) -> String {
    let action = WidgetAction::from_key(key);
    let (back, place, color) = if plate {
        let color = plate_color(action.map(WidgetAction::category));
        (
            format!(
                r##"<rect x=".75" y=".75" width="22.5" height="22.5" rx="5.6" fill="{color}" stroke="none"/><path d="M.75 12V6.35a5.6 5.6 0 0 1 5.6-5.6h11.3a5.6 5.6 0 0 1 5.6 5.6V12z" fill="#ffffff" fill-opacity=".12" stroke="none"/>"##
            ),
            r#" transform="translate(12 12) scale(.62) translate(-12 -12)""#,
            r##" color="#ffffff""##,
        )
    } else {
        (String::new(), "", "")
    };
    let glyph = glyph(action);
    let glyph = if plate { glyph.replace("currentColor", "#ffffff") } else { glyph };
    let line = if plate { "#ffffff" } else { "currentColor" };
    format!(
        r#"<svg viewBox="0 0 24 24"{color}>{back}<g{place} fill="none" stroke="{line}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{glyph}</g></svg>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vector::render_svg;

    #[test]
    fn every_sign_can_be_drawn() {
        use Sign::*;
        let skies = golideck_core::weather::Sky::ALL
            .into_iter()
            .flat_map(|sky| [true, false].map(|daylight| Sky { sky, daylight }));
        let signs = [
            Speaker(0), Speaker(1), Speaker(2), Pause, Play, Device, Gear, Left, Right, Check, Plus, Cross,
            Refresh, Skip, Flag, Bolt, Project, App, Down, Up,
        ];
        for sign in signs.into_iter().chain(skies).chain(WidgetAction::ALL.map(Widget)) {
            let img = render_svg(&sign.svg(), 48, Some([255; 3])).unwrap();
            let drawn = img.pixels.chunks(4).filter(|p| p[3] > 128).count();
            assert!((40..1600).contains(&drawn), "{sign:?}: {drawn}");
        }
    }

    #[test]
    fn every_widget_has_its_own_picture() {
        let mut seen = Vec::new();
        for key in WidgetAction::ALL.iter().map(|a| a.key()).chain([""]) {
            for plate in [true, false] {
                let color = (!plate).then_some([10, 200, 30]);
                let img = render_svg(&svg(key, plate), 64, color).unwrap();
                assert_eq!((img.width, img.height), (64, 64), "{key}");
                assert!(img.pixels.chunks(4).filter(|p| p[3] > 0).count() > 150, "{key}");
                assert!(!seen.contains(&img.pixels), "{key} looks like another one");
                seen.push(img.pixels);
            }
        }
        assert_eq!(spec(&WidgetAction::Snip.into()), "widget:snip");
        assert_eq!(spec(&crate::config::Widget { action: "coffee".into(), ..Default::default() }), PREFIX);
    }
}
