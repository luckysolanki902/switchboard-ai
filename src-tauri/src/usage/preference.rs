//! Only the opt-in flag is persistent. Missing state never enables activity.
use crate::store;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

const FILE: &str = "activity.json";
const MAX_BYTES: u64 = 128;
const INVALID: &str = "Could not verify the Local activity preference.";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preference {
    enabled: bool,
}

fn regular_file(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return false;
        }
    }
    meta.is_file() && !store::is_link(meta)
}

pub(super) fn read(root: &Path) -> Result<bool, String> {
    let path = root.join(FILE);
    let dir = root.symlink_metadata().map_err(|_| INVALID)?;
    if !dir.is_dir() || store::is_link(&dir) {
        return Err(INVALID.into());
    }
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Ok(meta) if regular_file(&meta) && meta.len() <= MAX_BYTES => {}
        _ => return Err(INVALID.into()),
    }

    let mut opts = fs::OpenOptions::new();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.read(true).open(path).map_err(|_| INVALID)?;
    if !regular_file(&file.metadata().map_err(|_| INVALID)?) {
        return Err(INVALID.into());
    }
    let mut text = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| INVALID)?;
    // Serde can also decode a one-field struct from a sequence. Require an object.
    if text.len() > MAX_BYTES as usize || !text.trim_start().starts_with('{') {
        return Err(INVALID.into());
    }
    let preference: Preference = serde_json::from_str(&text).map_err(|_| INVALID)?;
    Ok(preference.enabled)
}

fn write(root: &Path, enabled: bool) -> Result<bool, String> {
    // Validate the destination under the same store lock as the atomic update.
    read(root)?;
    let bytes = serde_json::to_vec(&Preference { enabled }).map_err(|_| INVALID)?;
    store::atomic_write(&root.join(FILE), &bytes)?;
    Ok(enabled)
}

#[tauri::command]
pub(crate) async fn activity_enabled(app: tauri::AppHandle) -> Result<bool, String> {
    store::store_task(app, read).await
}

#[tauri::command]
pub(crate) async fn set_activity_enabled(
    app: tauri::AppHandle,
    enabled: bool,
) -> Result<bool, String> {
    store::store_task(app, move |root| write(root, enabled)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_off_and_persists_only_the_choice() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        assert!(!read(root).unwrap());
        assert!(!root.join(FILE).exists());
        for enabled in [true, false] {
            assert_eq!(write(root, enabled).unwrap(), enabled);
            assert_eq!(read(root).unwrap(), enabled);
            let text = fs::read_to_string(root.join(FILE)).unwrap();
            assert_eq!(text, format!(r#"{{"enabled":{enabled}}}"#));
        }
    }

    #[test]
    fn malformed_or_oversized_state_fails_closed() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for input in [
            "",
            "{}",
            "[true]",
            r#"{"enabled":1}"#,
            r#"{"enabled":false,"enabled":true}"#,
            r#"{"enabled":true,"legacy":false}"#,
            &format!(r#"{{"enabled":true}}{}"#, " ".repeat(MAX_BYTES as usize)),
        ] {
            fs::write(root.join(FILE), input).unwrap();
            assert!(read(root).is_err());
            assert!(write(root, true).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn linked_preferences_cannot_enable_activity() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let target = root.join("other.json");
        let path = root.join(FILE);
        fs::write(&target, r#"{"enabled":true}"#).unwrap();
        symlink(&target, &path).unwrap();
        assert!(read(root).is_err());
        assert!(write(root, false).is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&target, &path).unwrap();
        assert!(read(root).is_err());
        assert!(write(root, false).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), r#"{"enabled":true}"#);
    }
}
