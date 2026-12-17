use std::fs;

use super::*;
use crate::config::{Config, IconStyle};
use crate::dock::launch::command_for;

#[test]
fn direct_launch_preserves_style_arguments_and_drop_guards() {
    let mut old = Item::shortcut("名前", r"C:\Desktop\alias.lnk");
    old.style = Some(IconStyle::default());
    old.icon = "icons\\custom.png".into();
    let link = Details {
        target: r"C:\Test App\tool.exe".into(),
        args: r#" --quoted="a b" "%TEMP%" "猫"  "#.into(),
        workdir: r"C:\My Documents".into(),
        icon: r"C:\Other\art.dll?-23".into(),
        run: RunMode::Minimized,
        admin: true,
        description: "Details".into(),
    };
    let args = link.args.clone();
    let mut new = direct(old.clone(), link).unwrap();
    assert_eq!(new.title, old.title);
    assert_eq!(new.style, old.style);
    assert_eq!(new.icon, old.icon);
    assert_eq!(new.description, "Details");
    assert_eq!(new.run, RunMode::Minimized);
    assert!(new.admin);
    assert_eq!(
        command_for(&new, &[]).unwrap(),
        (new.target.clone(), args.clone(), new.workdir.clone())
    );
    assert_eq!(
        command_for(&new, &["a b.txt".into()]).unwrap().1,
        format!("{args} \"a b.txt\"")
    );
    new.target = r"C:\Tools\cmd.exe".into();
    assert!(command_for(&new, &["a b.txt".into()]).is_none());
}

#[test]
fn nested_links_and_conflicting_arguments_are_never_flattened() {
    let mut item = Item::shortcut("Test", r"C:\x.lnk");
    for target in [r"C:\x.lnk", r"C:\other.LNK", r"Z:\offline.url"] {
        let link = Details {
            target: target.into(),
            ..Default::default()
        };
        assert_eq!(direct(item.clone(), link), Err(Reason::Nested));
    }
    item.args = "--outer".into();
    let link = Details {
        target: r"C:\test.exe".into(),
        args: "--inner".into(),
        ..Default::default()
    };
    assert_eq!(direct(item, link), Err(Reason::Conflict));
    for target in [
        "https://example.org/demo.lnk",
        "shell:AppsFolder\\Example.url",
        "steam://run/1",
    ] {
        assert!(!is_shortcut(&Item::shortcut("Test", target)));
    }
}

