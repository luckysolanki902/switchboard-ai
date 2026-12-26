//! Brings over profiles from the earlier Switchboard 1.x app. Only its profile
//! list is read. Its folders stay in place and are used through link records.
use super::{Profile, Provider};
use crate::store::{self, existing_dir, link_path, private_dir, validate, LinkedProfile};
use serde::Deserialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    version: u32,
    profiles: Vec<Entry>,
    #[serde(default, rename = "hiddenProfileIDs")]
    hidden: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    app: Provider,
    name: String,
    color: String,
    is_default: bool,
    adopted_folder: Option<String>,
}

/// The saved profiles, after adding any 1.x profile that is not listed yet.
/// A problem with the 1.x data never hides the profiles that are already saved.
pub(super) fn read_with_import(root: &Path, home: &Path) -> Result<Vec<Profile>, String> {
    let mut profiles = store::read(root)?;
    let imported = import(root, home, &profiles).and_then(|added| {
        if added.is_empty() {
            return Ok(None);
        }
        let combined = [profiles.as_slice(), &added].concat();
        store::write(root, &combined)?;
        Ok(Some(combined))
    });
    match imported {
        Ok(Some(combined)) => profiles = combined,
        Ok(None) => {}
        Err(error) => eprintln!("Could not import Switchboard 1.x profiles: {error}"),
    }
    Ok(profiles)
}

