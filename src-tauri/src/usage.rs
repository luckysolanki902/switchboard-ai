//! Read-only, opt-in local summaries. The UI supplies an existing provider
//! or a saved profile ID, never a filesystem path.
use crate::{store, Provider};
use chrono::Local;
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::Manager;
use uuid::Uuid;

mod antigravity;
mod claude;
mod codex;
mod cursor;
pub(crate) mod extras;
mod grok;
pub(crate) mod preference;
pub(crate) mod reporting;

// The Grok Build CLI is an additional read-only source.
#[derive(serde::Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ActivitySource {
    Codex,
    Cursor,
    Claude,
    Antigravity,
    Grok,
}

#[derive(Default, Debug, Serialize)]
pub(crate) struct Usage {
    days: Vec<Day>,
    limits: Vec<Limit>,
    partial: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    history: Option<History>,
}

#[derive(Debug, Serialize)]
struct History {
    conversations: u64,
    latest: String,
}

#[derive(Debug, Serialize)]
struct Day {
    date: String,
    tokens: Option<u64>,
    sessions: Option<u64>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Limit {
    minutes: u32,
    used_percent: f64,
    resets_at: i64,
    observed_at: i64,
}

fn source_dir(home: &Path, data: &Path, provider: Provider, id: Option<Uuid>) -> Option<PathBuf> {
    let (base, components) = match id {
        None => (
            home,
            vec![match provider {
                Provider::Codex => ".codex".to_owned(),
                Provider::Claude => ".claude".to_owned(),
                Provider::Antigravity | Provider::Cursor => return Some(home.to_owned()),
            }],
        ),
        Some(id) => {
            let profiles = store::read(data).ok()?;
            profiles
                .iter()
                .find(|p| p.id == id && p.provider == provider && !p.archived && !p.hidden)?;
            if !provider.is_editor() {
                if let Some(linked) = store::linked_profile(data, id).ok()? {
                    return linked
                        .account_home
                        .or_else(|| source_dir(home, data, provider, None));
                }
            }
            (
                data,
                vec![
                    "native-profiles".to_owned(),
                    id.to_string(),
                    match provider {
                        Provider::Codex => "codex-home".to_owned(),
                        Provider::Claude => "claude-code".to_owned(),
                        Provider::Antigravity | Provider::Cursor => "home".to_owned(),
                    },
                ],
            )
        }
    };
    let mut dir = base.to_owned();
    for component in components {
        dir.push(component);
        let meta = dir.symlink_metadata().ok()?;
        if !meta.is_dir() || store::is_link(&meta) {
            return None;
        }
    }
    Some(dir)
}

fn collect(
    home: &Path,
    data: &Path,
    source: ActivitySource,
    id: Option<Uuid>,
) -> Result<Usage, String> {
    if !preference::read(data)? {
        return Err("Local activity is off.".into());
    }
    let now = Local::now();
    let (today, stamp) = (now.date_naive(), now.timestamp());
    let provider = match (source, id) {
        (ActivitySource::Antigravity, _) => Provider::Antigravity,
        (ActivitySource::Cursor, _) => Provider::Cursor,
        (ActivitySource::Grok, None) => return Ok(grok::collect(home, today, stamp)),
        (ActivitySource::Codex, _) => Provider::Codex,
        (ActivitySource::Claude, _) => Provider::Claude,
        _ => return Err("This source has no managed profiles.".into()),
    };
    let Some(dir) = source_dir(home, data, provider, id) else {
        return Ok(Usage::default());
    };
    Ok(match provider {
        Provider::Claude => {
            let mut summary = claude::collect(&dir, today, stamp);
            reporting::merge_reports(data, id, stamp, &mut summary);
            summary
        }
        Provider::Codex => codex::collect(&dir, today, stamp),
        Provider::Antigravity => antigravity::collect(&dir, today, stamp),
        Provider::Cursor => cursor::collect(&dir, today, stamp),
    })
}

#[tauri::command]
pub(crate) async fn local_usage(
    app: tauri::AppHandle,
    provider: ActivitySource,
    id: Option<Uuid>,
) -> Result<Usage, String> {
    let home = app
        .path()
        .home_dir()
        .map_err(|_| "Local activity is unavailable.")?;
    let data = store::root(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let summary = collect(&home, &data, provider, id)?;
        // Drop results of an in-flight read if the user just opted out.
        if !preference::read(&data)? {
            return Err("Local activity is off.".into());
        }
        Ok(summary)
    })
    .await
    .map_err(|_| "Could not read local usage.".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Profile;

    #[test]
    fn all_readers_require_opt_in_and_only_managed_providers_accept_ids() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for s in [
            ActivitySource::Codex,
            ActivitySource::Claude,
            ActivitySource::Antigravity,
            ActivitySource::Cursor,
            ActivitySource::Grok,
        ] {
            assert!(collect(root, root, s, None).is_err());
        }
        std::fs::write(root.join("activity.json"), r#"{"enabled":true}"#).unwrap();
        assert!(collect(root, root, ActivitySource::Grok, Some(Uuid::new_v4())).is_err());
    }

    #[test]
    fn managed_editor_stats_never_fall_back_to_the_desktop_home() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        for provider in [Provider::Antigravity, Provider::Cursor] {
            let mut profile = Profile {
                id: Uuid::new_v4(),
                provider,
                name: "Test".to_string(),
                color: "original".to_string(),
                hidden: false,
                archived: false,
            };
            let id = Some(profile.id);
            store::write(data, std::slice::from_ref(&profile)).unwrap();
            assert_eq!(source_dir(data, data, provider, id), None);
            let dir = data
                .join("native-profiles")
                .join(profile.id.to_string())
                .join("home");
            std::fs::create_dir_all(&dir).unwrap();
            assert_eq!(source_dir(data, data, provider, id), Some(dir));
            assert_eq!(source_dir(data, data, Provider::Codex, id), None);
            profile.hidden = true;
            store::write(data, &[profile]).unwrap();
            assert_eq!(source_dir(data, data, provider, id), None);
        }
    }