#[test]
fn selected_percent_names_are_literal_across_registration_and_restart() {
    let dir = std::env::temp_dir().join(format!("gd-literal-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("%OS%.url");
    let name = path.to_str().unwrap();
    let expanded = expand_env(name);
    assert_ne!(name, expanded);
    assert_eq!(Path::new(&expanded).parent(), Some(dir.as_path()));
    fs::write(&path, "[InternetShortcut]\nURL=https://selected.invalid/").unwrap();
    fs::write(&expanded, "[InternetShortcut]\nURL=https://other.invalid/").unwrap();
    let picked = crate::dock::item_from_path(name);
    let direct = register(picked.clone(), ShortcutMode::Automatic).unwrap();
    let reference = register(picked, ShortcutMode::Reference).unwrap();
    let restored: Item = toml::from_str(&toml::to_string(&reference).unwrap()).unwrap();
    let manual = register(Item::shortcut("manual", name), ShortcutMode::Resolve).unwrap();
    let launch = command_for(&restored, &[]).unwrap();
    let plan = preview(vec![restored]);
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(direct.target, "https://selected.invalid/");
    assert_eq!(launch.0, name);
    assert_eq!(plan.items, [direct]);
    assert_eq!(manual.target, "https://other.invalid/");
}

#[test]
fn apps_folder_with_arguments_cannot_fall_back_to_argumentless_explorer() {
    let mut item = Item::shortcut("app", "source.lnk");
    let link = |args: &str| Details {
        target: r"shell:AppsFolder\Example_0000000000000!App".into(),
        args: args.into(),
        ..Default::default()
    };
    assert!(direct(item.clone(), link("")).is_ok());
    assert_eq!(
        direct(item.clone(), link("--profile=work")),
        Err(Reason::Conflict)
    );
    item.args = "--profile=work".into();
    assert_eq!(direct(item, link("")), Err(Reason::Conflict));
}

#[test]
fn remote_link_sources_are_not_opened_but_unc_destinations_are_preserved() {
    for source in [
        r"\\server.invalid\share\Tool.lnk",
        r"\\server.invalid\share\Site.url",
    ] {
        let raw = crate::dock::item_from_path(source);
        let registered = register(raw.clone(), ShortcutMode::Automatic).unwrap();
        assert_eq!(registered.target, source);
        assert!(
            registered
                .shortcut_note
                .contains(Reason::NonLocal.message())
        );
        for mode in [ShortcutMode::Resolve, ShortcutMode::Copy] {
            assert!(
                register(raw.clone(), mode)
                    .unwrap_err()
                    .contains(Reason::NonLocal.message())
            );
        }
        assert_eq!(register(raw.clone(), ShortcutMode::Reference).unwrap(), raw);
        assert_eq!(stack_entry(raw.clone()), raw);
        let plan = preview(vec![raw.clone()]);
        assert_eq!((plan.converted, plan.special, plan.broken), (0, 1, 0));
        assert_eq!(plan.items, [raw]);
    }
    let target = r"\\server.invalid\share\document.txt";
    let details = Details {
        target: target.into(),
        ..Default::default()
    };
    assert_eq!(
        direct(Item::shortcut("Local", r"C:\Tool.lnk"), details)
            .unwrap()
            .target,
        target
    );
}

#[test]
fn web_links_survive_restart_and_preview_does_not_touch_originals() {
    let dir = std::env::temp_dir().join(format!("gd-url-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("日本 語.URL");
    let contents = "[InternetShortcut]\r\nURL=https://example.org/test.url?q=%20\r\n";
    fs::write(&path, contents).unwrap();
    let item = crate::dock::item_from_path(path.to_str().unwrap());
    assert_eq!(
        register(item.clone(), ShortcutMode::Reference).unwrap(),
        item
    );
    let web = register(item.clone(), ShortcutMode::Automatic).unwrap();
    assert_eq!(
        web,
        Item::web("日本 語", "https://example.org/test.url?q=%20")
    );
    assert_eq!(register(item.clone(), ShortcutMode::Resolve).unwrap(), web);
    let mut group = Item::group("Test");
    let missing = Item::shortcut("Missing", dir.join("missing.lnk").to_str().unwrap());
    let special = dir.join("other.url");
    fs::write(&special, "[InternetShortcut]\nURL=other:example").unwrap();
    let unknown = Item::shortcut("Other", special.to_str().unwrap());
    group.children = vec![missing.clone(), item.clone(), unknown.clone()];
    let stack = Item::stack("Dynamic", path.to_str().unwrap());
    let plan = preview(vec![stack.clone(), group]);
    assert_eq!(
        (plan.total, plan.converted, plan.broken, plan.special),
        (3, 1, 1, 1)
    );
    assert_eq!(plan.items[0], stack);
    assert_eq!(plan.items[1].children, [missing, web.clone(), unknown]);
    assert_eq!(fs::read_to_string(&path).unwrap(), contents);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    let config = Config {
        items: plan.items,
        ..Default::default()
    };
    let saved = toml::to_string_pretty(&config).unwrap();
    fs::rename(&path, dir.join("moved.url")).unwrap();
    fs::remove_dir_all(dir).unwrap();
    let restored = Config::from_toml(&saved).unwrap();
    assert_eq!(restored, config);
    assert_eq!(
        command_for(&restored.items[1].children[1], &[]).unwrap().0,
        web.target
    );
}

#[cfg(feature = "live-os-tests")]
mod live {
    use super::*;
    use crate::dock::launch;
    use std::time::{Duration, Instant};
    use windows::Win32::System::Com::IPersistFile;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{GUID, Interface};

    #[test]
    #[ignore = "child of resolved_link_launches_only_the_test_binary"]
    fn launch_probe() {
        let cwd = std::env::current_dir().unwrap();
        assert!(
            cwd.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("gd-launch 日本語-")
        );
        fs::File::create_new(cwd.join("observed")).unwrap();
    }

    #[test]
    #[ignore = "launches only this test binary, in a unique temporary working directory"]
    fn resolved_link_launches_only_the_test_binary() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let exe = std::env::current_exe().unwrap();
        let dir = link_test_temp_dir().join(format!("gd-launch 日本語-{:?}", GUID::new().unwrap()));
        fs::create_dir(&dir).unwrap();
        let source = dir.join("Probe.lnk");
        let args = "--ignored --exact shortcuts::tests::live::launch_probe";
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(exe.as_os_str())).unwrap();
            link.SetArguments(&HSTRING::from(args)).unwrap();
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))
                .unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Save(&HSTRING::from(source.as_os_str()), true).unwrap();
        }
        let raw = crate::dock::item_from_path(source.to_str().unwrap());
        let item = register(raw, ShortcutMode::Resolve).unwrap();
        let observed = dir.join("observed");
        assert!(!observed.exists());
        let saved = toml::to_string(&item).unwrap();
        fs::rename(&source, dir.join("moved.lnk")).unwrap();
        fs::remove_file(dir.join("moved.lnk")).unwrap();
        let restored: Item = toml::from_str(&saved).unwrap();
        assert_eq!(restored.kind, ItemKind::Shortcut);
        assert!(!restored.admin);
        assert_eq!(
            command_for(&restored, &[]).unwrap(),
            (
                exe.display().to_string(),
                args.into(),
                dir.display().to_string()
            )
        );
        launch::launch(&restored, vec![]);
        let start = Instant::now();
        while !observed.exists() {
            assert!(start.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(50));
        }
        while fs::remove_dir_all(&dir).is_err() {
            assert!(start.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
