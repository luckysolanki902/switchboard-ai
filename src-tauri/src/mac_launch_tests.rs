use super::*;
use crate::store::write;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

fn wait_for<T>(description: &str, mut poll: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = poll() {
            return result;
        }
        assert!(
            Instant::now() < deadline,
            "Timed out waiting for {description}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn run_command(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn launch_records(events: &Path) -> Vec<Value> {
    fs::read_dir(events)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .map(|entry| serde_json::from_slice(&fs::read(entry.path()).unwrap()).unwrap())
        .collect()
}

#[test]
#[ignore = "requires macOS Launch Services in a logged-in desktop session and Xcode command line tools"]
fn original_and_managed_launches_use_the_same_bundle_without_sharing_startup_paths() {
    const RESTART_ROOT: &str = "SWITCHBOARD_RESTART_FIXTURE_ROOT";
    if let Some(root) = std::env::var_os(RESTART_ROOT).map(PathBuf::from) {
        let opener = mac_original::OriginalApp::default();
        let bundle = root.join("Switchboard Launch Fixture.app");
        tauri::async_runtime::block_on(opener.open(&bundle, Some(&root), Provider::Codex)).unwrap();
        return;
    }
    let expect_tracked_launch = std::env::var_os("SWITCHBOARD_EXPECT_SCRUBBED_LAUNCH").is_none();
    assert_eq!(
        mac_original::can_track_launch(),
        expect_tracked_launch,
        "Run the tracked test from a desktop environment without vendor profile overrides"
    );
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap();
    let events = root.join("events");
    fs::create_dir(&events).unwrap();
    let bundle = root.join("Switchboard Launch Fixture.app");
    let executable = bundle.join("Contents/MacOS/fixture");
    fs::create_dir_all(executable.parent().unwrap()).unwrap();

    let bundle_id = format!("ai.switchboard.test.{}", Uuid::new_v4());
    let mut info = plist::Dictionary::new();
    for (key, value) in [
        ("CFBundleIdentifier", bundle_id.as_str()),
        ("CFBundleExecutable", "fixture"),
        ("CFBundleName", "Switchboard Launch Fixture"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleVersion", "1"),
        ("FixtureEvents", events.to_str().unwrap()),
    ] {
        info.insert(key.into(), plist::Value::String(value.into()));
    }
    plist::Value::Dictionary(info)
        .to_file_xml(bundle.join("Contents/Info.plist"))
        .unwrap();

    run_command(
        Command::new("/usr/bin/clang")
            .args(["-fobjc-arc", "-framework", "AppKit"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/macos_launch.m"))
            .arg("-o")
            .arg(&executable),
    );
    run_command(
        Command::new("/usr/bin/codesign")
            .args(["--sign", "-"])
            .arg(&bundle),
    );
    assert!(verify_mac_signature(&bundle, Provider::Codex).is_err());
    assert!(verify_mac_signature(&bundle, Provider::Claude).is_err());

    let profile = Profile {
        id: Uuid::new_v4(),
        name: "Fixture profile".into(),
        provider: Provider::Codex,
        color: "#127f74".into(),
        hidden: false,
        archived: false,
    };
    write(&root, std::slice::from_ref(&profile)).unwrap();
    launch_managed(&root, profile.id, |path, selected| {
        spawn_native(prepare_native_command(path, selected, &executable)?)
    })
    .unwrap();
    let managed = wait_for("the added process to start", || {
        launch_records(&events).into_iter().next()
    });
    let profile_base = root.join("native-profiles").join(profile.id.to_string());
    let electron = profile_base.join("electron");
    assert_eq!(managed["bundle"], bundle_id);
    assert!(managed["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .any(|arg| arg == &format!("--user-data-dir={}", electron.display())));
    assert_eq!(
        managed["CODEX_HOME"],
        profile_base.join("codex-home").to_str().unwrap()
    );
    assert_eq!(
        managed["CODEX_ELECTRON_USER_DATA_PATH"],
        electron.to_str().unwrap()
    );

    let independent = expect_tracked_launch.then(|| {
        run_command(
            Command::new("/usr/bin/open")
                .args(["-n", "-a"])
                .arg(&bundle),
        );
        wait_for("the independently opened process to start", || {
            launch_records(&events)
                .into_iter()
                .find(|record| record["pid"] != managed["pid"])
        })
    });
    let is_other_process = |record: &Value| {
        record["pid"] != managed["pid"]
            && independent
                .as_ref()
                .is_none_or(|app| record["pid"] != app["pid"])
    };

    let opener = mac_original::OriginalApp::default();
    tauri::async_runtime::block_on(opener.open(&bundle, Some(&root), Provider::Codex)).unwrap();
    let original = wait_for("the original process to start", || {
        launch_records(&events).into_iter().find(is_other_process)
    });
    assert_eq!(original["bundle"], bundle_id);
    assert!(original["CODEX_HOME"].is_null());
    assert!(original["CODEX_ELECTRON_USER_DATA_PATH"].is_null());
    assert!(original["CLAUDE_CONFIG_DIR"].is_null());
    assert!(!original["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .any(|arg| arg.as_str().unwrap().starts_with("--user-data-dir=")));
    run_command(Command::new("/bin/kill").args(["-0", &managed["pid"].to_string()]));

    if expect_tracked_launch {
        let original_pid = original["pid"].to_string();
        let managed_pid = managed["pid"].to_string();
        let frontmost = events.join("frontmost");
        let wait_for_focus = |pid: &str| {
            wait_for(&format!("process {pid} to become active"), || {
                (fs::read_to_string(&frontmost).ok().as_deref() == Some(pid)).then_some(())
            });
        };
        wait_for_focus(&original_pid);

        let managed_app = NSRunningApplication::runningApplicationWithProcessIdentifier(
            managed_pid.parse().unwrap(),
        )
        .unwrap();
        assert!(managed_app.activateWithOptions(NSApplicationActivationOptions::empty()));
        wait_for_focus(&managed_pid);
        tauri::async_runtime::block_on(opener.open(&bundle, Some(&root), Provider::Codex)).unwrap();
        wait_for_focus(&original_pid);
        assert_eq!(
            launch_records(&events).len(),
            3,
            "Open started another process"
        );

        let restart_and_open = || {
            run_command(
                Command::new(std::env::current_exe().unwrap())
                    .args([
                        concat!(
                            "mac_launch_tests",
                            "::original_and_managed_launches_use_the_same_bundle_without_sharing_startup_paths"
                        ),
                        "--exact",
                        "--ignored",
                        "--nocapture",
                    ])
                    .env(RESTART_ROOT, &root),
            );
        };
        assert!(managed_app.activateWithOptions(NSApplicationActivationOptions::empty()));
        wait_for_focus(&managed_pid);
        restart_and_open();
        wait_for_focus(&original_pid);
        assert_eq!(
            launch_records(&events).len(),
            3,
            "Restart opened a duplicate"
        );

        fs::write(events.join(format!("stop-{original_pid}")), []).unwrap();
        wait_for("the original process to exit", || {
            NSRunningApplication::runningApplicationWithProcessIdentifier(
                original_pid.parse().unwrap(),
            )
            .is_none()
            .then_some(())
        });
        // Simulate a recycled PID by pointing the stale record at the still-running added app.
        let identity = root.join("original-apps/codex/identity.json");
        let mut saved: Value = serde_json::from_slice(&fs::read(&identity).unwrap()).unwrap();
        saved["pid"] = managed["pid"].clone();
        fs::write(identity, serde_json::to_vec(&saved).unwrap()).unwrap();

        restart_and_open();
        let relaunched = wait_for("the replacement process to start", || {
            launch_records(&events)
                .into_iter()
                .find(|record| is_other_process(record) && record["pid"] != original["pid"])
        });
        assert!(relaunched["CODEX_HOME"].is_null());
        assert_eq!(relaunched["bundle"], bundle_id);
        wait_for_focus(&relaunched["pid"].to_string());
        assert!(!managed_app.isTerminated());
    }

    let shortcut_args = root.join("shortcut-args");
    let manager = root.join("Mock Switchboard Manager");
    fs::write(
        &manager,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\n",
            shell_quote(shortcut_args.to_str().unwrap())
        ),
    )
    .unwrap();
    fs::set_permissions(&manager, fs::Permissions::from_mode(0o755)).unwrap();
    let shortcut = create_launcher(&root, &profile, &manager).unwrap();
    run_command(Command::new("/usr/bin/open").arg(shortcut));
    let args = wait_for("the shortcut arguments", || {
        let args = fs::read_to_string(&shortcut_args).ok()?;
        (args.lines().count() == 2).then_some(args)
    });
    assert_eq!(args, format!("--launch-profile\n{}\n", profile.id));
}
