//! Managed editors have a private local home and Electron data. The vendor may
//! still use macOS Keychain or other services shared by the signed-in OS user.
use super::{mac_bundle_path, mac_signature_matches, private_dir, validate_mac_bundle, Provider};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

struct Variant {
    name: &'static str,
    identifier: &'static str,
    executables: &'static [&'static str],
}

const GOOGLE: &str = r#"anchor apple generic and certificate leaf[subject.OU] = "EQHXZ8M8AV""#;
const CURSOR: &str = r#"anchor apple generic and (certificate leaf[subject.OU] = "VDXQ22DGB9" or certificate leaf[subject.OU] = "DCNK4UB866")"#;
const GOOGLE_APPS: [Variant; 2] = [
    Variant {
        name: "Antigravity.app",
        identifier: "com.google.antigravity",
        executables: &["Antigravity"],
    },
    Variant {
        name: "Antigravity IDE.app",
        identifier: "com.google.antigravity-ide",
        executables: &["Electron"],
    },
];
// Both the Cursor and Grok Build names use the same signed bundle identifier.
const CURSOR_APPS: [Variant; 2] = [
    Variant {
        name: "Grok Build.app",
        identifier: "com.todesktop.230313mzl4w4u92",
        executables: &["Grok Build", "Cursor", "Electron"],
    },
    Variant {
        name: "Cursor.app",
        identifier: "com.todesktop.230313mzl4w4u92",
        executables: &["Cursor", "Electron"],
    },
];

fn variants(provider: Provider) -> Result<(&'static str, &'static [Variant]), String> {
    match provider {
        Provider::Antigravity => Ok((GOOGLE, &GOOGLE_APPS)),
        Provider::Cursor => Ok((CURSOR, &CURSOR_APPS)),
        _ => Err("Unknown editor.".into()),
    }
}

pub(super) fn verify(bundle: &Path, provider: Provider) -> Result<(), String> {
    let (vendor, apps) = variants(provider)?;
    let app = apps
        .iter()
        .find(|app| bundle.file_name().is_some_and(|name| name == app.name))
        .ok_or("Unexpected editor name.")?;
    let requirement = format!(r#"{vendor} and identifier "{}""#, app.identifier);
    if bundle.canonicalize().ok().as_deref() != Some(bundle)
        || !mac_signature_matches(bundle, &requirement)?
    {
        return Err(format!("Could not verify {} in Applications.", app.name));
    }
    Ok(())
}

pub(super) fn app_info(provider: Provider) -> Result<(PathBuf, String), String> {
    let (_, apps) = variants(provider)?;
    let mut directories = vec![PathBuf::from("/Applications")];
    if let Some(home) = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        directories.push(home.join("Applications"));
    }
    for app in apps {
        for directory in &directories {
            let bundle = directory.join(app.name);
            if !bundle.is_dir() || verify(&bundle, provider).is_err() {
                continue;
            }
            for name in app.executables {
                let path = bundle.join("Contents/MacOS").join(name);
                if path.canonicalize().ok().as_ref() != Some(&path) {
                    continue;
                }
                if let Ok(version) = validate_mac_bundle(&bundle, app.identifier, name) {
                    return Ok((path, version));
                }
            }
        }
    }
    Err(format!(
        "No verified installation of {} was found in Applications.",
        provider.display_name()
    ))
}

fn directory_arg(command: &mut Command, flag: &str, path: &Path) {
    let mut value = OsString::from(flag);
    value.push(path);
    command.arg(value);
}

// mac_spawn reconstitutes the environment from explicit Command deltas.
// env_clear alone would leave every inherited variable in the spawned app.
fn scrub(command: &mut Command, keys: impl IntoIterator<Item = OsString>) {
    for key in keys {
        if !matches!(
            key.to_str(),
            Some(
                "PATH"
                    | "LANG"
                    | "LC_ALL"
                    | "LC_CTYPE"
                    | "SHELL"
                    | "USER"
                    | "LOGNAME"
                    | "TMPDIR"
                    | "__CF_USER_TEXT_ENCODING"
            )
        ) {
            command.env_remove(key);
        }
    }
}