// Links are written before the profile list. An interrupted import leaves no
// listed profile that would open in a new, empty folder.
fn import(root: &Path, home: &Path, saved: &[Profile]) -> Result<Vec<Profile>, String> {
    let base = home.join("Library/Application Support/Switchboard");
    let bytes = match fs::read(base.join("config.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => return Err(error.to_string()),
    };
    let config: Config = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if config.version != 1 {
        return Err(format!("Unsupported version {}.", config.version));
    }
    let mut added: Vec<Profile> = Vec::new();
    // The original account already has its own row for the installed app.
    for entry in config.profiles.iter().filter(|entry| !entry.is_default) {
        let id = profile_id(&entry.id);
        let listed = saved.iter().chain(&added).any(|p| p.id == id);
        let link = link_path(root, id);
        let linked = link.symlink_metadata().is_ok();
        if listed && linked {
            continue;
        }
        // 1.x counted visible characters, so its names can exceed the limit here.
        let name: String = entry.name.chars().take(60).collect();
        let folders = match validate(&name, &entry.color)
            .and_then(|()| (!linked).then(|| folders(&base, home, entry)).transpose())
        {
            Ok(folders) => folders,
            Err(error) => {
                eprintln!("Skipped a Switchboard 1.x profile: {error}");
                continue;
            }
        };
        if let Some(folders) = folders {
            private_dir(&root.join("linked-native-profiles"))?;
            let record = serde_json::to_vec_pretty(&folders).map_err(|error| error.to_string())?;
            store::atomic_write(&link, &record)?;
        }
        if !listed {
            added.push(Profile {
                id,
                name,
                provider: entry.app,
                color: entry.color.clone(),
                hidden: config.hidden.contains(&entry.id),
                archived: false,
            });
        }
    }
    Ok(added)
}

// A stable ID lets later runs recognize profiles that were already brought over,
// including renamed and removed ones.
fn profile_id(legacy_id: &str) -> Uuid {
    let name = format!("switchboard-local-profile:{legacy_id}");
    Uuid::new_v5(&Uuid::NAMESPACE_URL, name.as_bytes())
}

// Follows the 1.x rules for locations. Nothing from its profile list
// can point outside its own profile folder or a dot folder in the home folder.
fn folders(base: &Path, home: &Path, entry: &Entry) -> Result<LinkedProfile, String> {
    let stock = match entry.app {
        Provider::Claude => ".claude",
        Provider::Codex => ".codex",
        Provider::Antigravity | Provider::Cursor => return Err("Unknown app.".into()),
    };
    let valid_id = entry.id.len() <= 40
        && entry.id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && entry
            .id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !valid_id {
        return Err("Invalid profile ID.".into());
    }
    let own = base.join("profiles").join(&entry.id);
    let account_home: Option<PathBuf> = match entry.adopted_folder.as_deref() {
        Some(folder) if folder == stock => None,
        Some(folder) => {
            let valid = folder.starts_with(stock)
                && !folder.contains("..")
                && folder
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
            if !valid {
                return Err("Invalid account folder.".into());
            }
            Some(home.join(folder))
        }
        None => Some(own.join(&stock[1..])),
    };
    let desktop = own.join("desktop");
    // 1.x creates a profile's own account folder at launch if it is not there yet.
    if let (None, Some(folder), true) =
        (&entry.adopted_folder, &account_home, existing_dir(&desktop))
    {
        private_dir(folder)?;
    }
    for folder in std::iter::once(&desktop).chain(&account_home) {
        if !existing_dir(folder) {
            return Err(format!("{} is unavailable.", folder.display()));
        }
    }
    Ok(LinkedProfile {
        desktop,
        account_home,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    struct Fixture {
        home: tempfile::TempDir,
        base: PathBuf,
        root: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            let support = home.path().join("Library/Application Support");
            let base = support.join("Switchboard");
            let root = support.join("ai.switchboard.desktop");
            fs::create_dir_all(&base).unwrap();
            fs::create_dir_all(&root).unwrap();
            Self { home, base, root }
        }
        fn folders(&self, id: &str, account: &str) {
            for folder in ["desktop", account] {
                fs::create_dir_all(self.base.join("profiles").join(id).join(folder)).unwrap();
            }
        }
        fn config(&self, profiles: Value) {
            let config = json!({
                "version": 1, "profiles": profiles, "routeLinks": true, "appPaths": {},
                "hiddenProfileIDs": ["bbbbbbbbbbbb"],
            });
            fs::write(self.base.join("config.json"), config.to_string()).unwrap();
        }
        fn read(&self) -> Vec<Profile> {
            read_with_import(&self.root, self.home.path()).unwrap()
        }
    }

    fn entry(id: &str, app: &str, name: &str) -> Value {
        json!({"id": id, "app": app, "name": name, "color": "#30A46C",
            "symbol": "star.fill", "isDefault": false})
    }

    #[test]
    fn brings_over_each_added_profile_once_with_its_folders() {
        let f = Fixture::new();
        f.folders("aaaaaaaaaaaa", "claude");
        f.folders("bbbbbbbbbbbb", "codex");
        f.folders("cccccccccccc", "claude");
        f.folders("dddddddddddd", "claude");
        fs::create_dir(f.home.path().join(".claude-work")).unwrap();
        let mut original = entry("claude-main", "claude", "Main");
        original["isDefault"] = json!(true);
        let mut stock = entry("cccccccccccc", "claude", "Stock");
        stock["adoptedFolder"] = json!(".claude");
        let mut adopted = entry("dddddddddddd", "claude", "Adopted");
        adopted["adoptedFolder"] = json!(".claude-work");
        f.config(json!([
            original,
            entry("aaaaaaaaaaaa", "claude", "Work"),
            entry("bbbbbbbbbbbb", "codex", "Side"),
            stock,
            adopted,
        ]));
        let existing = Profile {
            id: Uuid::new_v4(),
            name: "New".into(),
            provider: Provider::Claude,
            color: "original".into(),
            hidden: false,
            archived: false,
        };
        store::write(&f.root, std::slice::from_ref(&existing)).unwrap();

        let mut profiles = f.read();
        assert_eq!(profiles[0].id, existing.id);
        assert_eq!(
            profiles[1..]
                .iter()
                .map(|p| (p.name.as_str(), p.provider, p.hidden))
                .collect::<Vec<_>>(),
            [
                ("Work", Provider::Claude, false),
                ("Side", Provider::Codex, true),
                ("Stock", Provider::Claude, false),
                ("Adopted", Provider::Claude, false),
            ]
        );
        let own = |id: &str| f.base.join("profiles").join(id);
        for (profile, id, account) in [
            (
                &profiles[1],
                "aaaaaaaaaaaa",
                Some(own("aaaaaaaaaaaa").join("claude")),
            ),
            (
                &profiles[2],
                "bbbbbbbbbbbb",
                Some(own("bbbbbbbbbbbb").join("codex")),
            ),
            (&profiles[3], "cccccccccccc", None),
            (
                &profiles[4],
                "dddddddddddd",
                Some(f.home.path().join(".claude-work")),
            ),
        ] {
            let linked = store::linked_profile(&f.root, profile.id).unwrap().unwrap();
            assert_eq!(linked.desktop, own(id).join("desktop"));
            assert_eq!(linked.account_home, account);
        }

        // Later changes in this app win, and removed profiles stay removed.
        profiles[1].name = "Renamed".into();
        profiles[2].archived = true;
        store::write(&f.root, &profiles).unwrap();
        let again = f.read();
        assert_eq!(again.len(), 5);
        assert_eq!(again[1].name, "Renamed");
        assert!(again[2].archived);
    }

    #[test]
    fn restores_a_missing_link_but_never_replaces_one() {
        let f = Fixture::new();
        f.folders("aaaaaaaaaaaa", "claude");
        f.config(json!([entry("aaaaaaaaaaaa", "claude", "Work")]));
        let link = link_path(&f.root, f.read()[0].id);
        fs::write(&link, "kept").unwrap();
        assert_eq!(f.read().len(), 1);
        assert_eq!(fs::read_to_string(&link).unwrap(), "kept");
        fs::remove_file(&link).unwrap();
        assert_eq!(f.read().len(), 1);
        assert!(store::linked_profile(&f.root, f.read()[0].id)
            .unwrap()
            .is_some());

        // A lost profile list is rebuilt around the existing record.
        fs::write(&link, "kept").unwrap();
        fs::remove_file(f.root.join("profiles.json")).unwrap();
        let _ = fs::remove_file(f.root.join("profiles.json.bak"));
        assert_eq!(f.read()[0].name, "Work");
        assert_eq!(fs::read_to_string(&link).unwrap(), "kept");
    }

    #[test]
    fn accepts_long_names_and_a_missing_own_account_folder() {
        let f = Fixture::new();
        let own = f.base.join("profiles/aaaaaaaaaaaa");
        fs::create_dir_all(own.join("desktop")).unwrap();
        // Fifteen visible characters in 1.x, but 105 Unicode scalars.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}".repeat(15);
        f.config(json!([entry("aaaaaaaaaaaa", "claude", &family)]));
        let profiles = f.read();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name.chars().count(), 60);
        assert_eq!(store::read(&f.root).unwrap().len(), 1);
        let linked = store::linked_profile(&f.root, profiles[0].id)
            .unwrap()
            .unwrap();
        assert_eq!(linked.account_home, Some(own.join("claude")));
        assert!(own.join("claude").is_dir());
    }

    #[test]
    fn skips_unusable_profiles_and_keeps_the_rest() {
        let f = Fixture::new();
        f.folders("aaaaaaaaaaaa", "claude");
        f.folders("bbbbbbbbbbbb", "claude");
        fs::create_dir_all(f.home.path().join("outside/desktop")).unwrap();
        fs::create_dir_all(f.home.path().join("outside/claude")).unwrap();
        let mut escaping = entry("bbbbbbbbbbbb", "claude", "Folder");
        escaping["adoptedFolder"] = json!(".claude/../outside");
        let mut color = entry("bbbbbbbbbbbb", "claude", "Color");
        color["color"] = json!("green");
        f.config(json!([
            entry("../../../../outside", "claude", "Path"),
            entry("eeeeeeeeeeee", "claude", "Missing"),
            escaping,
            color,
            entry("aaaaaaaaaaaa", "claude", "Work"),
        ]));
        let profiles = f.read();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "Work");
        assert_eq!(store::read(&f.root).unwrap().len(), 1);
    }

    #[test]
    fn unreadable_or_absent_1x_data_leaves_saved_profiles_alone() {
        let f = Fixture::new();
        assert!(f.read().is_empty());
        for config in ["broken", r#"{"version":2,"profiles":[]}"#] {
            fs::write(f.base.join("config.json"), config).unwrap();
            assert!(f.read().is_empty());
        }
        assert_eq!(f.root.read_dir().unwrap().count(), 0);
    }

    #[test]
    fn ids_match_links_made_by_the_earlier_migration_script() {
        assert_eq!(
            profile_id("0123456789ab").to_string(),
            "c30534e2-4092-57df-aaab-c9fc70512c1b"
        );
    }
}
