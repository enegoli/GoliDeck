//! GoliDeck – a lightweight application dock for Windows.
//!
//! `GoliDeck.exe`                      starts the dock
//! `GoliDeck.exe --settings [--item N]` opens the settings window
//! `GoliDeck.exe --settings --new web|command|keys|group|shortcut --at N`  opens it to add an item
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
mod face;
mod i18n;
mod iconlib;
mod images;
mod ipc;
mod json;
mod live;
mod monitors;
mod net;
mod paths;
mod rdimport;
mod resolve;
mod scene;
mod settings;
mod shortcuts;
mod util;
mod vector;
mod watch;
mod web;
mod widget_icons;
mod widget_os;

fn main() {
    use_system_dlls_only();
    i18n::apply(i18n::LanguageMode::Auto);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |name: &str| args.iter().position(|a| a == name);
    let option = |name: &str| arg(name).and_then(|i| args.get(i + 1)).map(String::as_str);
    let number = |name: &str| option(name).and_then(|s| s.parse::<usize>().ok());
    if let Some(i) = arg("--render-test") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| "render-test.png".into());
        let hover = args.get(i + 2).and_then(|s| s.parse::<f32>().ok());
        if let Err(e) = dock::render_test(&out, hover, edge_arg(args.get(i + 3))) {
            util::log(&format!("render test failed: {e}"));
            std::process::exit(1);
        }
        return;
    }
    if let Some(i) = arg("--stack-test") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| "stack-test.png".into());
        let idx = args.get(i + 2).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        let edge = edge_arg(args.get(i + 3));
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
        let start = settings::Start {
            item: number("--item"),
            new: option("--new")
                .map(|kind| (settings::kind_from_arg(kind), number("--at").unwrap_or(usize::MAX))),
            page: option("--page").and_then(settings::Page::from_arg),
            deck: option("--deck").map(str::to_string),
        };
        settings::run(start, option("--ui-script"));
        return;
    }
    dock::run();
}

fn edge_arg(name: Option<&String>) -> Option<config::Edge> {
    match name?.as_str() {
        "top" => Some(config::Edge::Top),
        "left" => Some(config::Edge::Left),
        "right" => Some(config::Edge::Right),
        "bottom" => Some(config::Edge::Bottom),
        _ => None,
    }
}

/// Makes every DLL that is loaded by name from now on come from System32. The linker
/// setting in build.rs covers only what the exe itself imports: Windows loads more while
/// the program runs, as does the delay-load helper, and both would look in the folder of
/// the exe first. Shell extensions still find the DLLs next to them, but not on PATH.
fn use_system_dlls_only() {
    use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
}
