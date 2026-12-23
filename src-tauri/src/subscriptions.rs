//! Manual dates are calendar days, independent of usage windows and account logins.
use crate::{store, Provider};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::Path,
};
use uuid::Uuid;

const FILE: &str = "subscriptions.json";
const MAX_BYTES: u64 = 1024 * 1024;
const INVALID: &str = "Could not verify saved subscription dates.";
const UNAVAILABLE: &str = "Choose an active Claude or Codex profile.";

type Dates = BTreeMap<String, String>;
type Visible = BTreeMap<String, Provider>;

// Keep the provider alongside the ID. A restored profile store must not move
// a saved date to a different provider that happens to have the same ID.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    key: String,
    provider: Provider,
    date: String,
}

fn valid_date(date: &str) -> bool {
    date.len() == 10
        && !date.starts_with("0000")
        && NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok_and(|d| d.to_string() == date)
}

fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return false;
        }
    }
    meta.is_file() && !store::is_link(meta)
}

fn visible(root: &Path) -> Result<Visible, String> {
    let dir = root.symlink_metadata().map_err(|_| INVALID)?;
    if !dir.is_dir() || store::is_link(&dir) {
        return Err(INVALID.into());
    }
    match root.join("profiles.json").symlink_metadata() {
        Ok(meta) if regular(&meta) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        _ => return Err(INVALID.into()),
    }
    let mut profiles = BTreeMap::from([
        ("codex".into(), Provider::Codex),
        ("claude".into(), Provider::Claude),
    ]);
    for p in store::read(root)? {
        if !p.hidden && !p.archived && !p.provider.is_editor() && !p.id.is_nil() {
            profiles.insert(p.id.to_string(), p.provider);
        }
    }
    Ok(profiles)
}

fn records(root: &Path) -> Result<Vec<Record>, String> {
    let path = root.join(FILE);
    match path.symlink_metadata() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Ok(meta) if regular(&meta) && meta.len() <= MAX_BYTES => {}
        _ => return Err(INVALID.into()),
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|_| INVALID)?;
    if !regular(&file.metadata().map_err(|_| INVALID)?) {
        return Err(INVALID.into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID)?;
    if bytes.len() > MAX_BYTES as usize {
        return Err(INVALID.into());
    }
    let rows: Vec<Record> = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    let mut keys = BTreeSet::new();
    for row in &rows {
        let valid_key = match row.key.as_str() {
            "codex" => row.provider == Provider::Codex,
            "claude" => row.provider == Provider::Claude,
            key => Uuid::parse_str(key).is_ok_and(|id| !id.is_nil() && id.to_string() == key),
        };
        if !valid_key
            || row.provider.is_editor()
            || !valid_date(&row.date)
            || !keys.insert(&row.key)
        {
            return Err(INVALID.into());
        }
    }
    Ok(rows)
}

fn filter(rows: Vec<Record>, visible: &Visible) -> Dates {
    rows.into_iter()
        .filter(|r| visible.get(&r.key) == Some(&r.provider))
        .map(|r| (r.key, r.date))
        .collect()
}

fn read(root: &Path) -> Result<Dates, String> {
    let profiles = visible(root)?;
    Ok(filter(records(root)?, &profiles))
}

fn set(
    root: &Path,
    provider: Provider,
    id: Option<Uuid>,
    date: Option<String>,
) -> Result<Dates, String> {
    let profiles = visible(root)?;
    let key = match (provider, id) {
        (Provider::Codex, None) => "codex".to_owned(),
        (Provider::Claude, None) => "claude".to_owned(),
        (_, Some(id)) => id.to_string(),
        _ => return Err(UNAVAILABLE.into()),
    };
    if profiles.get(&key) != Some(&provider) {
        return Err(UNAVAILABLE.into());
    }
    if date.as_deref().is_some_and(|d| !valid_date(d)) {
        return Err("Enter a valid date in YYYY-MM-DD format.".into());
    }
    let mut rows = records(root)?;
    // Retain hidden and archived entries for restoration, without exposing them.
    if let Some(i) = rows.iter().position(|r| r.key == key) {
        if rows[i].provider != provider {
            return Err(INVALID.into());
        }
        rows.remove(i);
    }
    if let Some(date) = date {
        rows.push(Record {
            key,
            provider,
            date,
        });
    }
    let bytes = serde_json::to_vec(&rows).map_err(|_| INVALID)?;
    if bytes.len() > MAX_BYTES as usize {
        return Err("Too many saved subscription dates.".into());
    }
    store::atomic_write(&root.join(FILE), &bytes)?;
    Ok(filter(rows, &profiles))
}