    #[test]
    fn a_linked_profile_reads_its_existing_account_home() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("data");
        let desktop = temp.path().join("desktop");
        let account = temp.path().join("account");
        let original = temp.path().join(".claude");
        let links = root.join("linked-native-profiles");
        for dir in [&desktop, &account, &original, &links] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let profile = Profile {
            id: Uuid::new_v4(),
            name: "Earlier".into(),
            provider: Provider::Claude,
            color: "original".into(),
            hidden: false,
            archived: false,
        };
        store::write(&root, std::slice::from_ref(&profile)).unwrap();
        // A folder left behind by a release that ignored links must not win.
        std::fs::create_dir_all(
            root.join("native-profiles")
                .join(profile.id.to_string())
                .join("claude-code"),
        )
        .unwrap();
        let record = links.join(format!("{}.json", profile.id));
        for (saved, expected) in [(Some(&account), &account), (None, &original)] {
            let json = serde_json::json!({"desktop": desktop, "account_home": saved});
            std::fs::write(&record, json.to_string()).unwrap();
            assert_eq!(
                source_dir(temp.path(), &root, Provider::Claude, Some(profile.id)).as_ref(),
                Some(expected)
            );
        }
        std::fs::write(&record, "broken").unwrap();
        assert_eq!(
            source_dir(temp.path(), &root, Provider::Claude, Some(profile.id)),
            None
        );
    }

    #[test]
    fn a_managed_profile_never_uses_the_original_folder() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let original = root.join(".codex");
        std::fs::create_dir(&original).unwrap();
        let mut profile = Profile {
            id: Uuid::new_v4(),
            name: "Example".into(),
            provider: Provider::Codex,
            color: "original".into(),
            hidden: false,
            archived: false,
        };
        let id = Some(profile.id);
        let dir = root
            .join("native-profiles")
            .join(profile.id.to_string())
            .join("codex-home");
        assert_eq!(
            source_dir(root, root, Provider::Codex, None),
            Some(original)
        );
        store::write(root, std::slice::from_ref(&profile)).unwrap();
        assert_eq!(source_dir(root, root, Provider::Codex, id), None);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(source_dir(root, root, Provider::Codex, id), Some(dir));
        assert_eq!(source_dir(root, root, Provider::Claude, id), None);
        profile.archived = true;
        store::write(root, &[profile]).unwrap();
        assert_eq!(source_dir(root, root, Provider::Codex, id), None);
    }
}
