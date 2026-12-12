//! Pure string parsing for Windows shell `AppsFolder` targets, URL schemes,
//! and registry `DefaultIcon` specifications.

/// Parsing-name prefix of the Applications folder (Start menu apps, Store apps).
pub const APPS_FOLDER: &str = "::{4234D49B-0245-4DF3-B780-3893943456E1}";

/// True for the parsing name of the Applications folder itself.
pub fn is_apps_folder_root(parsing_name: &str) -> bool {
    let p = parsing_name.trim().trim_end_matches('\\');
    p.eq_ignore_ascii_case(APPS_FOLDER) || p.eq_ignore_ascii_case("shell:appsfolder")
}

/// Extracts the AppUserModelID / child parsing name from a `shell:AppsFolder\<id>`
/// or `::{4234D49B-...}\<id>` target.
pub fn apps_folder_id(target: &str) -> Option<&str> {
    let t = target.trim();
    let lower = t.to_ascii_lowercase();
    let rest = if lower.starts_with("shell:appsfolder\\") {
        t.get("shell:appsfolder\\".len()..)?
    } else if lower.starts_with(&APPS_FOLDER.to_ascii_lowercase()) {
        t.get(APPS_FOLDER.len()..)?.strip_prefix('\\')?
    } else {
        return None;
    };
    let id = rest.trim_start_matches('\\');
    (!id.is_empty()).then_some(id)
}

/// True for `shell:AppsFolder\...` targets (apps from the Start menu, Store / MSIX apps).
pub fn is_apps_folder(target: &str) -> bool {
    apps_folder_id(target).is_some()
}

/// `shell:AppsFolder\<id>` for a parsing name inside the Applications folder.
pub fn apps_folder_target(parsing_name: &str) -> Option<String> {
    apps_folder_id(parsing_name).map(|id| format!("shell:AppsFolder\\{id}"))
}

/// Turns a child parsing name known to live inside the Applications folder into
/// `shell:AppsFolder\<id>` (handling both prefixed and bare AppUserModelIDs).
pub fn make_apps_folder_target(id_or_parsing: &str) -> Option<String> {
    if let Some(t) = apps_folder_target(id_or_parsing) {
        return Some(t);
    }
    let id = id_or_parsing.trim().trim_start_matches('\\');
    (!id.is_empty()).then(|| format!("shell:AppsFolder\\{id}"))
}

/// URL scheme of a target ("ms-settings:display" -> "ms-settings"), not for drive paths.
pub fn url_scheme(target: &str) -> Option<String> {
    let (scheme, _) = target.trim().split_once(':')?;
    let ok = scheme.len() >= 2
        && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    ok.then(|| scheme.to_ascii_lowercase())
}

/// Converts an already env-expanded "DefaultIcon" value ("path,index" or "path")
/// into an icon spec ("path?index").
pub fn parse_default_icon_spec(expanded: &str) -> Option<String> {
    let v = expanded.trim().trim_matches('"');
    if v.is_empty() || v.starts_with('@') || v == "%1" {
        return None;
    }
    match v.rsplit_once(',') {
        Some((p, i)) if i.trim().parse::<i32>().is_ok() => {
            Some(format!("{}?{}", p.trim().trim_matches('"'), i.trim()))
        }
        _ => Some(v.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes() {
        assert_eq!(url_scheme("ms-settings:"), Some("ms-settings".into()));
        assert_eq!(url_scheme("ms-settings:display"), Some("ms-settings".into()));
        assert_eq!(url_scheme("C:\\x"), None);
        assert_eq!(url_scheme("cmd"), None);
    }

    #[test]
    fn apps_folder() {
        let p = format!("{APPS_FOLDER}\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App");
        assert_eq!(
            apps_folder_target(&p).as_deref(),
            Some("shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App")
        );
        assert_eq!(
            apps_folder_target("shell:AppsFolder\\Claude_pzs8sxrjxfjjc!Claude").as_deref(),
            Some("shell:AppsFolder\\Claude_pzs8sxrjxfjjc!Claude")
        );
        assert_eq!(apps_folder_id("shell:AppsFolder\\Chrome"), Some("Chrome"));
        assert_eq!(
            apps_folder_id(&p),
            Some("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App")
        );
        assert_eq!(apps_folder_id(APPS_FOLDER), None);
        assert!(is_apps_folder("shell:AppsFolder\\x!y"));
        assert!(!is_apps_folder(APPS_FOLDER));
        assert!(is_apps_folder_root(APPS_FOLDER));
        assert!(is_apps_folder_root("shell:AppsFolder"));
        assert!(!is_apps_folder_root("shell:AppsFolder\\Chrome"));
        assert_eq!(
            make_apps_folder_target("Claude_pzs8sxrjxfjjc!Claude").as_deref(),
            Some("shell:AppsFolder\\Claude_pzs8sxrjxfjjc!Claude")
        );
        assert_eq!(
            make_apps_folder_target("Chrome").as_deref(),
            Some("shell:AppsFolder\\Chrome")
        );
        assert_eq!(
            make_apps_folder_target(&p).as_deref(),
            Some("shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App")
        );
        assert!(apps_folder_target("C:\\x").is_none());
    }

    #[test]
    fn default_icons() {
        assert_eq!(
            parse_default_icon_spec("C:\\a.exe,-3").as_deref(),
            Some("C:\\a.exe?-3")
        );
        assert_eq!(
            parse_default_icon_spec("\"C:\\a b.exe\",0").as_deref(),
            Some("C:\\a b.exe?0")
        );
        assert_eq!(
            parse_default_icon_spec("C:\\a.ico").as_deref(),
            Some("C:\\a.ico")
        );
        assert_eq!(parse_default_icon_spec("@{x}"), None);
    }
}