#[tauri::command]
pub(crate) async fn subscription_dates(app: tauri::AppHandle) -> Result<Dates, String> {
    store::store_task(app, read).await
}

#[tauri::command]
pub(crate) async fn set_subscription_date(
    app: tauri::AppHandle,
    provider: Provider,
    id: Option<Uuid>,
    date: Option<String>,
) -> Result<Dates, String> {
    store::store_task(app, move |root| set(root, provider, id, date)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Profile;

    fn profile(provider: Provider) -> Profile {
        Profile {
            id: Uuid::new_v4(),
            provider,
            name: "Main".into(),
            color: "original".into(),
            hidden: false,
            archived: false,
        }
    }

    #[test]
    fn separate_dates_survive_rename_and_clear() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut p = profile(Provider::Claude);
        let id = Some(p.id);
        store::write(root, &[p.clone()]).unwrap();
        assert!(read(root).unwrap().is_empty());
        assert!(!root.join(FILE).exists());
        set(root, Provider::Codex, None, Some("2020-02-29".into())).unwrap();
        set(root, Provider::Claude, None, Some("2028-12-31".into())).unwrap();
        set(root, Provider::Claude, id, Some("2027-03-04".into())).unwrap();
        p.name = "New name".into();
        store::write(root, &[p.clone()]).unwrap();
        let dates = read(root).unwrap();
        assert_eq!(dates["codex"], "2020-02-29");
        assert_eq!(dates["claude"], "2028-12-31");
        assert_eq!(dates[&p.id.to_string()], "2027-03-04");
        assert_eq!(set(root, Provider::Claude, id, None).unwrap().len(), 2);
        assert!(!read(root).unwrap().contains_key(&p.id.to_string()));
    }

    #[test]
    fn only_visible_matching_profiles_can_access_their_dates() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut p = profile(Provider::Codex);
        let id = Some(p.id);
        store::write(root, &[p.clone()]).unwrap();
        let date = Some("2028-03-20".to_owned());
        set(root, p.provider, id, date.clone()).unwrap();
        for (provider, target) in [
            (Provider::Claude, id),
            (Provider::Codex, Some(Uuid::nil())),
            (Provider::Codex, Some(Uuid::new_v4())),
            (Provider::Antigravity, None),
            (Provider::Cursor, id),
        ] {
            assert!(set(root, provider, target, date.clone()).is_err());
        }
        for (hidden, archived) in [(true, false), (false, true)] {
            p.hidden = hidden;
            p.archived = archived;
            store::write(root, &[p.clone()]).unwrap();
            assert!(read(root).unwrap().is_empty());
            assert!(set(root, p.provider, id, None).is_err());
        }
        let result = set(root, Provider::Claude, None, date).unwrap();
        assert_eq!(result.len(), 1);
        p.archived = false;
        store::write(root, &[p.clone()]).unwrap();
        assert_eq!(read(root).unwrap().len(), 2);
        p.provider = Provider::Claude;
        store::write(root, &[p]).unwrap();
        assert_eq!(read(root).unwrap().len(), 1);
        assert!(set(root, Provider::Claude, id, None).is_err());
    }

    #[test]
    fn malformed_dates_and_corrupt_files_are_never_overwritten() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for value in ["", "2026-02-29", "2026-4-09", "0000-02-01", "2026-01-01Z"] {
            assert!(set(root, Provider::Claude, None, Some(value.into())).is_err());
        }
        let path = root.join(FILE);
        assert!(!path.exists());
        for contents in [
            "invalid",
            r#"[{"key":"codex","provider":"claude","date":"2026-01-01"}]"#,
            r#"[{"key":"claude","provider":"claude","date":"2026-02-29"}]"#,
            r#"[{"key":"../bad","provider":"codex","date":"2026-01-01"}]"#,
            r#"[{"key":"codex","provider":"codex","date":"2026-01-01"},{"key":"codex","provider":"codex","date":"2026-02-01"}]"#,
        ] {
            fs::write(&path, contents).unwrap();
            assert!(read(root).is_err());
            assert!(set(root, Provider::Codex, None, None).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), contents);
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_linked_subscription_files() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let target = root.join("other.json");
        let path = root.join(FILE);
        fs::write(&target, "[]").unwrap();
        for hard in [false, true] {
            if hard {
                fs::hard_link(&target, &path).unwrap();
            } else {
                symlink(&target, &path).unwrap();
            }
            assert!(read(root).is_err());
            assert!(set(root, Provider::Codex, None, Some("2027-01-01".into())).is_err());
            fs::remove_file(&path).unwrap();
        }
        assert_eq!(fs::read_to_string(target).unwrap(), "[]");
    }
}
