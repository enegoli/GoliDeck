//! The built-in pictures of widgets.

use crate::config::{Widget, WidgetAction, WidgetCategory};

/// Marks an image source as one of these pictures. The action follows.
pub const PREFIX: &str = "widget:";

pub fn spec(widget: &Widget) -> String {
    format!("{PREFIX}{}", widget.action().map_or("", WidgetAction::key))
}

const SPEAKER: &str = r#"<path d="M3.5 9.5v5H7l4.5 4v-13L7 9.5z" fill="currentColor"/>"#;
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
    }
}

fn plate_color(category: Option<WidgetCategory>) -> &'static str {
    match category {
        Some(WidgetCategory::Deck) => "#5b62e8",
        Some(WidgetCategory::Volume) => "#0f9a89",
        Some(WidgetCategory::Microphone) => "#d9444c",
        Some(WidgetCategory::Media) => "#8a4bc4",
        Some(WidgetCategory::Window) => "#1f7fdb",
        Some(WidgetCategory::Desktop) => "#d9730d",
        Some(WidgetCategory::System) => "#5a6672",
        None => "#8b8f94",
    }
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
        assert_eq!(spec(&Widget { action: "coffee".into(), ..Default::default() }), PREFIX);
    }
}
