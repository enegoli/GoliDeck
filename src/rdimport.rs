//! Imports settings, items, icons and skins from an existing RocketDock installation.
//!
//! RocketDock stores its settings in `HKCU\Software\RocketDock` (or in
//! `Settings.ini` next to RocketDock.exe when "portable" mode is enabled).
//! Item images that live in RocketDock's `Icons` folder and all skins are copied
//! into GoliDeck's data folder so RocketDock can be uninstalled afterwards.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_VALUE_TYPE, RRF_RT_ANY, RegGetValueW,
};
use windows::core::HSTRING;

use crate::config::*;

const REG_KEY: &str = "Software\\RocketDock";
const MAX_IMPORT_ITEMS: i64 = 4096;

fn import_count(count: i64) -> Result<usize, String> {
    if !(0..=MAX_IMPORT_ITEMS).contains(&count) {
        return Err(crate::i18n::tr(
            "Invalid RocketDock item count.",
            "RocketDock のアイテム数が不正です。",
        ).into());
    }
    Ok(count as usize)
}

enum Source {
    Registry,
    Ini(HashMap<String, HashMap<String, String>>),
}

impl Source {
    fn get(&self, section: &str, key: &str) -> Option<String> {
        match self {
            Source::Registry => {
                let sub = if section.is_empty() { REG_KEY.to_string() } else { format!("{REG_KEY}\\{section}") };
                reg_string(&sub, key)
            }
            Source::Ini(map) => {
                let sec = if section.is_empty() { "settings" } else { section };
                map.get(&sec.to_lowercase()).and_then(|m| m.get(&key.to_lowercase())).cloned()
            }
        }
    }
    fn num(&self, section: &str, key: &str) -> Option<i64> {
        self.get(section, key).and_then(|s| s.trim().parse::<i64>().ok())
    }
}

fn reg_string(subkey: &str, name: &str) -> Option<String> {
    unsafe {
        let sub = HSTRING::from(subkey);
        let val = HSTRING::from(name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let r = RegGetValueW(HKEY_CURRENT_USER, &sub, &val, RRF_RT_ANY, Some(&mut ty), None, Some(&mut size));
        if r.is_err() {
            return None;
        }
        let mut buf = vec![0u8; size as usize + 4];
        let mut size2 = buf.len() as u32;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            &sub,
            &val,
            RRF_RT_ANY,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size2),
        );
        if r.is_err() {
            return None;
        }
        if ty == REG_DWORD {
            let v = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
            return Some(v.to_string());
        }
        let words: Vec<u16> = buf[..size2 as usize]
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(crate::util::from_wide(&words))
    }
}

fn parse_ini(text: &str) -> HashMap<String, HashMap<String, String>> {
    let mut map: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_lowercase();
        } else if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_lowercase();
            let value = if section == "icons" && key.ends_with("-arguments") {
                v.trim()
            } else {
                v.trim().trim_matches('"')
            };
            map.entry(section.clone()).or_default().insert(key, value.to_string());
        }
    }
    map
}

/// Reads a skin/separator ini (also used by the dock's skin loader).
pub fn read_ini_file(path: &Path) -> HashMap<String, HashMap<String, String>> {
    let bytes = std::fs::read(path).unwrap_or_default();
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let words: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&words)
    } else {
        String::from_utf8_lossy(&bytes).to_string()
    };
    parse_ini(&text)
}

/// Finds the RocketDock installation folder.
pub fn find_install_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"] {
        if let Some(p) = std::env::var_os(var) {
            candidates.push(PathBuf::from(p).join("RocketDock"));
        }
    }
    candidates.into_iter().find(|p| p.join("RocketDock.exe").exists())
}

/// True if RocketDock settings can be found on this PC.
pub fn available() -> bool {
    reg_string(REG_KEY, "IconMin").is_some()
        || find_install_dir().map(|d| d.join("Settings.ini").exists()).unwrap_or(false)
}