pub(super) fn prepare(
    provider: Provider,
    executable: &Path,
    base: &Path,
    data: &Path,
) -> Result<Command, String> {
    let bundle_name = mac_bundle_path(executable)?
        .file_name()
        .and_then(|s| s.to_str());
    let ide = match (provider, bundle_name) {
        (Provider::Cursor, Some("Grok Build.app" | "Cursor.app"))
        | (Provider::Antigravity, Some("Antigravity IDE.app")) => true,
        (Provider::Antigravity, Some("Antigravity.app")) => false,
        _ => return Err("Unexpected editor path.".into()),
    };
    let home = base.join("home");
    private_dir(&home)?;
    let mut command = Command::new(executable);
    scrub(&mut command, std::env::vars_os().map(|(key, _)| key));
    command.env("HOME", &home);
    for (key, folder) in [
        ("XDG_CONFIG_HOME", ".config"),
        ("XDG_CACHE_HOME", ".cache"),
        ("XDG_DATA_HOME", ".local/share"),
        ("XDG_STATE_HOME", ".local/state"),
    ] {
        let mut dir = home.clone();
        for component in Path::new(folder) {
            dir.push(component);
            private_dir(&dir)?;
        }
        command.env(key, dir);
    }
    directory_arg(&mut command, "--user-data-dir=", data);
    if ide {
        let extensions = base.join("extensions");
        private_dir(&extensions)?;
        directory_arg(&mut command, "--extensions-dir=", &extensions);
        command.arg("--new-window");
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{prepare_native_command, Profile};
    use uuid::Uuid;

    fn profile(provider: Provider) -> Profile {
        Profile {
            id: Uuid::new_v4(),
            name: "Main".into(),
            color: "original".into(),
            provider,
            hidden: false,
            archived: false,
        }
    }

    #[test]
    fn editor_launch_explicitly_removes_inherited_overrides() {
        let mut command = Command::new("editor");
        let keys = [
            "HOME",
            "VSCODE_PORTABLE",
            "CURSOR_CONFIG_DIR",
            "GOOGLE_APPLICATION_CREDENTIALS",
            "XAI_API_KEY",
            "OTHER_TOKEN",
        ];
        scrub(&mut command, keys.into_iter().map(OsString::from));
        for name in keys {
            assert!(command
                .get_envs()
                .any(|(key, value)| key == name && value.is_none()));
        }
    }

    #[test]
    fn editor_plans_use_a_distinct_home_and_only_supported_flags() {
        let temp = tempfile::tempdir().unwrap();
        for (provider, name, binary, ide) in [
            (Provider::Cursor, "Cursor.app", "Cursor", true),
            (Provider::Cursor, "Grok Build.app", "Grok Build", true),
            (
                Provider::Antigravity,
                "Antigravity.app",
                "Antigravity",
                false,
            ),
            (
                Provider::Antigravity,
                "Antigravity IDE.app",
                "Electron",
                true,
            ),
        ] {
            let exe = temp.path().join(name).join("Contents/MacOS").join(binary);
            let mut previous = None;
            for _ in 0..2 {
                let p = profile(provider);
                let cmd = prepare_native_command(temp.path(), &p, &exe).unwrap();
                let base = temp.path().join("native-profiles").join(p.id.to_string());
                let home = base.join("home");
                assert!(home.is_dir());
                assert_ne!(previous.as_ref(), Some(&home));
                let mut args = vec![format!(
                    "--user-data-dir={}",
                    base.join("electron").display()
                )];
                if ide {
                    args.push(format!(
                        "--extensions-dir={}",
                        base.join("extensions").display()
                    ));
                    args.push("--new-window".into());
                }
                assert_eq!(
                    cmd.get_args()
                        .map(|arg| arg.to_string_lossy().into_owned())
                        .collect::<Vec<_>>(),
                    args
                );
                assert_eq!(base.join("extensions").is_dir(), ide);
                assert!(cmd
                    .get_envs()
                    .any(|(k, v)| k == "HOME" && v == Some(home.as_os_str())));
                for (key, value) in cmd.get_envs().filter_map(|(k, v)| v.map(|v| (k, v))) {
                    assert!(matches!(
                        key.to_str(),
                        Some(
                            "HOME"
                                | "XDG_CONFIG_HOME"
                                | "XDG_CACHE_HOME"
                                | "XDG_DATA_HOME"
                                | "XDG_STATE_HOME"
                        )
                    ));
                    assert!(Path::new(value).starts_with(&home));
                }
                previous = Some(home);
            }
        }
    }

    #[test]
    fn an_editor_cannot_reuse_a_linked_home_or_extensions_folder() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        for linked in ["home", "extensions", "electron"] {
            let p = profile(Provider::Cursor);
            let base = temp.path().join("native-profiles").join(p.id.to_string());
            std::fs::create_dir_all(&base).unwrap();
            symlink(target.path(), base.join(linked)).unwrap();
            let exe = temp.path().join("Cursor.app/Contents/MacOS/Cursor");
            assert!(prepare_native_command(temp.path(), &p, &exe).is_err());
            assert_eq!(target.path().read_dir().unwrap().count(), 0);
        }
    }
}
