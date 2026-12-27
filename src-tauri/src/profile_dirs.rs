//! The profile lock is held by the caller. Keep a small record outside the
//! vendor folders so a missing profile does not look like a first launch.
use crate::store;
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const MISSING: &str = "This Claude profile is missing a local folder. Restore its original folders before reopening it. No replacement was created.";
const INVALID: &str = "Could not verify the saved Claude profile folders.";

fn present(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() && !store::is_link(&m) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        _ => Err(INVALID.into()),
    }
}

// A reporting session may create the Code folder before Desktop has ever run.
// Record only which folders have been initialized, never their contents.
#[derive(PartialEq)]
enum Initialized {
    Unrecorded,
    Code,
    Both,
}

fn initialized(marker: &Path) -> Result<Initialized, String> {
    match fs::symlink_metadata(marker) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Initialized::Unrecorded),
        Ok(m) if m.is_file() && !store::is_link(&m) && m.len() == 4 => {}
        _ => return Err(INVALID.into()),
    }
    match fs::read(marker).as_deref() {
        Ok(b"code") => Ok(Initialized::Code),
        Ok(b"both") => Ok(Initialized::Both),
        _ => Err(INVALID.into()),
    }
}

/// Managed Claude only. Imported profiles use their existing link records.
pub(super) fn claude(
    root: &Path,
    id: Uuid,
    launch_desktop: bool,
) -> Result<(PathBuf, PathBuf), String> {
    // 1.x imports have deterministic v5 IDs. Launches must have used the
    // linked path before this point. A lost link is not a new profile.
    #[cfg(target_os = "macos")]
    if id.get_version_num() == 5 {
        return Err("This imported Claude profile is missing its folder link. Restore the link before opening it.".into());
    }
    let marker = root.join(format!("claude-folders-{id}"));
    // A saved Desktop history backup is also evidence that both locations
    // were present, even before the first launch with the folder guard.
    let history = root.join("claude-history");
    let has_backup = present(&history)? && present(&history.join(id.to_string()))?;
    let previous = initialized(&marker)?;
    let profiles = root.join("native-profiles");
    let base = profiles.join(id.to_string());
    let desktop = base.join("electron");
    let code = base.join("claude-code");

    // Validate every ancestor before descending. Existing profiles from older
    // builds have no marker, but Desktop always created a Code folder too.
    let has_base = present(&profiles)? && present(&base)?;
    let has_desktop = has_base && present(&desktop)?;
    let has_code = has_base && present(&code)?;
    if (previous != Initialized::Unrecorded || has_desktop) && !has_code
        || (previous == Initialized::Both || has_backup) && !has_desktop
    {
        return Err(MISSING.into());
    }
    let prepare = if has_code {
        store::require_private_dir
    } else {
        store::private_dir
    };
    for dir in [&profiles, &base, &code] {
        prepare(dir)?;
    }
    if has_desktop {
        store::require_private_dir(&desktop)?;
    } else if launch_desktop {
        store::private_dir(&desktop)?;
    }
    if has_desktop || launch_desktop {
        if previous != Initialized::Both {
            store::atomic_write(&marker, b"both")?;
        }
    } else if previous == Initialized::Unrecorded {
        store::atomic_write(&marker, b"code")?;
    }
    Ok((desktop, code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{prepare_native_command, Profile, Provider};

    #[cfg(target_os = "macos")]
    #[test]
    fn a_missing_import_link_never_creates_a_replacement() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v5(&Uuid::NAMESPACE_URL, b"switchboard-local-profile:fixture");
        for desktop in [true, false] {
            assert!(claude(root.path(), id, desktop).is_err());
        }
        assert!(!root.path().join("native-profiles").exists());
    }

    #[test]
    fn a_backup_alone_prevents_an_empty_replacement_on_upgrade() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        fs::create_dir_all(root.path().join("claude-history").join(id.to_string())).unwrap();
        assert!(claude(root.path(), id, true).is_err());
        assert!(!root.path().join("native-profiles").exists());
    }

    #[test]
    fn reporting_before_desktop_keeps_the_same_config_and_never_downgrades_the_guard() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let id = Uuid::new_v4();
        let (desktop, code) = claude(root, id, false).unwrap();
        assert!(!desktop.exists());
        let session = code.join("history");
        fs::write(&session, "fixture").unwrap();
        assert_eq!(claude(root, id, true).unwrap().1, code);
        assert!(desktop.is_dir());
        claude(root, id, false).unwrap();
        fs::remove_dir(&desktop).unwrap();
        for launch in [true, false] {
            assert!(claude(root, id, launch).is_err());
            assert!(!desktop.exists());
        }
        assert_eq!(fs::read_to_string(session).unwrap(), "fixture");
    }

    #[test]
    fn a_missing_code_or_profile_folder_cannot_be_recreated_by_either_launcher() {
        for depth in 0..3 {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let profile = Profile {
                id: Uuid::new_v4(),
                name: "Fixture".into(),
                provider: Provider::Claude,
                color: "#ff1100".into(),
                hidden: false,
                archived: false,
            };
            let plan = || prepare_native_command(root, &profile, Path::new("/unused"));
            plan().unwrap();
            let code = root
                .join("native-profiles")
                .join(profile.id.to_string())
                .join("claude-code");
            let original = code.ancestors().nth(depth).unwrap();
            let saved = root.join("saved");
            fs::rename(original, &saved).unwrap();
            assert!(plan().is_err());
            assert!(claude(root, profile.id, false).is_err());
            assert!(!original.exists());
            fs::rename(saved, original).unwrap();
            plan().unwrap();
        }
    }

    #[test]
    fn earlier_profiles_are_adopted_without_replacing_missing_data() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let id = Uuid::new_v4();
        let base = root.join("native-profiles").join(id.to_string());
        let desktop = base.join("electron");
        let code = base.join("claude-code");
        fs::create_dir_all(&desktop).unwrap();
        assert!(claude(root, id, true).is_err());
        assert!(!code.exists());
        fs::create_dir(&code).unwrap();
        fs::write(desktop.join("history"), "fixture").unwrap();
        claude(root, id, false).unwrap();
        assert_eq!(
            fs::read_to_string(desktop.join("history")).unwrap(),
            "fixture"
        );
        fs::rename(&desktop, root.join("saved")).unwrap();
        assert!(claude(root, id, true).is_err());
        assert!(!desktop.exists());
    }

    #[cfg(unix)]
    #[test]
    fn linked_ancestors_and_malformed_markers_fail_before_creation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let id = Uuid::new_v4();
        let outside = tempfile::tempdir().unwrap();
        let profiles = root.join("native-profiles");
        std::os::unix::fs::symlink(outside.path(), &profiles).unwrap();
        assert!(claude(root, id, true).is_err());
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
        fs::remove_file(&profiles).unwrap();
        fs::write(root.join(format!("claude-folders-{id}")), "oops").unwrap();
        assert!(claude(root, id, false).is_err());
        assert!(!profiles.exists());
    }
}