fn copy_dir(src: &Path, dst: &Path, overwrite: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let ft = e.file_type()?;
        if ft.is_symlink() {
            continue;
        }
        let name = e.file_name();
        let Some(name_str) = name.to_str() else { continue };
        if !golideck_core::security::path::is_safe_single_name(name_str) {
            continue;
        }
        let from = e.path();
        let to = dst.join(name);
        if ft.is_dir() {
            copy_dir(&from, &to, overwrite)?;
        } else if ft.is_file() && (overwrite || !to.exists()) {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn colorref_to_hex(v: i64) -> String {
    let v = v as u32;
    format_color([(v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8])
}

fn pct(v: i64) -> u8 {
    v.clamp(0, 100) as u8
}

/// Converts an image reference from RocketDock into one for GoliDeck,
/// copying images from RocketDock's folder into GoliDeck's icons folder.
fn convert_image(spec: &str, rd_dir: Option<&Path>) -> String {
    let spec = spec.trim();
    if spec.is_empty() {
        return String::new();
    }
    let (path_part, index_part) = match spec.rsplit_once('?') {
        Some((p, i)) => (p, Some(i)),
        None => (spec, None),
    };
    let p = Path::new(path_part);
    if p.is_absolute() {
        return spec.to_string();
    }
    // Relative to RocketDock's folder, e.g. "Icons\Steam.png".
    if let Some(rd) = rd_dir
        && let Some(src) = golideck_core::security::path::safe_relative(rd, path_part)
            && src.is_file() {
                let rel = p.strip_prefix("Icons").unwrap_or(p);
                let rel_str_raw = rel.to_string_lossy();
                if let Some(dst) = golideck_core::security::path::safe_relative(&crate::paths::icons_dir(), &rel_str_raw) {
                    if let Some(parent) = dst.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    if !dst.exists() {
                        let _ = std::fs::copy(&src, &dst);
                    }
                    let rel_str = format!("icons\\{}", rel.display());
                    return match index_part {
                        Some(i) => format!("{rel_str}?{i}"),
                        None => rel_str,
                    };
                }
            }
    spec.to_string()
}

/// For "Recycle bin (2).png" try to find "Recycle bin (full) (2).png" etc.
fn guess_full_recycle_icon(empty: &str) -> String {
    if empty.is_empty() || empty.contains('?') {
        return String::new();
    }
    let path = crate::paths::resolve(empty);
    let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().to_string()) else {
        return String::new();
    };
    let ext = path.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut candidates = Vec::new();
    if let Some(base) = stem.strip_suffix(" (2)") {
        candidates.push(format!("{base} (full) (2)"));
    }
    candidates.push(format!("{stem} (full)"));
    candidates.push(stem.replace("Empty", "Full").replace("empty", "full"));
    for c in candidates {
        if c == stem {
            continue;
        }
        let p = path.with_file_name(format!("{c}.{ext}"));
        if p.is_file() {
            let rel_parent = Path::new(empty).parent().map(|p| p.to_path_buf()).unwrap_or_default();
            return rel_parent.join(format!("{c}.{ext}")).display().to_string();
        }
    }
    String::new()
}

#[derive(Default)]
pub struct ImportReport {
    pub items: usize,
    pub skipped_docklets: usize,
    pub skins: usize,
}

/// Builds a GoliDeck config from RocketDock's settings. Copies icons and skins.
pub fn import(mode: ShortcutMode) -> Result<(Config, ImportReport), String> {
    let rd_dir = find_install_dir();
    let src = if reg_string(REG_KEY, "IconMin").is_some() {
        Source::Registry
    } else if let Some(ini) = rd_dir.as_ref().map(|d| d.join("Settings.ini")).filter(|p| p.exists()) {
        Source::Ini(read_ini_file(&ini))
    } else {
        return Err(
            crate::i18n::tr(
                "RocketDock settings were not found.",
                "RocketDock の設定が見つかりませんでした。",
            )
            .into(),
        );
    };

    let mut cfg = Config::default();
    cfg.settings.shortcut_mode = mode;
    let mut report = ImportReport::default();

    // --- Position ---
    if let Some(side) = src.num("", "Side") {
        cfg.position.edge = match side {
            0 => Edge::Top,
            2 => Edge::Left,
            3 => Edge::Right,
            _ => Edge::Bottom,
        };
    }
    if let Some(m) = src.num("", "Monitor") {
        let mons = crate::monitors::enumerate();
        let idx = m.max(0) as usize;
        cfg.position.monitor_index = idx;
        if let Some(mon) = mons.get(idx) {
            cfg.position.monitor_name = mon.name.clone();
        }
    }
    if let Some(v) = src.num("", "Offset") {
        cfg.position.edge_offset = v as i32;
    }
    if let Some(v) = src.num("", "zOrderMode") {
        cfg.position.layering = match v {
            1 => Layering::Normal,
            2 => Layering::Bottom,
            _ => Layering::Topmost,
        };
    }

    // --- Icons ---
    if let Some(v) = src.num("", "IconMin") {
        cfg.icons.size = v as u32;
    }
    if let Some(v) = src.num("", "IconMax") {
        cfg.icons.zoom_size = v as u32;
    }
    if let Some(v) = src.num("", "ZoomWidth") {
        cfg.icons.zoom_width = v as f32;
    }
    if let Some(v) = src.num("", "ZoomTicks") {
        cfg.icons.zoom_duration_ms = v as u32;
    }
    if let Some(v) = src.num("", "HoverFX") {
        cfg.icons.zoom_effect = match v {
            0 => ZoomEffect::None,
            2 => ZoomEffect::Plateau,
            _ => ZoomEffect::Bubble,
        };
    }
    if let Some(v) = src.num("", "IconOpacity") {
        cfg.icons.opacity = pct(v);
    }
    if let Some(v) = src.num("", "ZoomOpaque") {
        cfg.icons.zoom_opaque = v != 0;
    }

    // --- Style ---
    if let Some(rd) = &rd_dir {
        let skins = rd.join("Skins");
        if let Ok(rdir) = std::fs::read_dir(&skins) {
            for e in rdir.flatten() {
                if e.path().is_dir() {
                    let dst = crate::paths::data_dir().join("skins").join(e.file_name());
                    if copy_dir(&e.path(), &dst, false).is_ok() {
                        report.skins += 1;
                    }
                }
            }
        }
        // RocketDock's own default skin.
        let def = rd.join("Defaults").join("DefaultSkin");
        if def.is_dir() {
            let _ = copy_dir(&def, &crate::paths::data_dir().join("skins").join("RocketDock Default"), false);
        }
    }
    if let Some(theme) = src.get("", "Theme") {
        let theme = theme.trim().to_string();
        cfg.style.skin = if crate::paths::find_skin_dir(&theme).is_some() { theme } else { String::new() };
    }
    if let Some(v) = src.num("", "ThemeOpacity") {
        cfg.style.skin_opacity = pct(v);
    }
    if let Some(v) = src.num("", "HideLabels") {
        cfg.style.label_mode = if v == 0 { LabelMode::Hover } else { LabelMode::Never };
    }
    if let Some(v) = src.get("", "FontName")
        && !v.trim().is_empty() {
            cfg.style.font_family = v.trim().to_string();
        }
    if let Some(v) = src.num("", "FontSize") {
        cfg.style.font_size = (v.unsigned_abs() as f32).clamp(6.0, 72.0);
    }
    if let Some(v) = src.num("", "FontFlags") {
        cfg.style.font_bold = v & 1 != 0;
        cfg.style.font_italic = v & 2 != 0;
    }
    if let Some(v) = src.num("", "FontColor") {
        cfg.style.font_color = colorref_to_hex(v);
    }
    if let Some(v) = src.num("", "FontOutlineColor") {
        cfg.style.outline_color = colorref_to_hex(v);
    }
    if let Some(v) = src.num("", "FontOutlineOpacity") {
        cfg.style.outline_opacity = pct(v);
    }
    if let Some(v) = src.num("", "FontShadowColor") {
        cfg.style.shadow_color = colorref_to_hex(v);
    }
    if let Some(v) = src.num("", "FontShadowOpacity") {
        cfg.style.shadow_opacity = pct(v);
    }

    // --- Behavior ---
    if let Some(v) = src.num("", "AutoHide") {
        cfg.behavior.auto_hide = v != 0;
    }
    if let Some(v) = src.num("", "AutoHideDelay") {
        cfg.behavior.auto_hide_delay_ms = v.max(0) as u32;
    }
    if let Some(v) = src.num("", "AutoHideTicks") {
        cfg.behavior.auto_hide_duration_ms = v.max(0) as u32;
    }
    if let Some(v) = src.num("", "MouseActivate") {
        cfg.behavior.popup_on_mouseover = v != 0;
    }
    if let Some(v) = src.num("", "PopupDelay") {
        cfg.behavior.popup_delay_ms = v.max(0) as u32;
    }
    if let Some(v) = src.num("", "IconActivationFX") {
        cfg.behavior.click_effect = if v == 0 { ClickEffect::None } else { ClickEffect::Bounce };
    }
    if let Some(v) = src.num("", "LockIcons") {
        cfg.behavior.lock_items = v != 0;
    }
    if let Some(v) = src.get("", "HotKey-Toggle") {
        cfg.behavior.toggle_hotkey = v.trim().replace("Control", "Ctrl");
    }

    let items = import_items(&src, rd_dir.as_deref(), mode, &mut report)?;
    if !items.is_empty() {
        report.items = items.len();
        cfg.items = items;
    }
    Ok((cfg.sanitized(), report))
}

fn import_items(
    src: &Source, rd_dir: Option<&Path>, mode: ShortcutMode, report: &mut ImportReport,
) -> Result<Vec<Item>, String> {
    let count = import_count(src.num("Icons", "count").unwrap_or(0))?;
    let mut items = Vec::new();
    for i in 0..count {
        let g = |k: &str| src.get("Icons", &format!("{i}-{k}")).unwrap_or_default();
        if g("IsSeparator").trim() == "1" {
            items.push(Item::separator());
            continue;
        }
        if !g("DockletFile").trim().is_empty() {
            report.skipped_docklets += 1;
            continue;
        }
        let command = g("Command");
        let title = g("Title");
        let icon = convert_image(&g("FileName"), rd_dir);
        let icon2 = convert_image(&g("FileName2"), rd_dir);
        let run = match g("ShowCmd").trim() {
            "1" => RunMode::Minimized,
            "2" => RunMode::Maximized,
            _ => RunMode::Normal,
        };
        let lower = command.trim().to_lowercase();
        let kind = if lower == "[recyclebin]" {
            ItemKind::RecycleBin
        } else if lower.starts_with('[') && (lower.contains("setting") || lower.contains("option")) {
            ItemKind::Settings
        } else if lower.starts_with('[') && (lower.contains("quit") || lower.contains("exit")) {
            ItemKind::Quit
        } else {
            ItemKind::Shortcut
        };
        let mut item = Item {
            kind,
            title,
            target: if kind == ItemKind::Shortcut { command } else { String::new() },
            args: g("Arguments"),
            workdir: g("WorkingDirectory"),
            icon,
            icon2,
            run,
            ..Default::default()
        };
        if item.kind == ItemKind::RecycleBin && item.icon2.is_empty() {
            item.icon2 = guess_full_recycle_icon(&item.icon);
        }
        if crate::shortcuts::is_shortcut(&item)
            && let Some(dir) = rd_dir
            && let Some(path) = golideck_core::security::path::safe_relative(dir, &item.target)
            && !item.target.contains('%')
        {
            item.target = path.to_string_lossy().into_owned();
        }
        items.push(crate::shortcuts::register(item, mode)?);
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_rocketdock_links_use_the_same_registration_policy() {
        let dir = std::env::temp_dir().join(format!("gd-rocket-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("Site.url");
        std::fs::write(&path, "[InternetShortcut]\nURL=https://example.org/").unwrap();
        let src = Source::Ini(parse_ini(
            "[Icons]\ncount=2\n0-Command=Site.url\n0-Title=日本語\n0-FileName=C:\\My Icons\\test.png\n1-IsSeparator=1"
        ));
        let load = |mode| import_items(&src, Some(&dir), mode, &mut ImportReport::default()).unwrap();
        let original = load(ShortcutMode::Reference);
        let resolved = load(ShortcutMode::Automatic);
        assert_eq!(Path::new(&original[0].target), path);
        assert_eq!(resolved[0].title, "日本語");
        assert_eq!(resolved[0].kind, ItemKind::Web);
        assert_eq!(resolved[0].target, "https://example.org/");
        assert_eq!(resolved[0].icon, r"C:\My Icons\test.png");
        assert_eq!(resolved[1], Item::separator());
        assert!(path.is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bounds_item_count_before_import() {
        assert_eq!(import_count(3), Ok(3));
        assert!(import_count(MAX_IMPORT_ITEMS).is_ok());
        assert!(import_count(-1).is_err());
        assert!(import_count(i64::MAX).is_err());
    }

    #[test]
    fn preserves_rocketdock_quoted_arguments() {
        let m = parse_ini("[Icons]\n0-Arguments=\"C:\\日本 語\" \"2\"\n");
        assert_eq!(m["icons"]["0-arguments"], r#""C:\日本 語" "2""#);
    }

    #[test]
    fn ini_parsing() {
        let m = parse_ini("[Background]\nImage        = bg.png\nLeftMargin\t=\t8\n");
        assert_eq!(m["background"]["image"], "bg.png");
        assert_eq!(m["background"]["leftmargin"], "8");
    }

    #[test]
    fn colorref() {
        // RocketDock stores colors as COLORREF (0x00BBGGRR).
        assert_eq!(colorref_to_hex(16777215), "#FFFFFF");
        assert_eq!(colorref_to_hex(0x0000FF), "#FF0000");
    }
}
