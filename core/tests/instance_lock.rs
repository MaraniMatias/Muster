#![cfg(unix)]

use muster_core::navigation::{load, save, NativeInstanceLock, NavigationState};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
};
use tempfile::tempdir;

fn child(directory: &Path, mode: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "lock_child", "--nocapture"])
        .env("HOME", directory)
        .env("MUSTER_LOCK_TEST_DIRECTORY", directory)
        .env("MUSTER_LOCK_TEST_MODE", mode)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn lock_child() {
    let Some(directory) = std::env::var_os("MUSTER_LOCK_TEST_DIRECTORY") else {
        return;
    };
    let directory = Path::new(&directory);
    let mode = std::env::var("MUSTER_LOCK_TEST_MODE").unwrap();
    if matches!(mode.as_str(), "dev" | "dev-reopen") {
        use muster_core::{
            files::{clear_review_exports, export_review_markdown},
            navigation::PanelLayout,
            opencode::{Destination, RoundStore},
            profile::Profile,
            review::ReviewStorage,
            settings, window,
            workspace::Repo,
        };
        Profile::Dev.activate().unwrap();
        let _lock = NativeInstanceLock::acquire().unwrap();
        assert!(Profile::Standard.activate().is_err());
        let root = directory.join(".muster-dev");
        let state = muster_core::navigation::state_path().unwrap();
        let prefs = settings::settings_path().unwrap();
        let frame = window::state_path().unwrap();
        assert_eq!(state, root.join("native-workspace.json"));
        assert_eq!(prefs, root.join("settings.json"));
        assert_eq!(frame, root.join("native-window.json"));
        let repo = Repo::plain(&directory.join("checkout"), "now").unwrap();
        let checkout = &repo.checkouts[0];
        let workspace = NavigationState {
            roots: vec![repo.root.clone()],
            active_checkout_id: Some(checkout.id.clone()),
            panel_layout: PanelLayout::Below,
            column_sidebar_share: 0.75,
            ..NavigationState::default()
        };
        let geometry = window::WindowGeometry {
            width: 1440.,
            height: 884.,
            maximized: true,
        };
        if mode == "dev-reopen" {
            assert_eq!(load(&state).unwrap(), workspace);
            assert_eq!(window::load(&frame).unwrap(), geometry);
            return;
        }
        save(&state, &workspace).unwrap();
        settings::save(&prefs, &settings::AppSettings::default()).unwrap();
        window::save(&frame, &geometry).unwrap();
        let store = RoundStore::open(directory).unwrap();
        assert_eq!(store.path(), root.join("opencode-rounds.json"));
        store
            .set_destination("test", Destination::Markdown)
            .unwrap();
        for (storage, folder) in [
            (ReviewStorage::Default, root.join("tmp/reviews")),
            (
                ReviewStorage::Workdir,
                directory.join("checkout/.muster-dev/reviews"),
            ),
        ] {
            let export = export_review_markdown(
                &repo,
                checkout,
                storage,
                "2026-06-02-1234",
                "<!-- muster-review-export -->\ndev\n",
            )
            .unwrap();
            assert_eq!(export.parent(), Some(folder.as_path()));
        }
        assert_eq!(
            clear_review_exports(&repo, checkout, ReviewStorage::Default).unwrap(),
            1
        );
        assert_eq!(child(&root, "probe").wait().unwrap().code(), Some(23));
        return;
    }
    let Ok(_lock) = NativeInstanceLock::acquire_in(directory) else {
        std::process::exit(23)
    };
    match mode.as_str() {
        "hold" => {
            println!("LOCKED");
            std::io::stdout().flush().unwrap();
            let mut byte = [0];
            std::io::stdin().read_exact(&mut byte).unwrap();
            // Final shutdown save must still exclude a competing process.
            save(
                &directory.join("native-workspace.json"),
                &NavigationState::default(),
            )
            .unwrap();
        }
        "startup-failure" => {
            assert!(load(&directory.join("native-workspace.json")).is_err());
            std::process::exit(24);
        }
        "probe" => {}
        _ => panic!("unknown child mode"),
    }
}

fn held(directory: &Path) -> Child {
    let mut process = child(directory, "hold");
    let mut reader = BufReader::new(process.stdout.take().unwrap());
    let mut line = String::new();
    loop {
        assert_ne!(
            reader.read_line(&mut line).unwrap(),
            0,
            "lock child exited without acquiring"
        );
        if line.trim() == "LOCKED" {
            break;
        }
        line.clear();
    }
    process.stdout = Some(reader.into_inner());
    process
}

