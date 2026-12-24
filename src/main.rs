//! GoliDeck – a lightweight application dock for Windows.
//!
//! `GoliDeck.exe`                      starts the dock
//! `GoliDeck.exe --settings [--item N]` opens the settings window
//! `GoliDeck.exe --settings --new web|command|group|shortcut --at N`  opens it to add an item
//! `GoliDeck.exe --settings --page dock`  opens it at a tab (items, icons, dock, general; older page names also work)
//! `GoliDeck.exe --settings --ui-script steps.txt`  (debug builds) drives the window from a script and saves screenshots
//! `GoliDeck.exe --import-rocketdock`  imports RocketDock's settings into config.toml
//! `GoliDeck.exe --render-test out.png [hover 0..1] [edge]`  renders a frame to a PNG (diagnostics)
//! `GoliDeck.exe --stack-test out.png N [edge]`  renders the popup of stack item N (diagnostics)
//! `GoliDeck.exe --fs-check out.txt`   writes the fullscreen detection result (diagnostics)

#![windows_subsystem = "windows"]

mod apps;
mod autostart;
mod config;
mod dock;
mod i18n;
mod iconlib;
mod images;
mod ipc;
mod json;
mod monitors;
mod net;
mod paths;
mod rdimport;
mod resolve;
mod settings;
mod shortcuts;
mod util;
mod vector;
mod watch;
mod web;

fn main() {
    i18n::apply(i18n::LanguageMode::Auto);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |name: &str| args.iter().position(|a| a == name);
    if let Some(i) = arg("--render-test") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| "render-test.png".into());
        let hover = args.get(i + 2).and_then(|s| s.parse::<f32>().ok());
        let edge = args.get(i + 3).and_then(|s| match s.as_str() {
            "top" => Some(config::Edge::Top),
            "left" => Some(config::Edge::Left),
            "right" => Some(config::Edge::Right),
            "bottom" => Some(config::Edge::Bottom),
            _ => None,
        });
        if let Err(e) = dock::render_test(&out, hover, edge) {
            util::log(&format!("render test failed: {e}"));
            std::process::exit(1);
        }
        return;
    }
    if let Some(i) = arg("--stack-test") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| "stack-test.png".into());
        let idx = args.get(i + 2).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        let edge = args.get(i + 3).and_then(|s| match s.as_str() {
            "top" => Some(config::Edge::Top),
            "left" => Some(config::Edge::Left),
            "right" => Some(config::Edge::Right),
            "bottom" => Some(config::Edge::Bottom),
            _ => None,
        });
        let option = |name: &str| arg(name).and_then(|i| args.get(i + 1)).map(String::as_str);
        let path: Vec<&str> = option("--path").map_or(Vec::new(), |p| p.split('\\').collect());
        if let Err(e) = dock::stack_test(&out, idx, edge, &path, option("--search")) {
            util::log(&format!("stack test failed: {e}"));
            std::process::exit(1);
        }
        return;
    }
    if let Some(i) = arg("--fs-check") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| "fs-check.txt".into());
        if let Err(e) = dock::fs_check(&out) {
            util::log(&format!("fs check failed: {e}"));
            std::process::exit(1);
        }
        return;
    }
    if arg("--import-rocketdock").is_some() {
        let mut file = config::ConfigFile::new();
        let Ok(original) = file.before_replacement() else {
            util::log("RocketDock import: cannot verify current configuration");
            std::process::exit(1);
        };
        let mode = original.shortcut_mode();
        match rdimport::import(mode) {
            Ok((cfg, _)) => {
                match file.replace_confirmed(&cfg, &original) {
                    Ok(Some(_)) => util::log("configuration backed up before import"),
                    Ok(None) => {}
                    Err(e) => {
                        util::log(&format!("RocketDock import: backup or save failed: {:?}", e.kind()));
                        std::process::exit(1);
                    }
                }
                ipc::notify_dock_reload();
            }
            Err(_) => {
                util::log("RocketDock import failed");
                std::process::exit(1);
            }
        }
        return;
    }
    // Work from our own data folder: the folder the exe was started from (Downloads,
    // say) must not be searched for programs launched by name.
    let _ = std::env::set_current_dir(paths::data_dir());
    if arg("--settings").is_some() {
        preload_delayed_dlls();
        let item = arg("--item").and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<usize>().ok());
        let new = arg("--new").and_then(|i| args.get(i + 1)).map(|k| {
            let at = arg("--at").and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<usize>().ok()).unwrap_or(usize::MAX);
            (settings::kind_from_arg(k), at)
        });
        let page = arg("--page").and_then(|i| args.get(i + 1)).map(|s| s.as_str());
        let ui_script = arg("--ui-script").and_then(|i| args.get(i + 1)).map(|s| s.as_str());
        settings::run(item, new, page, ui_script);
        return;
    }
    dock::run();
}

/// Loads the DLLs that are delay-loaded (see build.rs) from System32 before anything
/// asks for them by name. The delay-load helper, unlike the loader, would look in the
/// exe's own folder first; once loaded, later requests get these copies.
fn preload_delayed_dlls() {
    use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    use windows::core::w;
    for name in [w!("opengl32.dll"), w!("uiautomationcore.dll")] {
        unsafe {
            let _ = LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32);
        }
    }
}
