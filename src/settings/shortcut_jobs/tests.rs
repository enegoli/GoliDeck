use std::fs;
use std::os::windows::fs::OpenOptionsExt;

use super::*;
use crate::config::tests::file_at;

fn sample() -> (Config, Vec<Item>) {
    let mut group = Item::group("合成");
    group.children.push(Item::shortcut("Link", "old.lnk"));
    let base = Config {
        items: vec![Item::shortcut("App", "first.exe"), group],
        ..Config::default()
    };
    let mut proposal = base.items.clone();
    let child = &mut proposal[1].children[0];
    child.target = "resolved.exe".into();
    child.args = "--name=\"東京\"".into();
    (base, proposal)
}

#[test]
fn conversion_backs_up_before_saving_and_preserves_other_sections() {
    let dir = std::env::temp_dir().join(format!("gd-preview-save-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("config.toml");
    let (base, proposal) = sample();
    base.save_to(&path).unwrap();
    let mut file = file_at(&path);
    assert_eq!(file.load(false).unwrap().unwrap(), base);
    let mut other = base.clone();
    other.icons.size = 93;
    other.save_to(&path).unwrap();
    let original = fs::read(&path).unwrap();
    let (saved, backup) = commit_conversion(&mut file, &base, &base, proposal.clone()).unwrap();
    assert_eq!(fs::read(backup).unwrap(), original);
    other.items = proposal;
    assert_eq!(saved, other);
    assert_eq!(file_at(&path).load(false).unwrap().unwrap(), other);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stale_conversion_and_backup_failure_leave_items_untouched() {
    let dir = std::env::temp_dir().join(format!("gd-preview-stale-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("config.toml");
    let (base, proposal) = sample();
    base.save_to(&path).unwrap();
    let mut file = file_at(&path);
    file.load(false).unwrap();
    let mut changed = base.clone();
    changed.items[1].children[0].title = "Manual".into();
    assert!(matches!(
        commit_conversion(&mut file, &base, &changed, proposal.clone()),
        Err(SaveError::Conflict)
    ));
    assert!(!path.with_added_extension("bak").exists());
    assert_eq!(Config::load_from(&path).unwrap().unwrap(), base);
    changed.save_to(&path).unwrap();
    let original = fs::read(&path).unwrap();
    assert!(matches!(
        commit_conversion(&mut file, &base, &base, proposal.clone()),
        Err(SaveError::Conflict)
    ));
    assert_eq!(fs::read(&path).unwrap(), original);
    let locked = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(matches!(
        commit_conversion(&mut file, &base, &base, proposal),
        Err(SaveError::Io(_))
    ));
    drop(locked);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(file_at(&path).load(false).unwrap().unwrap(), changed);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn registration_keeps_reference_order_and_group_destination() {
    let (cfg, _) = sample();
    let paths = ["first.lnk", "second.lnk"].map(PathBuf::from);
    let added = register_files(paths, ShortcutMode::Reference).unwrap();
    assert_eq!(
        added,
        [
            Item::shortcut("first", "first.lnk"),
            Item::shortcut("second", "second.lnk")
        ]
    );
    let view = cfg.deck_view(crate::config::MAIN_DECK, true);
    assert_eq!(drop_destination(&cfg.items, &view, Some(1)), (Some(1), 1));
    assert_eq!(drop_destination(&cfg.items, &view, Some(0)), (None, 1));
    assert_eq!(drop_destination(&cfg.items, &view, None), (None, 2));
}

#[test]
fn files_are_dropped_into_the_edited_deck() {
    let (mut cfg, _) = sample();
    let dev = cfg.add_deck("Dev", None);
    cfg.insert_into_deck(&dev, 0, vec![Item::shortcut("a", "a"), Item::shortcut("b", "b")]);
    let view = cfg.deck_view(&dev, true);
    // The places count from the start of that deck.
    assert_eq!(drop_destination(&cfg.items, &view, Some(view.items[0])), (None, 1));
    assert_eq!(drop_destination(&cfg.items, &view, Some(0)), (None, 2), "of another deck");
}