#[test]
fn dev_can_run_beside_the_standard_owner_without_touching_its_state() {
    let home = tempdir().unwrap();
    let home = home.path().canonicalize().unwrap();
    let standard = home.join(".muster");
    let mut regular = held(&standard);
    fs::create_dir(home.join("checkout")).unwrap();
    let cache = standard.join("tmp/reviews");
    fs::create_dir_all(&cache).unwrap();
    let original = cache.join("2026-06-02-1234.md");
    fs::write(&original, "<!-- muster-review-export -->\nstandard\n").unwrap();
    assert!(child(&home, "dev").wait().unwrap().success());
    assert!(child(&home, "dev-reopen").wait().unwrap().success());
    assert_eq!(
        fs::read_to_string(original).unwrap(),
        "<!-- muster-review-export -->\nstandard\n"
    );
    assert!(!home.join("checkout/.muster").exists());
    assert_eq!(fs::read_dir(&standard).unwrap().count(), 2);
    assert!(child(&home.join(".muster-dev"), "probe")
        .wait()
        .unwrap()
        .success());
    assert_eq!(child(&standard, "probe").wait().unwrap().code(), Some(23));
    regular.stdin.take().unwrap().write_all(b"x").unwrap();
    assert!(regular.wait().unwrap().success());
}

#[test]
fn concurrent_processes_are_excluded_until_shutdown_saves_finish() {
    let temp = tempdir().unwrap();
    let directory = temp.path().join(".muster");
    let mut first = held(&directory);
    assert_eq!(child(&directory, "probe").wait().unwrap().code(), Some(23));
    first.stdin.take().unwrap().write_all(b"x").unwrap();
    assert!(first.wait().unwrap().success());
    assert_eq!(
        load(&directory.join("native-workspace.json")).unwrap(),
        NavigationState::default()
    );
    assert!(child(&directory, "probe").wait().unwrap().success());
}

#[test]
fn abrupt_exit_and_startup_failure_release_without_deleting_lockfile() {
    let temp = tempdir().unwrap();
    let directory = temp.path().join(".muster");
    let mut first = held(&directory);
    first.kill().unwrap();
    first.wait().unwrap();
    assert!(directory.join("native-instance.lock").is_file());
    assert!(child(&directory, "probe").wait().unwrap().success());
    fs::write(directory.join("native-workspace.json"), b"corrupt").unwrap();
    assert_eq!(
        child(&directory, "startup-failure").wait().unwrap().code(),
        Some(24)
    );
    assert!(child(&directory, "probe").wait().unwrap().success());
}

#[test]
fn unsafe_directories_and_lockfiles_fail_closed() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let temp = tempdir().unwrap();
    let directory = temp.path().join(".muster");
    let guard = NativeInstanceLock::acquire_in(&directory).unwrap();
    drop(guard);
    let lock = directory.join("native-instance.lock");
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(NativeInstanceLock::acquire_in(&directory).is_err());
    fs::remove_file(&lock).unwrap();
    let target = temp.path().join("target");
    fs::write(&target, b"untouched").unwrap();
    symlink(&target, &lock).unwrap();
    assert!(NativeInstanceLock::acquire_in(&directory).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"untouched");
    fs::remove_file(&lock).unwrap();
    fs::create_dir(&lock).unwrap();
    assert!(NativeInstanceLock::acquire_in(&directory).is_err());
    fs::remove_dir(&lock).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    fs::hard_link(&target, &lock).unwrap();
    assert!(NativeInstanceLock::acquire_in(&directory).is_err());
    fs::remove_file(&lock).unwrap();
    assert!(Command::new("mkfifo")
        .arg(&lock)
        .status()
        .unwrap()
        .success());
    assert!(NativeInstanceLock::acquire_in(&directory).is_err());
    fs::remove_file(&lock).unwrap();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
    let error = NativeInstanceLock::acquire_in(&directory).unwrap_err();
    assert!(error.contains(&directory.display().to_string()), "{error}");
    assert!(error.contains("0755") && error.contains("0700"), "{error}");
    assert!(!lock.exists());
    assert_eq!(
        fs::metadata(&directory).unwrap().permissions().mode() & 0o777,
        0o755
    );
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    drop(NativeInstanceLock::acquire_in(&directory).unwrap());
    let alias = temp.path().join("alias");
    symlink(&directory, &alias).unwrap();
    assert!(NativeInstanceLock::acquire_in(&alias).is_err());
}
