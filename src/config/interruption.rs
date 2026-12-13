//! Only compiled into the opt-in test executable. Stop a disposable writer
//! with its lock held, then check the files from a different process.
use std::cell::Cell;
use std::env;
use std::fs;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use super::Config;
use super::tests::file_at;

thread_local! {
    static STOP_AT: Cell<Option<&'static str>> = const { Cell::new(None) };
}

pub(super) fn checkpoint(stage: &str) {
    if STOP_AT.get() == Some(stage) {
        fs::File::create_new("at-checkpoint").unwrap();
        thread::sleep(Duration::from_secs(30));
        panic!("parent did not stop the test writer");
    }
}

#[test]
#[ignore = "spawned only by forced_exit_keeps_complete_files"]
fn writer() {
    let requested = env::var("GOLIDECK_TEST_EXIT_STAGE").unwrap();
    let stage = ["backup", "save", "committed", "restore"]
        .into_iter()
        .find(|&s| s == requested)
        .unwrap();
    let parent: u32 = env::var("GOLIDECK_TEST_PARENT").unwrap().parse().unwrap();
    let dir = env::temp_dir().join(format!("golideck-exit-{parent}-{stage}"));
    assert_eq!(env::current_dir().unwrap(), dir);
    let mut file = file_at(&dir.join("config.toml"));
    let base = file.load(false).unwrap().unwrap();
    STOP_AT.set(Some(stage));
    match stage {
        "backup" => {
            file.backup().unwrap();
        }
        "restore" => {
            let previous = file.recovery().unwrap().unwrap();
            file.restore(previous).unwrap();
        }
        _ => {
            let mut edit = base.clone();
            edit.icons.size += 1;
            file.save(&base, &edit).unwrap();
        }
    }
    panic!("checkpoint not reached");
}

#[test]
#[ignore = "kills only its own isolated test child"]
fn forced_exit_keeps_complete_files() {
    for stage in ["backup", "save", "committed", "restore"] {
        let pid = std::process::id();
        let dir = env::temp_dir().join(format!("golideck-exit-{pid}-{stage}"));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut file = file_at(&path);
        let first = Config::default();
        file.replace(&first).unwrap();
        let mut second = first.clone();
        second.items.clear();
        file.save(&first, &second).unwrap();
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--ignored", "--exact", "config::interruption::writer"])
            .current_dir(&dir)
            .env("GOLIDECK_TEST_PARENT", pid.to_string())
            .env("GOLIDECK_TEST_EXIT_STAGE", stage)
            .spawn()
            .unwrap();
        let start = Instant::now();
        let ready = dir.join("at-checkpoint");
        while !ready.exists() && start.elapsed() < Duration::from_secs(15) {
            assert!(child.try_wait().unwrap().is_none(), "{stage}");
            thread::sleep(Duration::from_millis(10));
        }
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());
        assert!(ready.is_file(), "checkpoint timeout: {stage}");

        let mut reopened = file_at(&path);
        let mut expected = second.clone();
        if stage == "committed" {
            expected.icons.size += 1;
        }
        assert_eq!(reopened.load(false).unwrap(), Some(expected.clone()));
        let backup = path.with_added_extension("bak");
        if stage == "restore" {
            assert_eq!(Config::load_from(&backup).unwrap(), Some(second.clone()));
        } else {
            assert!(!backup.exists());
        }
        let candidate = reopened.recovery().unwrap().unwrap();
        let recovery = if stage == "committed" { second } else { first };
        assert_eq!(reopened.restore(candidate).unwrap(), recovery);
        assert_eq!(Config::load_from(&backup).unwrap(), Some(expected));
        fs::remove_dir_all(dir).unwrap();
    }
}
