//! Session-scoped Claude Code integration. The status command runs before
//! Tauri starts, accepts only stdin and never opens a window or a session.
use super::{
    claude::{self, Snapshot},
    preference, source_dir, Limit, Usage,
};
use crate::{store, Provider};
use chrono::Utc;
use std::{
    io,
    path::{Path, PathBuf},
};
use tauri::Manager;
use uuid::Uuid;

fn key(id: Option<Uuid>) -> String {
    id.map_or_else(|| "main".into(), |id| id.to_string())
}

fn report_path(root: &Path, id: Option<Uuid>) -> PathBuf {
    root.join(format!("claude-limits-{}.json", key(id)))
}

pub(super) fn merge_reports(data: &Path, id: Option<Uuid>, now: i64, usage: &mut Usage) {
    match claude::read_json::<Snapshot>(&report_path(data, id), 4096) {
        Ok(snapshot) => {
            if usage
                .limits
                .iter()
                .any(|l| l.observed_at > snapshot.observed_at)
            {
                return;
            }
            // Never combine two sources that might refer to different sign-ins.
            usage.limits.clear();
            claude::limits(snapshot, now, usage);
        }
        Err(e) => usage.partial |= e.kind() != io::ErrorKind::NotFound,
    }
}

// Only re-read the two small numeric files, not the activity history.
#[tauri::command]
pub(crate) async fn claude_limit_updates(
    app: tauri::AppHandle,
    id: Option<Uuid>,
) -> Result<Vec<Limit>, String> {
    let home = app
        .path()
        .home_dir()
        .map_err(|_| "Home directory unavailable.")?;
    store::store_task(app, move |root| {
        if !preference::read(root)? {
            return Err("Local activity is off.".into());
        }
        let dir = source_dir(&home, root, Provider::Claude, id)
            .ok_or("No Claude directory for this profile.")?;
        let now = Utc::now().timestamp();
        let mut usage = Usage::default();
        claude::read_report(&dir, now, &mut usage);
        merge_reports(root, id, now, &mut usage);
        Ok(usage.limits)
    })
    .await
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use crate::{
        shell_quote,
        usage::claude::{Window, Windows},
    };
    use serde::Deserialize;
    use std::{
        env, fs,
        io::Read,
        os::unix::fs::{MetadataExt, PermissionsExt},
    };

    const UNAVAILABLE: &str =
        "Claude Code reporting requires Local activity and a visible Claude profile.";
    const MAX_INPUT: u64 = 1024 * 1024;

    #[derive(Deserialize)]
    struct Input {
        rate_limits: Option<RawLimits>,
    }
    #[derive(Deserialize)]
    struct RawLimits {
        five_hour: Option<serde_json::Value>,
        seven_day: Option<serde_json::Value>,
    }
    fn window(v: Option<serde_json::Value>, now: i64, seconds: i64) -> Option<Window> {
        let raw = v?;
        let used_percentage = raw.get("used_percentage")?.as_f64()?;
        let resets_at = raw.get("resets_at")?.as_i64()?;
        if !(0.0..=100.0).contains(&used_percentage)
            || resets_at <= now
            || resets_at > now.checked_add(seconds)?
        {
            return None;
        }
        Some(Window {
            used_percentage,
            resets_at,
        })
    }
    fn parse(reader: impl Read, now: i64) -> Option<Snapshot> {
        let mut bytes = Vec::new();
        reader.take(MAX_INPUT + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() > MAX_INPUT as usize {
            return None;
        }
        let rates = serde_json::from_slice::<Input>(&bytes).ok()?.rate_limits?;
        let five_hour = window(rates.five_hour, now, 18000);
        let seven_day = window(rates.seven_day, now, 604800);
        if five_hour.is_none() && seven_day.is_none() {
            return None;
        }
        Some(Snapshot {
            observed_at: now,
            rate_limits: Windows {
                five_hour,
                seven_day,
            },
        })
    }
    fn persist(
        root: &Path,
        home: &Path,
        config: &Path,
        id: Option<Uuid>,
        data: &Snapshot,
    ) -> Result<(), String> {
        if !preference::read(root)? {
            return Err(UNAVAILABLE.into());
        }
        let _lock = store::lock_store(root)?;
        if !preference::read(root)?
            || source_dir(home, root, Provider::Claude, id).as_deref() != Some(config)
        {
            return Err(UNAVAILABLE.into());
        }
        let path = report_path(root, id);
        match path.symlink_metadata() {
            Ok(m) if m.is_file() && m.nlink() == 1 && m.len() <= 4096 => {
                let previous =
                    claude::read_json::<Snapshot>(&path, 4096).map_err(|_| UNAVAILABLE)?;
                if previous.observed_at > data.observed_at {
                    return Ok(());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            _ => return Err(UNAVAILABLE.into()),
        }
        store::atomic_write(&path, &serde_json::to_vec(data).map_err(|_| UNAVAILABLE)?)
    }
    // Output contains only usage figures, even when the input includes a
    // transcript path, model metadata, workspace details or arbitrary strings.
    pub(crate) fn status_line(identifier: &str) {
        let mut args = env::args_os().skip(2);
        let id = match args.next().as_deref().and_then(|a| a.to_str()) {
            Some("main") => None,
            Some(raw) => match Uuid::parse_str(raw) {
                Ok(v) if v.to_string() == raw => Some(v),
                _ => return,
            },
            _ => return,
        };
        if args.next().is_some() {
            return;
        }
        let (Some(home), Some(config)) = (env::var_os("HOME"), env::var_os("CLAUDE_CONFIG_DIR"))
        else {
            return;
        };
        let home = PathBuf::from(home);
        if !home.is_absolute() {
            return;
        }
        let root = home.join("Library/Application Support").join(identifier);
        let Some(snapshot) = parse(io::stdin().lock(), Utc::now().timestamp()) else {
            return;
        };
        if persist(&root, &home, Path::new(&config), id, &snapshot).is_err() {
            return;
        }
        let mut out = Vec::new();
        for (label, window) in [
            ("5h", snapshot.rate_limits.five_hour),
            ("7d", snapshot.rate_limits.seven_day),
        ] {
            if let Some(w) = window {
                out.push(format!("{} {:.1}% left", label, 100.0 - w.used_percentage));
            }
        }
        println!("{}", out.join(" · "));
    }

    fn quoted(path: &Path) -> Result<String, String> {
        let text = path
            .to_str()
            .filter(|s| path.is_absolute() && !s.chars().any(char::is_control))
            .ok_or("Invalid local path.")?;
        Ok(shell_quote(text))
    }
    fn config_dir(home: &Path, root: &Path, id: Option<Uuid>) -> Result<PathBuf, String> {
        if !preference::read(root)? {
            return Err(UNAVAILABLE.into());
        }
        if let Some(id) = id {
            if !store::read(root)?
                .iter()
                .any(|p| p.id == id && p.provider == Provider::Claude && !p.hidden && !p.archived)
            {
                return Err(UNAVAILABLE.into());
            }
            if store::linked_profile(root, id)?.is_none() {
                let (_, config) = crate::profile_dirs::claude(root, id, false)?;
                return Ok(config);
            }
        }
        source_dir(home, root, Provider::Claude, id)
            .ok_or_else(|| "No local Claude Code configuration for this profile.".into())
    }
    fn make_command(
        app_exe: &Path,
        cli: &Path,
        config: &Path,
        id: Option<Uuid>,
    ) -> Result<String, String> {
        let reporter = format!("{} --claude-status-line {}", quoted(app_exe)?, key(id));
        let settings = serde_json::json!({"statusLine":{"type":"command","command":reporter}});
        Ok(format!("/usr/bin/env -u ANTHROPIC_API_KEY -u ANTHROPIC_AUTH_TOKEN -u CLAUDE_CODE_OAUTH_TOKEN CLAUDE_CONFIG_DIR={} {} --settings {}",
            quoted(config)?,quoted(cli)?,shell_quote(&settings.to_string())))
    }
    pub(super) async fn prepare(
        app: tauri::AppHandle,
        id: Option<Uuid>,
        start: bool,
    ) -> Result<String, String> {
        let home = app
            .path()
            .home_dir()
            .map_err(|_| "Home directory unavailable.")?;
        let exe = env::current_exe().map_err(|_| "Switchboard path unavailable.")?;
        let cli = [
            home.join(".local/bin/claude"),
            PathBuf::from("/opt/homebrew/bin/claude"),
            PathBuf::from("/usr/local/bin/claude"),
        ]
        .into_iter()
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
        })
        .ok_or("Install Claude Code to start a reporting session.")?;
        store::store_task(app, move |root| {
            let config = config_dir(&home, root, id)?;
            let cmd = make_command(&exe, &cli, &config, id)?;
            if start {
                let folder = root.join("Reporting");
                store::private_dir(&folder)?;
                let work = folder.join(key(id));
                store::private_dir(&work)?;
                let file = folder.join(format!("Claude-{}.command", key(id)));
                let script = format!(
                    "#!/bin/zsh -f\ncd {} || exit 1\nexec {}\n",
                    quoted(&work)?,
                    cmd
                );
                // A new Terminal session is started only by the dedicated button.
                store::atomic_write(&file, script.as_bytes())?;
                fs::set_permissions(&file, fs::Permissions::from_mode(0o700))
                    .map_err(|_| "Cannot prepare Terminal launcher.")?;
                let status = std::process::Command::new("/usr/bin/open")
                    .args(["-a", "/System/Applications/Utilities/Terminal.app"])
                    .arg(&file)
                    .status()
                    .map_err(|_| "Cannot start Terminal.")?;
                if !status.success() {
                    return Err("Terminal could not open the launcher.".into());
                }
            }
            Ok(cmd)
        })
        .await
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::fs::symlink;
        #[test]
        fn reporting_does_not_recreate_a_missing_managed_config() {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path();
            let id = Uuid::new_v4();
            let profile = crate::Profile {
                id,
                provider: Provider::Claude,
                name: "Test".into(),
                color: "original".into(),
                archived: false,
                hidden: false,
            };
            store::write(root, &[profile]).unwrap();
            fs::write(root.join("activity.json"), r#"{"enabled":true}"#).unwrap();
            let config = config_dir(root, root, Some(id)).unwrap();
            fs::remove_dir(&config).unwrap();
            assert!(config_dir(root, root, Some(id)).is_err());
            assert!(!config.exists());
        }

        fn sample() -> Snapshot {
            parse(br#"{"private":"discard","rate_limits":{"five_hour":{"used_percentage":18.5,"resets_at":2200,"extra":"discard"},"seven_day":{"used_percentage":64,"resets_at":54321}}}"#.as_slice(),1000).unwrap()
        }
        #[test]
        fn extracts_only_numeric_windows() {
            let v = serde_json::to_value(sample()).unwrap();
            assert_eq!(
                v,
                serde_json::json!({"observed_at":1000,"rate_limits":{"five_hour":{"used_percentage":18.5,"resets_at":2200},"seven_day":{"used_percentage":64.0,"resets_at":54321}}})
            );
            for invalid in [
                "{}",
                r#"{"rate_limits":{"five_hour":{"used_percentage":101,"resets_at":1010}}}"#,
                r#"{"rate_limits":{"seven_day":{"used_percentage":93,"resets_at":1000}}}"#,
            ] {
                assert!(parse(invalid.as_bytes(), 1000).is_none());
            }
            assert!(parse(io::repeat(0), 1000).is_none());
        }
        #[test]
        fn output_is_gated_profile_scoped_and_expires() {
            let t = tempfile::tempdir().unwrap();
            let home = t.path();
            let root = home.join("app");
            let dir = home.join(".claude");
            fs::create_dir(&root).unwrap();
            fs::create_dir(&dir).unwrap();
            let record = sample();
            assert!(persist(&root, home, &dir, None, &record).is_err());
            fs::write(root.join("activity.json"), r#"{"enabled":true}"#).unwrap();
            assert!(persist(&root, home, home, None, &record).is_err());
            assert!(persist(&root, home, &dir, Some(Uuid::new_v4()), &record).is_err());
            persist(&root, home, &dir, None, &record).unwrap();
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
            for (now, n) in [(1010, 2), (2200, 1), (54321, 0)] {
                let mut u = Usage::default();
                merge_reports(&root, None, now, &mut u);
                assert_eq!(u.limits.len(), n);
            }
            let link = report_path(&root, None);
            fs::remove_file(&link).unwrap();
            symlink(root.join("activity.json"), link).unwrap();
            assert!(persist(&root, home, &dir, None, &record).is_err());
        }
        #[test]
        fn command_uses_a_new_session_and_quotes_its_own_paths() {
            let cmd = make_command(
                Path::new("/Users/a'b/App"),
                Path::new("/test/claude"),
                Path::new("/test/Claude Code"),
                None,
            )
            .unwrap();
            assert!(cmd.contains("CLAUDE_CONFIG_DIR='/test/Claude Code'"));
            assert!(cmd.contains("--settings"));
            assert!(!cmd.contains("--resume"));
            assert!(!cmd.contains("--continue"));
            assert!(
                make_command(Path::new("/tmp/\n"), Path::new("/x"), Path::new("/c"), None).is_err()
            );
        }
    }
}
#[cfg(target_os = "macos")]
pub(crate) use mac::status_line;

#[cfg(not(target_os = "macos"))]
mod mac {
    pub(super) async fn prepare(
        _: tauri::AppHandle,
        _: Option<uuid::Uuid>,
        _: bool,
    ) -> Result<String, String> {
        Err("Claude Code reporting is currently available on macOS.".into())
    }
}

#[tauri::command]
pub(crate) async fn claude_reporting_command(
    app: tauri::AppHandle,
    id: Option<Uuid>,
) -> Result<String, String> {
    mac::prepare(app, id, false).await
}
#[tauri::command]
pub(crate) async fn start_reporting_session(
    app: tauri::AppHandle,
    id: Option<Uuid>,
) -> Result<(), String> {
    mac::prepare(app, id, true).await.map(|_| ())
}
