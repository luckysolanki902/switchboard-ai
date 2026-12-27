use super::Profile;
use fs2::FileExt;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tauri::Manager;

pub(super) fn validate(name: &str, color: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err("Name must contain 1–60 characters.".into());
    }
    if color != "original"
        && (color.len() != 7
            || !color.starts_with('#')
            || !color[1..].bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("Choose a valid color.".into());
    }
    Ok(())
}
pub(super) fn read(root: &Path) -> Result<Vec<Profile>, String> {
    match fs::read(root.join("profiles.json")) {
        Ok(bytes) => {
            let profiles: Vec<Profile> = serde_json::from_slice(&bytes)
                .map_err(|e| format!("Could not read profiles: {e}"))?;
            let mut ids = std::collections::HashSet::new();
            for p in &profiles {
                validate(&p.name, &p.color).map_err(|e| format!("Invalid saved profile: {e}"))?;
                if !ids.insert(p.id) {
                    return Err("Profile store contains duplicate IDs".into());
                }
            }
            Ok(profiles)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if root.join("profiles.json.bak").exists() {
                Err("The profile store is missing but a backup exists. Restore profiles.json.bak before continuing.".into())
            } else {
                Ok(vec![])
            }
        }
        Err(e) => Err(e.to_string()),
    }
}
pub(super) fn write(root: &Path, profiles: &[Profile]) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let data = serde_json::to_vec_pretty(profiles).map_err(|e| e.to_string())?;
    let path = root.join("profiles.json");
    match fs::read(&path) {
        Ok(previous) => atomic_write(&root.join("profiles.json.bak"), &previous)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    atomic_write(&path, &data)
}

pub(super) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    atomicwrites::AtomicFile::new(path, atomicwrites::AllowOverwrite)
        .write(|file| std::io::Write::write_all(file, bytes))
        .map_err(|error| format!("Could not write {}: {error}", path.display()))
}

pub(super) fn private_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| e.to_string())?;
    require_private_dir(path)
}

// Check an existing directory without ever creating an empty replacement.
pub(super) fn require_private_dir(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_dir() || is_link(&metadata) {
        return Err(format!(
            "Use a local directory for profile data: {}",
            path.display()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
// Reject linked or virtualized profile paths before passing them to a vendor process.
pub(super) fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(target_os = "windows"))]
    metadata.file_type().is_symlink()
}

/// Folders that an earlier Switchboard release created for a profile. A missing
/// account home means that the profile uses the provider's default one.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct LinkedProfile {
    pub(super) desktop: PathBuf,
    pub(super) account_home: Option<PathBuf>,
}

pub(super) fn link_path(root: &Path, id: uuid::Uuid) -> PathBuf {
    root.join("linked-native-profiles")
        .join(format!("{id}.json"))
}

pub(super) fn existing_dir(path: &Path) -> bool {
    path.is_absolute()
        && fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir() && !is_link(&metadata))
}

/// Finds the existing folders of a profile carried over from an earlier release.
/// An unusable record is an error. Falling back to a new folder would open the
/// profile signed out and without its sessions.
pub(super) fn linked_profile(root: &Path, id: uuid::Uuid) -> Result<Option<LinkedProfile>, String> {
    let path = link_path(root, id);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() && !is_link(&metadata) => {}
        Ok(_) => return Err("Use a private local file for the profile location.".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Could not read the profile location: {error}")),
    }
    let bytes =
        fs::read(&path).map_err(|error| format!("Could not read the profile location: {error}"))?;
    let linked: LinkedProfile = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Invalid saved profile location: {error}"))?;
    for folder in std::iter::once(&linked.desktop).chain(&linked.account_home) {
        if !existing_dir(folder) {
            return Err(format!(
                "The existing folder for this profile is unavailable: {}. The profile was not opened, so its sessions stay where they are.",
                folder.display()
            ));
        }
    }
    Ok(Some(linked))
}

// Locks the store across manager processes as well as threads.
pub(super) fn lock_store(root: &Path) -> Result<fs::File, String> {
    private_dir(root)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("profiles.lock"))
        .map_err(|e| e.to_string())?;
    file.lock_exclusive().map_err(|e| e.to_string())?;
    Ok(file)
}
pub(super) fn root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    // Debug builds can run UI smoke tests against disposable data without touching real profiles.
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("SWITCHBOARD_TEST_DATA_DIR") {
        let path = PathBuf::from(path);
        if !path.is_absolute() {
            return Err("Test data directory must be absolute".into());
        }
        return Ok(path);
    }
    app.path().app_data_dir().map_err(|e| e.to_string())
}
/// The saved profiles, including any that the earlier 1.x app still lists on this Mac.
pub(super) async fn load_profiles(app: tauri::AppHandle) -> Result<Vec<Profile>, String> {
    // Never bring real profiles into the disposable data of a UI smoke test.
    #[cfg(debug_assertions)]
    if std::env::var_os("SWITCHBOARD_TEST_DATA_DIR").is_some() {
        return store_task(app, read).await;
    }
    #[cfg(target_os = "macos")]
    if let Ok(home) = app.path().home_dir() {
        return store_task(app, move |root| {
            super::legacy::read_with_import(root, &home)
        })
        .await;
    }
    store_task(app, read).await
}
pub(super) async fn store_task<T: Send + 'static>(
    app: tauri::AppHandle,
    work: impl FnOnce(&Path) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = root(&app)?;
        let _file_lock = lock_store(&root)?;
        work(&root)
    })
    .await
    .map_err(|error| format!("Could not finish profile operation: {error}"))?
}

pub(super) async fn change_profiles(
    app: tauri::AppHandle,
    change: impl FnOnce(&mut Vec<Profile>) -> Result<(), String> + Send + 'static,
) -> Result<Vec<Profile>, String> {
    #[cfg(target_os = "macos")]
    let handle = app.clone();
    let result = store_task(app, move |root| {
        let mut profiles = read(root)?;
        change(&mut profiles)?;
        write(root, &profiles)?;
        Ok(profiles)
    })
    .await;
    #[cfg(target_os = "macos")]
    if result.is_ok() {
        super::tray::refresh(&handle);
    }
    result
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct AppLabel {
    pub(super) name: String,
    pub(super) color: String,
}

pub(super) type AppLabels = std::collections::BTreeMap<super::Provider, AppLabel>;

pub(super) fn read_app_labels(root: &Path) -> Result<AppLabels, String> {
    match fs::read(root.join("desktop-app-labels.json")) {
        Ok(bytes) => {
            let labels: AppLabels = serde_json::from_slice(&bytes)
                .map_err(|error| format!("Could not read existing app labels: {error}"))?;
            for label in labels.values() {
                validate(&label.name, &label.color)?;
            }
            Ok(labels)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(AppLabels::new()),
        Err(error) => Err(format!("Could not read existing app labels: {error}")),
    }
}

pub(super) fn write_app_labels(root: &Path, labels: &AppLabels) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(labels).map_err(|error| error.to_string())?;
    atomic_write(&root.join("desktop-app-labels.json"), &bytes)
}
