use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

#[cfg(target_os = "macos")]
mod claude_history;
#[cfg(target_os = "macos")]
mod editor_launch;
#[cfg(target_os = "macos")]
mod legacy;
#[cfg(target_os = "macos")]
mod mac_original;
#[cfg(target_os = "macos")]
mod mac_spawn;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
mod profile_dirs;
mod store;
mod subscriptions;
#[cfg(target_os = "macos")]
mod tray;
mod usage;
use store::{change_profiles, is_link, lock_store, private_dir, read, root, store_task, validate};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Profile {
    id: Uuid,
    name: String,
    provider: Provider,
    color: String,
    hidden: bool,
    #[serde(default)]
    archived: bool,
}
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Provider {
    Claude,
    Codex,
    Antigravity,
    Cursor,
}
impl Provider {
    const ALL: [Self; 4] = [Self::Codex, Self::Claude, Self::Antigravity, Self::Cursor];

    fn is_editor(self) -> bool {
        matches!(self, Self::Antigravity | Self::Cursor)
    }

    #[cfg(target_os = "macos")]
    fn key(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Antigravity => "antigravity",
            Self::Cursor => "cursor",
        }
    }

    #[cfg(target_os = "macos")]
    fn display_name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude",
            Self::Antigravity => "Antigravity",
            Self::Cursor => "Grok Build",
        }
    }
}

#[cfg(not(target_os = "macos"))]
const EDITOR_UNAVAILABLE: &str = "Managed editor profiles are currently available on macOS only.";

#[tauri::command]
async fn list_profiles(app: tauri::AppHandle) -> Result<Vec<Profile>, String> {
    store::load_profiles(app).await
}

#[tauri::command]
async fn save_profile(
    app: tauri::AppHandle,
    id: Option<Uuid>,
    name: String,
    provider: Provider,
    color: String,
) -> Result<Vec<Profile>, String> {
    validate(&name, &color)?;
    #[cfg(not(target_os = "macos"))]
    if id.is_none() && provider.is_editor() {
        return Err(EDITOR_UNAVAILABLE.into());
    }
    change_profiles(app, move |profiles| {
        let name = name.trim().to_owned();
        if let Some(id) = id {
            let profile = profiles
                .iter_mut()
                .find(|p| p.id == id && !p.archived)
                .ok_or("Profile was removed or does not exist")?;
            profile.name = name;
            profile.color = color;
        } else {
            profiles.push(Profile {
                id: Uuid::new_v4(),
                name,
                provider,
                color,
                hidden: false,
                archived: false,
            });
        }
        Ok(())
    })
    .await
}

#[tauri::command]
async fn set_hidden(app: tauri::AppHandle, id: Uuid, hidden: bool) -> Result<Vec<Profile>, String> {
    change_profiles(app, move |profiles| {
        profiles
            .iter_mut()
            .find(|p| p.id == id && !p.archived)
            .ok_or("Profile was removed or does not exist")?
            .hidden = hidden;
        Ok(())
    })
    .await
}

#[tauri::command]
async fn remove_profile(app: tauri::AppHandle, id: Uuid) -> Result<Vec<Profile>, String> {
    set_archived(app, id, true).await
}

#[tauri::command]
async fn restore_profile(app: tauri::AppHandle, id: Uuid) -> Result<Vec<Profile>, String> {
    set_archived(app, id, false).await
}

async fn set_archived(
    app: tauri::AppHandle,
    id: Uuid,
    archived: bool,
) -> Result<Vec<Profile>, String> {
    change_profiles(app, move |profiles| {
        profiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("Profile does not exist")?
            .archived = archived;
        Ok(())
    })
    .await
}
#[cfg(target_os = "macos")]
fn validate_mac_bundle(
    bundle: &Path,
    expected_id: &str,
    expected_executable: &str,
) -> Result<String, String> {
    let value = plist::Value::from_file(bundle.join("Contents/Info.plist"))
        .map_err(|_| format!("Could not read app information at {}.", bundle.display()))?;
    let info = value.as_dictionary().ok_or("Invalid app information")?;
    let get = |key: &str| info.get(key).and_then(|v| v.as_string());
    if get("CFBundleIdentifier") != Some(expected_id)
        || get("CFBundleExecutable") != Some(expected_executable)
    {
        return Err(format!(
            "Unexpected app identity at {}. The profile was not launched.",
            bundle.display()
        ));
    }
    if !bundle
        .join("Contents/MacOS")
        .join(expected_executable)
        .is_file()
    {
        return Err("The app executable is missing.".into());
    }
    let version = get("CFBundleShortVersionString")
        .filter(|v| !v.is_empty())
        .ok_or("The app version is missing.")?;
    let build = get("CFBundleVersion")
        .filter(|v| !v.is_empty())
        .ok_or("The app build number is missing.")?;
    Ok(if version == build {
        version.to_owned()
    } else {
        format!("{version} ({build})")
    })
}
#[cfg(target_os = "macos")]
fn mac_app_info(provider: Provider) -> Result<(PathBuf, String), String> {
    let (name, id, executable) = match provider {
        Provider::Claude => ("Claude.app", "com.anthropic.claudefordesktop", "Claude"),
        Provider::Codex => ("ChatGPT.app", "com.openai.codex", "ChatGPT"),
        Provider::Antigravity | Provider::Cursor => return editor_launch::app_info(provider),
    };
    let mut candidates = vec![Path::new("/Applications").join(name)];
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join("Applications").join(name));
    }
    let mut last_error = None;
    for bundle in candidates {
        if !bundle.exists() {
            continue;
        }
        match validate_mac_bundle(&bundle, id, executable) {
            Ok(version) => return Ok((bundle.join("Contents/MacOS").join(executable), version)),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        format!("{name} was not found in the system or user Applications folder.")
    }))
}
#[tauri::command]
async fn launch_profile(app: tauri::AppHandle, id: Uuid) -> Result<(), String> {
    store_task(app, move |root| launch_managed(root, id, start_native_app)).await
}

#[cfg(target_os = "macos")]
#[tauri::command]
async fn launch_existing_app(app: tauri::AppHandle, provider: Provider) -> Result<(), String> {
    use tauri::Manager;
    let bundle = tauri::async_runtime::spawn_blocking(move || {
        let executable = verified_mac_app(provider)?;
        let bundle = mac_bundle_path(&executable)?
            .canonicalize()
            .map_err(|error| format!("Could not locate the installed app: {error}"))?;
        Ok::<_, String>(bundle)
    })
    .await
    .map_err(|error| format!("Could not open the installed app: {error}"))??;
    app.state::<mac_original::OriginalApps>()
        .for_provider(provider)
        .open(&bundle, root(&app).ok().as_deref(), provider)
        .await
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
async fn launch_existing_app(_app: tauri::AppHandle, provider: Provider) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || open_existing_app(provider))
        .await
        .map_err(|error| format!("Could not open the installed app: {error}"))?
}

#[tauri::command]
async fn app_labels(app: tauri::AppHandle) -> Result<store::AppLabels, String> {
    store_task(app, store::read_app_labels).await
}

#[tauri::command]
async fn save_app_label(
    app: tauri::AppHandle,
    provider: Provider,
    name: String,
    color: String,
) -> Result<store::AppLabels, String> {
    validate(&name, &color)?;
    let handle = app.clone();
    let result = store_task(app, move |root| {
        let mut labels = store::read_app_labels(root)?;
        labels.insert(
            provider,
            store::AppLabel {
                name: name.trim().to_owned(),
                color,
            },
        );
        store::write_app_labels(root, &labels)?;
        Ok(labels)
    })
    .await;
    #[cfg(target_os = "macos")]
    if result.is_ok() {
        tray::refresh(&handle);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = handle;
    result
}

#[derive(Serialize)]
struct ProviderAvailability {
    provider: Provider,
    status: &'static str,
    #[cfg(target_os = "macos")]
    original_icon: Option<String>,
}

#[tauri::command]
async fn installed_apps() -> Result<Vec<ProviderAvailability>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        Provider::ALL
            .into_iter()
            .map(|provider| {
                #[cfg(target_os = "macos")]
                let executable = detect_native_app(provider).ok();
                ProviderAvailability {
                    provider,
                    #[cfg(not(target_os = "macos"))]
                    status: provider_availability(provider),
                    #[cfg(target_os = "macos")]
                    status: if executable.is_some() {
                        "detected"
                    } else {
                        "unavailable"
                    },
                    #[cfg(target_os = "macos")]
                    original_icon: executable
                        .as_deref()
                        .and_then(|path| original_icon(provider, path, 64))
                        .and_then(icon_as_png),
                }
            })
            .collect()
    })
    .await
    .map_err(|e| format!("Could not check installed apps: {e}"))
}

#[cfg(target_os = "windows")]
fn provider_availability(provider: Provider) -> &'static str {
    match windows_package(provider) {
        Ok(location)
            if matches!(provider, Provider::Codex)
                && windows_codex_executable(&location).is_file() =>
        {
            "detected"
        }
        Ok(_) => "installed_unsupported",
        Err(_) => "unavailable",
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn provider_availability(provider: Provider) -> &'static str {
    if detect_native_app(provider).is_ok() {
        "detected"
    } else {
        "unavailable"
    }
}

fn launch_managed(
    root: &Path,
    id: Uuid,
    start: impl FnOnce(&Path, &Profile) -> Result<(), String>,
) -> Result<(), String> {
    let profile = read(root)?
        .into_iter()
        .find(|p| p.id == id && !p.archived)
        .ok_or("Profile was removed or does not exist")?;
    start(root, &profile)
}

#[cfg(target_os = "macos")]
fn verify_mac_signature(bundle: &Path, provider: Provider) -> Result<(), String> {
    let requirement = match provider {
        Provider::Claude => {
            r#"anchor apple generic and certificate leaf[subject.OU] = "Q6L2SF6YDW" and identifier "com.anthropic.claudefordesktop""#
        }
        Provider::Codex => {
            r#"anchor apple generic and certificate leaf[subject.OU] = "2DC432GLL2" and identifier "com.openai.codex""#
        }
        Provider::Antigravity | Provider::Cursor => return editor_launch::verify(bundle, provider),
    };
    if !mac_signature_matches(bundle, requirement)? {
        return Err("The app signature does not match the expected vendor. Reinstall or update from the official source, then try again.".into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn mac_signature_matches(path: &Path, requirement: &str) -> Result<bool, String> {
    Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "-R"])
        // The leading equals sign tells codesign to read a rule instead of a filename.
        .arg(format!("={requirement}"))
        .arg(path)
        .output()
        .map(|output| output.status.success())
        .map_err(|error| format!("Could not check the app signature: {error}"))
}
#[cfg(target_os = "macos")]
fn detect_native_app(provider: Provider) -> Result<PathBuf, String> {
    mac_app_info(provider).map(|(executable, _)| executable)
}

#[cfg(target_os = "macos")]
fn verified_mac_app(provider: Provider) -> Result<PathBuf, String> {
    let executable = detect_native_app(provider)?;
    // Editor discovery verifies each candidate before choosing between app variants.
    if !provider.is_editor() {
        let bundle = mac_bundle_path(&executable)?
            .canonicalize()
            .map_err(|error| format!("Could not locate the installed app: {error}"))?;
        verify_mac_signature(&bundle, provider)?;
    }
    Ok(executable)
}

#[cfg(target_os = "macos")]
fn mac_bundle_path(executable: &Path) -> Result<&Path, String> {
    executable
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or_else(|| "Invalid app path".into())
}

#[cfg(target_os = "macos")]
fn existing_mac_command(bundle: &Path) -> Command {
    let mut command = desktop_command(Path::new("/usr/bin/open"));
    // Request default vendor startup explicitly so Launch Services does not pick an already
    // running profile with the same bundle ID. The vendor owns activation and singleton behavior.
    command.args(["-n", "-a"]).arg(bundle);
    command
}

#[cfg(target_os = "macos")]
fn open_mac_bundle_legacy(bundle: &Path) -> Result<(), String> {
    let result = existing_mac_command(bundle)
        .output()
        .map_err(|error| format!("Could not open the installed app: {error}"))?;
    if result.status.success() {
        Ok(())
    } else {
        Err("macOS could not open the installed app. Try opening it from Applications.".into())
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn start_native_app(root: &Path, profile: &Profile) -> Result<(), String> {
    #[cfg(not(target_os = "macos"))]
    let executable = detect_native_app(profile.provider)?;
    #[cfg(target_os = "macos")]
    let executable = verified_mac_app(profile.provider)?;
    let command = prepare_native_command(root, profile, &executable)?;
    spawn_native(command)
}

#[cfg(target_os = "macos")]
fn spawn_native(command: Command) -> Result<(), String> {
    // A plain child would leave this manager answering for the app's privacy requests, and macOS
    // ends an app that asks for the microphone on behalf of a manager that does not declare it.
    let child = mac_spawn::spawn(&command)
        .map_err(|error| format!("Could not start the desktop app: {error}"))?;
    // Reap the app when it exits without terminating it on manager exit.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn spawn_native(mut command: Command) -> Result<(), String> {
    // Reap exited children without holding the store lock or terminating them on manager exit.
    command.stdin(std::process::Stdio::null());
    command.stdout(std::process::Stdio::null());
    command.stderr(std::process::Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start the desktop app: {error}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn ensure_codex_config<F>(path: &Path, initialize: F) -> Result<(), String>
where
    F: FnOnce(&mut fs::File) -> std::io::Result<()>,
{
    let check_file = |metadata: fs::Metadata| {
        if metadata.is_file() && !is_link(&metadata) {
            Ok(())
        } else {
            Err(format!(
                "Use a local file for Codex profile configuration: {}",
                path.display()
            ))
        }
    };
    match fs::symlink_metadata(path) {
        Ok(metadata) => return check_file(metadata),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    match atomicwrites::AtomicFile::new(path, atomicwrites::DisallowOverwrite).write(initialize) {
        Ok(()) => Ok(()),
        Err(atomicwrites::Error::Internal(error))
            if error.kind() == std::io::ErrorKind::AlreadyExists =>
        {
            check_file(fs::symlink_metadata(path).map_err(|error| error.to_string())?)
        }
        Err(error) => Err(format!(
            "Could not prepare Codex profile configuration: {error}"
        )),
    }
}
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
const DESKTOP_SESSION_CREDENTIALS: [&str; 4] = [
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
];

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn desktop_command(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    for (key, _) in std::env::vars_os() {
        if key.to_str().is_some_and(is_desktop_session_variable) {
            command.env_remove(key);
        }
    }
    for key in DESKTOP_SESSION_CREDENTIALS {
        command.env_remove(key);
    }
    command
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn is_desktop_session_variable(key: &str) -> bool {
    // Treat Windows names case-insensitively. Clear session-scoped configuration before setting
    // the selected profile's own paths.
    let key = key.to_ascii_uppercase();
    DESKTOP_SESSION_CREDENTIALS.contains(&key.as_str())
        || [
            "CODEX_",
            "CLAUDE_",
            "CLAUDECODE",
            "BROWSER_USE_",
            "NODE_REPL_",
            "SKY_",
            "GROK_",
            "XAI_",
            "CURSOR_",
            "ANTIGRAVITY_",
            "GEMINI_",
            "GOOGLE_API_KEY",
            "GOOGLE_APPLICATION_CREDENTIALS",
            "VSCODE_",
            "ELECTRON_",
        ]
        .iter()
        .any(|prefix| key.starts_with(prefix))
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn profile_command(executable: &Path, data: &Path) -> Command {
    let mut command = desktop_command(executable);
    let mut user_data_arg = std::ffi::OsString::from("--user-data-dir=");
    user_data_arg.push(data.as_os_str());
    command.arg(user_data_arg);
    command
}

// Keep using the folders of a profile from an earlier release, including its own
// vendor configuration. Without an account home, the vendor default applies.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn linked_native_command(
    provider: Provider,
    executable: &Path,
    linked: &store::LinkedProfile,
) -> Result<Command, String> {
    let mut command = profile_command(executable, &linked.desktop);
    let home_variable = match provider {
        Provider::Codex => {
            command.env("CODEX_ELECTRON_USER_DATA_PATH", &linked.desktop);
            "CODEX_HOME"
        }
        Provider::Claude => "CLAUDE_CONFIG_DIR",
        Provider::Antigravity | Provider::Cursor => return Err("Unsupported editor launch.".into()),
    };
    if let Some(home) = &linked.account_home {
        command.env(home_variable, home);
    }
    Ok(command)
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn prepare_native_command(
    root: &Path,
    profile: &Profile,
    executable: &Path,
) -> Result<Command, String> {
    #[cfg(not(target_os = "macos"))]
    if profile.provider.is_editor() {
        return Err(EDITOR_UNAVAILABLE.into());
    }
    if !profile.provider.is_editor() {
        if let Some(linked) = store::linked_profile(root, profile.id)? {
            return linked_native_command(profile.provider, executable, &linked);
        }
    }
    if profile.provider == Provider::Claude {
        let (data, config) = profile_dirs::claude(root, profile.id, true)?;
        let mut command = profile_command(executable, &data);
        command.env("CLAUDE_CONFIG_DIR", config);
        return Ok(command);
    }
    let profiles_dir = root.join("native-profiles");
    private_dir(&profiles_dir)?;
    let base = profiles_dir.join(profile.id.to_string());
    private_dir(&base)?;
    let data = base.join("electron");
    private_dir(&data)?;
    #[cfg(target_os = "macos")]
    if profile.provider.is_editor() {
        return editor_launch::prepare(profile.provider, executable, &base, &data);
    }
    let mut command = profile_command(executable, &data);
    match profile.provider {
        Provider::Codex => {
            let home = base.join("codex-home");
            private_dir(&home)?;
            let config = home.join("config.toml");
            ensure_codex_config(&config, |file| {
                std::io::Write::write_all(file, b"cli_auth_credentials_store = \"file\"\n")
            })?;
            command
                .env("CODEX_HOME", home)
                .env("CODEX_ELECTRON_USER_DATA_PATH", &data);
        }
        _ => return Err("Unsupported profile launch.".into()),
    }
    Ok(command)
}
#[cfg(target_os = "linux")]
fn linux_executable(provider: Provider) -> Result<&'static Path, String> {
    Ok(Path::new(match provider {
        Provider::Claude => "/usr/bin/claude-desktop",
        Provider::Codex => "/usr/bin/chatgpt",
        Provider::Antigravity | Provider::Cursor => return Err(EDITOR_UNAVAILABLE.into()),
    }))
}
#[cfg(target_os = "linux")]
fn detect_native_app(provider: Provider) -> Result<PathBuf, String> {
    let path = linux_executable(provider)?;
    if !path.is_file() {
        return Err(format!(
            "App not found at {}. Install the desktop package first.",
            path.display()
        ));
    }
    Ok(path.to_path_buf())
}

#[cfg(target_os = "linux")]
fn open_existing_app(provider: Provider) -> Result<(), String> {
    spawn_native(desktop_command(&detect_native_app(provider)?))
}

#[cfg(target_os = "windows")]
fn windows_package_identity(provider: Provider) -> Result<(&'static str, &'static str), String> {
    Ok(match provider {
        Provider::Claude => ("Claude", "Claude_pzs8sxrjxfjjc"),
        Provider::Codex => ("OpenAI.Codex", "OpenAI.Codex_2p2nqsd0c76g0"),
        Provider::Antigravity | Provider::Cursor => return Err(EDITOR_UNAVAILABLE.into()),
    })
}

#[cfg(target_os = "windows")]
fn windows_package(provider: Provider) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    let (name, family) = windows_package_identity(provider)?;
    // These constants are not user input. Resolve the current registered package on every launch,
    // since MSIX updates replace versioned installation directories.
    let script = format!("[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); $p = Get-AppxPackage -Name '{}' | Where-Object {{ $_.PackageFamilyName -eq '{}' }} | Sort-Object Version -Descending | Select-Object -First 1; if ($p) {{ [Console]::Write($p.InstallLocation) }}", name, family);
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| format!("Could not query installed app: {e}"))?;
    if !output.status.success() {
        return Err("Could not query installed Windows package.".into());
    }
    let location =
        String::from_utf8(output.stdout).map_err(|_| "Package path was not valid UTF-8")?;
    let location = location.trim();
    if location.is_empty() {
        return Err(format!(
            "The official {name} package was not found for this Windows user."
        ));
    }
    let location = Path::new(location);
    if !location.is_absolute() {
        return Err("The registered package location is invalid.".into());
    }
    Ok(location.to_path_buf())
}

#[cfg(target_os = "windows")]
fn windows_codex_executable(location: &Path) -> PathBuf {
    location.join("app").join("ChatGPT.exe")
}

#[cfg(target_os = "windows")]
fn detect_native_app(provider: Provider) -> Result<PathBuf, String> {
    if matches!(provider, Provider::Claude) {
        return Err("Additional Claude profiles are unavailable on Windows.".into());
    }
    let location = windows_package(provider)?;
    let path = windows_codex_executable(&location);
    if !path.is_file() {
        return Err(format!(
            "The registered package executable is missing or inaccessible: {}",
            path.display()
        ));
    }
    Ok(path)
}

#[cfg(target_os = "windows")]
fn open_existing_app(provider: Provider) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    windows_package(provider)?;
    let (_, family) = windows_package_identity(provider)?;
    let script = r#"
        $ErrorActionPreference = 'Stop'
        $ids = @(Get-StartApps | Where-Object { $_.AppID.StartsWith($env:SB_PACKAGE_FAMILY + '!') })
        if ($ids.Count -ne 1) { throw 'Expected one Start menu application for the installed package.' }
        Start-Process -FilePath ('shell:AppsFolder\' + $ids[0].AppID)
    "#;
    let output = desktop_command(Path::new("powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("SB_PACKAGE_FAMILY", family)
        .creation_flags(0x08000000)
        .output()
        .map_err(|error| format!("Could not open the installed app: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err("Windows could not open the installed app. Try opening it from Start.".into())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn detect_native_app(_provider: Provider) -> Result<PathBuf, String> {
    Err("Native profile launches are unavailable on this platform.".into())
}
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn start_native_app(_root: &Path, _profile: &Profile) -> Result<(), String> {
    Err("Native profile launches are unavailable on this platform.".into())
}
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn open_existing_app(_provider: Provider) -> Result<(), String> {
    Err("Opening installed apps is unavailable on this platform.".into())
}
// These launchers are generated only after an explicit user action and register no URL schemes.
#[cfg(target_os = "macos")]
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
#[cfg(target_os = "macos")]
fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn profile_color(profile: &Profile) -> &str {
    if profile.color != "original" {
        return &profile.color;
    }
    match profile.provider {
        Provider::Claude => "#bc684e",
        Provider::Codex => "#168b80",
        Provider::Cursor => "#424650",
        Provider::Antigravity => "#4285f4",
    }
}

#[cfg(target_os = "macos")]
fn original_icon(provider: Provider, executable: &Path, size: usize) -> Option<icns::Image> {
    // The editor artwork is bundled so it matches the picker on every version.
    if provider.is_editor() {
        return None;
    }
    let contents = executable.parent()?.parent()?;
    mac_icon(contents, size)
}

#[cfg(target_os = "macos")]
fn mac_icon(contents: &Path, size: usize) -> Option<icns::Image> {
    let info = plist::Value::from_file(contents.join("Info.plist")).ok()?;
    let name = info.as_dictionary()?.get("CFBundleIconFile")?.as_string()?;
    let filename = Path::new(name);
    if filename.file_name()?.to_str()? != name {
        return None;
    }
    let path = contents
        .join("Resources")
        .join(filename.with_extension("icns"));
    let family = icns::IconFamily::read(fs::File::open(path).ok()?).ok()?;
    let mut types = family.available_icons();
    types.sort_by_key(|kind| (kind.pixel_width().abs_diff(size as u32), kind.pixel_width()));
    types
        .into_iter()
        .find_map(|kind| family.get_icon_with_type(kind).ok())
}

#[cfg(target_os = "macos")]
fn icon_as_png(icon: icns::Image) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut bytes = Vec::new();
    icon.write_png(&mut bytes).ok()?;
    Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

#[cfg(target_os = "macos")]
fn original_icon_rgba(provider: Provider, executable: &Path, size: usize) -> Option<Vec<u8>> {
    let icon = original_icon(provider, executable, size)?;
    let icon = icon.convert_to(icns::PixelFormat::RGBA);
    let width = icon.width() as usize;
    let height = icon.height() as usize;
    let pixels = icon.data();
    let mut result = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let index = (y * height / size * width + x * width / size) * 4;
            result.extend_from_slice(&pixels[index..index + 4]);
        }
    }
    Some(result)
}

#[cfg(any(target_os = "macos", target_os = "windows", test))]
fn profile_icon_rgba(profile: &Profile, size: usize) -> Vec<u8> {
    #[cfg(target_os = "macos")]
    if profile.color == "original" && !profile.provider.is_editor() {
        if let Some(icon) = detect_native_app(profile.provider)
            .ok()
            .and_then(|path| original_icon_rgba(profile.provider, &path, size))
        {
            return icon;
        }
    }
    render_icon_rgba(profile, size, None)
}

#[cfg(any(target_os = "macos", target_os = "windows", test))]
fn render_icon_rgba(profile: &Profile, size: usize, theme: Option<tauri::Theme>) -> Vec<u8> {
    if profile.color == "original" && profile.provider.is_editor() {
        // Preserve vendor colors for the uncustomized app. Finder icons are static.
        let artwork = match (profile.provider, theme) {
            (Provider::Antigravity, _) => include_bytes!("../../src/assets/antigravity-rgba.bin"),
            (_, Some(tauri::Theme::Dark)) => {
                include_bytes!("../../src/assets/cursor-dark-rgba.bin")
            }
            (_, Some(tauri::Theme::Light)) => {
                include_bytes!("../../src/assets/cursor-light-rgba.bin")
            }
            _ => include_bytes!("../../src/assets/cursor-rgba.bin"),
        };
        return original_editor_rgba(artwork, size);
    }
    let color = profile_color(profile);
    let rgb = [1, 3, 5].map(|i| u8::from_str_radix(&color[i..i + 2], 16).unwrap_or(128));
    let mask: &[u8; 128 * 128] = match profile.provider {
        Provider::Claude => include_bytes!("../../src/assets/claude-mask.bin"),
        Provider::Codex => include_bytes!("../../src/assets/openai-mask.bin"),
        Provider::Antigravity => include_bytes!("../../src/assets/antigravity-mask.bin"),
        Provider::Cursor => include_bytes!("../../src/assets/cursor-mask.bin"),
    };
    let luma = 299 * rgb[0] as u32 + 587 * rgb[1] as u32 + 114 * rgb[2] as u32;
    let mark = if luma >= 164_000 { 32 } else { 255 };
    let mut pixels = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let mut channels = [0u32; 3];
            let scale = 128 / size;
            for sy in 0..scale {
                for sx in 0..scale {
                    let i = (y * scale + sy) * 128 + x * scale + sx;
                    let a = u32::from(mask[i]);
                    for channel in 0..3 {
                        channels[channel] += mark * a + u32::from(rgb[channel]) * (255 - a);
                    }
                }
            }
            let radius = size as f64 * 0.20;
            let cx = (x as f64 + 0.5).clamp(radius, size as f64 - radius);
            let cy = (y as f64 + 0.5).clamp(radius, size as f64 - radius);
            let distance = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
            let corner_alpha = ((radius + 0.5 - distance).clamp(0.0, 1.0) * 255.0) as u8;
            let divisor = (scale * scale) as u32 * 255;
            pixels.extend(channels.map(|v| ((v + divisor / 2) / divisor) as u8));
            pixels.push(corner_alpha);
        }
    }
    pixels
}

#[cfg(any(target_os = "macos", target_os = "windows", test))]
fn original_editor_rgba(mark: &[u8; 128 * 128 * 4], size: usize) -> Vec<u8> {
    let scale = 128 / size;
    let samples = (scale * scale) as u32;
    let mut pixels = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            // Average premultiplied samples, then return straight RGBA for native icons.
            let mut channels = [0u32; 3];
            let mut alpha = 0u32;
            for sy in y * scale..(y + 1) * scale {
                for sx in x * scale..(x + 1) * scale {
                    let i = (sy * 128 + sx) * 4;
                    let rgb = &mark[i..i + 3];
                    let a = u32::from(mark[i + 3]);
                    alpha += a;
                    for c in 0..3 {
                        channels[c] += u32::from(rgb[c]) * a;
                    }
                }
            }
            pixels.extend(channels.map(|v| ((v + alpha / 2) / alpha.max(1)) as u8));
            pixels.push(((alpha + samples / 2) / samples) as u8);
        }
    }
    pixels
}

#[cfg(target_os = "macos")]
fn create_launcher(root: &Path, profile: &Profile, executable: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let label: String = profile
        .name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
        .take(48)
        .collect();
    let label = if label.trim().is_empty() {
        "Profile"
    } else {
        label.trim()
    };
    let path = root
        .join("Launchers")
        .join(format!("{} - {}.app", label, profile.id));
    let contents = path.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&macos)
        .and_then(|_| fs::create_dir_all(&resources))
        .map_err(|e| e.to_string())?;
    let exe = executable
        .to_str()
        .ok_or("Switchboard path is not valid UTF-8")?;
    let script = format!(
        "#!/bin/sh\n{} --launch-profile {} || /usr/bin/osascript -e 'display alert \"Could not open profile\" message \"Check that the profile is visible in Switchboard AI and its desktop app is installed.\"'\n",
        shell_quote(exe),
        profile.id
    );
    let script_path = macos.join("launch");
    fs::write(&script_path, script).map_err(|e| e.to_string())?;
    fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755))
        .map_err(|e| e.to_string())?;
    let display = xml_escape(&profile.name);
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>ai.switchboard.launcher.{}</string><key>CFBundleName</key><string>{}</string><key>CFBundleDisplayName</key><string>{}</string><key>CFBundleExecutable</key><string>launch</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleIconFile</key><string>Profile.icns</string><key>CFBundleVersion</key><string>1</string><key>LSUIElement</key><true/></dict></plist>"#,
        profile.id, display, display
    );
    fs::write(contents.join("Info.plist"), plist).map_err(|e| e.to_string())?;
    let pixels = profile_icon_rgba(profile, 128);
    let image = icns::Image::from_data(icns::PixelFormat::RGBA, 128, 128, pixels)
        .map_err(|e| e.to_string())?;
    let mut family = icns::IconFamily::new();
    family.add_icon(&image).map_err(|e| e.to_string())?;
    family
        .write(fs::File::create(resources.join("Profile.icns")).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    Ok(path)
}
#[cfg(target_os = "linux")]
fn desktop_exec_arg(value: &str) -> String {
    let mut result = String::from("\"");
    for c in value.chars() {
        match c {
            '%' => result.push_str("%%"),
            '\\' => result.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                result.push_str(r"\\");
                result.push(c);
            }
            _ => result.push(c),
        }
    }
    result.push('"');
    result
}
#[cfg(target_os = "linux")]
fn create_linux_launcher(
    root: &Path,
    profile: &Profile,
    executable: &Path,
) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    validate(&profile.name, &profile.color)?;
    let directory = root.join("Launchers");
    private_dir(&directory)?;
    let path = directory.join(format!("switchboard-{}.desktop", profile.id));
    let icon_path = directory.join(format!("switchboard-{}.svg", profile.id));
    let mark = match profile.provider {
        Provider::Claude => include_str!("../../src/assets/claude-normalized.svg"),
        Provider::Codex => include_str!("../../src/assets/openai-normalized.svg"),
        Provider::Cursor | Provider::Antigravity => return Err(EDITOR_UNAVAILABLE.into()),
    };
    let viewbox = mark
        .split("viewBox=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .ok_or("Invalid logo")?;
    let inner = mark
        .split_once("<svg")
        .and_then(|(_, svg)| svg.split_once('>'))
        .and_then(|(_, s)| s.rsplit_once("</svg>"))
        .map(|(s, _)| s)
        .ok_or("Invalid logo")?;
    let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"128\" height=\"128\"><rect width=\"128\" height=\"128\" rx=\"25\" fill=\"{}\"/><svg x=\"24\" y=\"24\" width=\"80\" height=\"80\" viewBox=\"{}\" fill=\"white\">{}</svg></svg>", profile_color(profile), viewbox, inner);
    fs::write(&icon_path, svg).map_err(|e| e.to_string())?;
    let exe = executable
        .to_str()
        .ok_or("Switchboard path is not valid UTF-8")?;
    let raw_icon = icon_path.to_str().ok_or("Icon path is not valid UTF-8")?;
    if exe.chars().any(char::is_control) || raw_icon.chars().any(char::is_control) {
        return Err(
            "Cannot create a desktop shortcut for a path containing control characters.".into(),
        );
    }
    let icon = raw_icon.replace('\\', "\\\\");
    let name = profile.name.replace('\\', "\\\\");
    let desktop = format!("[Desktop Entry]\nType=Application\nName={}\nExec={} --launch-profile {}\nIcon={}\nTerminal=false\n", name, desktop_exec_arg(exe), profile.id, icon);
    fs::write(&path, desktop).map_err(|e| e.to_string())?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    Ok(path)
}
#[cfg(target_os = "windows")]
fn create_windows_launcher(
    root: &Path,
    profile: &Profile,
    executable: &Path,
) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    validate(&profile.name, &profile.color)?;
    let directory = root.join("Launchers");
    private_dir(&directory)?;
    let label: String = profile
        .name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
        .take(48)
        .collect();
    let label = if label.trim().is_empty() {
        "Profile"
    } else {
        label.trim()
    };
    let shortcut = directory.join(format!("{} - {}.lnk", label, profile.id));
    let icon = directory.join(format!("switchboard-{}.ico", profile.id));
    let pixels = profile_icon_rgba(profile, 64);
    let image = ico::IconImage::from_rgba_data(64, 64, pixels);
    let mut icons = ico::IconDir::new(ico::ResourceType::Icon);
    icons.add_entry(ico::IconDirEntry::encode(&image).map_err(|e| e.to_string())?);
    icons
        .write(fs::File::create(&icon).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    // All variable values are passed as environment values, never interpolated into PowerShell code.
    let script = "$s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:SB_SHORTCUT); $s.TargetPath = $env:SB_TARGET; $s.Arguments = $env:SB_ARGS; $s.IconLocation = $env:SB_ICON; $s.Save()";
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("SB_SHORTCUT", &shortcut)
        .env("SB_TARGET", executable)
        .env("SB_ARGS", format!("--launch-profile {}", profile.id))
        .env("SB_ICON", &icon)
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| format!("Could not create shortcut: {e}"))?;
    if !output.status.success() || !shortcut.is_file() {
        return Err("Windows could not create the shortcut.".into());
    }
    Ok(shortcut)
}
fn manager_executable() -> Result<PathBuf, String> {
    #[cfg(target_os = "linux")]
    if let Some(image) = std::env::var_os("APPIMAGE") {
        let path = PathBuf::from(image);
        if path.is_absolute() && path.is_file() {
            return Ok(path);
        }
    }
    std::env::current_exe().map_err(|e| e.to_string())
}
#[tauri::command]
async fn make_launcher(app: tauri::AppHandle, id: Uuid) -> Result<String, String> {
    store_task(app, move |root| make_launcher_for_profile(root, id)).await
}

fn make_launcher_for_profile(root: &Path, id: Uuid) -> Result<String, String> {
    let profile = read(root)?
        .into_iter()
        .find(|p| p.id == id && !p.archived)
        .ok_or("Profile not found")?;
    #[cfg(not(target_os = "macos"))]
    if profile.provider.is_editor() {
        return Err(EDITOR_UNAVAILABLE.into());
    }
    #[cfg(target_os = "macos")]
    {
        let path = create_launcher(root, &profile, &manager_executable()?)?;
        Command::new("/usr/bin/open")
            .arg("-R")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(path.display().to_string())
    }
    #[cfg(target_os = "linux")]
    {
        let path = create_linux_launcher(root, &profile, &manager_executable()?)?;
        Command::new("xdg-open")
            .arg(path.parent().ok_or("Missing launcher folder")?)
            .spawn()
            .map_err(|e| format!("Launcher created, but could not open its folder: {e}"))?;
        Ok(path.display().to_string())
    }
    #[cfg(target_os = "windows")]
    {
        if matches!(profile.provider, Provider::Claude) {
            return Err("Claude Desktop on Windows is disabled because reported releases can ignore the requested profile directory.".into());
        }
        let path = create_windows_launcher(root, &profile, &manager_executable()?)?;
        Command::new("explorer.exe")
            .arg(format!("/select,{}", path.display()))
            .spawn()
            .map_err(|e| format!("Shortcut created, but could not open Explorer: {e}"))?;
        Ok(path.display().to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = profile;
        Err("Standalone launchers are not available on this platform yet.".into())
    }
}
fn launch_from_cli(app: &tauri::AppHandle, id: Uuid) -> Result<(), String> {
    let root = root(app)?;
    let _file_lock = lock_store(&root)?;
    launch_managed(&root, id, start_native_app)
}
#[cfg(target_os = "macos")]
use tray::{login_enabled, set_login_enabled};

#[cfg(not(target_os = "macos"))]
#[tauri::command]
fn login_enabled() -> Option<bool> {
    None
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
fn set_login_enabled(_enabled: bool) -> Result<bool, String> {
    Err("Open at Login is currently available on macOS.".into())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let context = tauri::generate_context!();
    #[cfg(target_os = "macos")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--claude-status-line")) {
        usage::reporting::status_line(&context.config().identifier);
        return;
    }
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder
        .activate_ignoring_other_apps(false)
        .manage(mac_original::OriginalApps::default())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--menu-bar"]),
        ));
    let app = builder
        .setup(|app| {
            let mut args = std::env::args().skip(1);
            let mode = args.next();
            if mode.as_deref() == Some("--launch-profile") {
                let result = args
                    .next()
                    .ok_or_else(|| "Missing profile ID".to_string())
                    .and_then(|id| Uuid::parse_str(&id).map_err(|e| e.to_string()))
                    .and_then(|id| launch_from_cli(app.handle(), id));
                if let Err(error) = result {
                    eprintln!("Switchboard launcher: {error}");
                    std::process::exit(1);
                }
                std::process::exit(0);
            }
            #[cfg(target_os = "macos")]
            if let Err(error) = tray::setup(app.handle(), mode.as_deref() == Some("--menu-bar")) {
                eprintln!("Could not initialize the menu bar: {error}");
                // Without a working menu, keep the workspace reachable via the Dock.
                app.remove_tray_by_id(tray::TRAY);
                app.set_activation_policy(tauri::ActivationPolicy::Regular);
                tray::show_workspace(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(target_os = "macos")]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                use tauri::Manager;
                if window.app_handle().tray_by_id(tray::TRAY).is_some() && window.hide().is_ok() {
                    api.prevent_close();
                }
            }
            #[cfg(target_os = "macos")]
            if matches!(event, tauri::WindowEvent::ThemeChanged(_)) {
                use tauri::Manager;
                tray::refresh(window.app_handle());
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (window, event);
        })
        .invoke_handler(tauri::generate_handler![
            list_profiles,
            #[cfg(target_os = "macos")]
            claude_history::claude_history,
            #[cfg(target_os = "macos")]
            claude_history::claude_history_status,
            usage::local_usage,
            usage::reporting::claude_reporting_command,
            usage::reporting::start_reporting_session,
            usage::reporting::claude_limit_updates,
            subscriptions::subscription_dates,
            subscriptions::set_subscription_date,
            usage::preference::activity_enabled,
            usage::preference::set_activity_enabled,
            usage::extras::activity_sources,
            save_profile,
            set_hidden,
            remove_profile,
            restore_profile,
            make_launcher,
            launch_profile,
            launch_existing_app,
            installed_apps,
            app_labels,
            save_app_label,
            login_enabled,
            set_login_enabled
        ])
        .build(context)
        .expect("error while building Switchboard AI");
    // LSUIElement covers launch. Set the runtime policy before the event loop
    // starts as well, so opening the workspace never adds an application tile.
    #[cfg(target_os = "macos")]
    let app = {
        let mut app = app;
        app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        app
    };
    app.run(|app, event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = event {
            tray::show_workspace(app);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
}
#[cfg(all(test, target_os = "macos"))]
mod mac_launch_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::write;
    #[test]
    fn light_template_icons_have_a_dark_mark() {
        for provider in Provider::ALL {
            let profile = Profile {
                id: Uuid::new_v4(),
                name: "Light".into(),
                provider,
                color: "#ffffff".into(),
                hidden: false,
                archived: false,
            };
            let icon = profile_icon_rgba(&profile, 128);
            assert!(icon.chunks_exact(4).any(|p| p == [32, 32, 32, 255]));
            assert!(icon.chunks_exact(4).any(|p| p == [255, 255, 255, 255]));
        }
    }
    #[test]
    fn original_editor_artwork_keeps_its_transparency() {
        for provider in [Provider::Antigravity, Provider::Cursor] {
            let profile = Profile {
                id: Uuid::new_v4(),
                name: "Test".into(),
                provider,
                color: "original".into(),
                hidden: false,
                archived: false,
            };
            for theme in [None, Some(tauri::Theme::Light), Some(tauri::Theme::Dark)] {
                for size in [16, 64, 128] {
                    let plain = render_icon_rgba(&profile, size, theme);
                    assert!(plain.chunks_exact(4).filter(|p| p[3] == 0).count() > size * size / 4);
                    assert!(plain.chunks_exact(4).any(|p| p[3] == 255));
                    if provider == Provider::Antigravity {
                        assert!(plain
                            .chunks_exact(4)
                            .any(|p| p[3] == 255 && p[2].saturating_sub(p[0]) > 40));
                    } else if let Some(theme) = theme {
                        let ink = if theme == tauri::Theme::Dark {
                            [237, 236, 236, 255]
                        } else {
                            [38, 37, 30, 255]
                        };
                        assert!(plain.chunks_exact(4).any(|p| p == ink));
                    }
                }
            }
        }
    }

    #[test]
    fn brand_icons_keep_white_marks_when_background_changes() {
        for provider in Provider::ALL {
            let mut profile = Profile {
                id: Uuid::new_v4(),
                name: "Test".into(),
                provider,
                color: "#d97757".into(),
                hidden: false,
                archived: false,
            };
            for size in [16, 64, 128] {
                let orange = profile_icon_rgba(&profile, size);
                profile.color = "#28a99a".into();
                let green = profile_icon_rgba(&profile, size);
                assert_eq!(orange.len(), size * size * 4);
                assert_eq!(orange[3], 0);
                // The full interior remains solid, including the area around the mark.
                for y in size / 5..size * 4 / 5 {
                    for x in size / 5..size * 4 / 5 {
                        let i = (y * size + x) * 4;
                        assert_eq!(green[i + 3], 255);
                        assert!(green[i] >= 40 && green[i + 1] >= 169 && green[i + 2] >= 154);
                    }
                }
                let pairs = orange.chunks_exact(4).zip(green.chunks_exact(4));
                if size == 16 {
                    // Antialiasing can keep the menu-sized mark below pure white.
                    assert!(
                        pairs
                            .clone()
                            .filter(|(a, b)| a[2] > 165 && b[0] > 135 && a[3] == 255 && b[3] == 255)
                            .count()
                            >= 24
                    );
                } else {
                    assert!(pairs
                        .clone()
                        .any(|(a, b)| a == [255, 255, 255, 255] && b == a));
                }
                assert!(pairs
                    .clone()
                    .any(|(a, b)| a == [217, 119, 87, 255] && b == [40, 169, 154, 255]));
                profile.color = "#d97757".into();
            }
        }
    }
    #[test]
    fn original_app_labels_are_separate_from_managed_profiles() {
        let dir = tempfile::tempdir().unwrap();
        assert!(store::read_app_labels(dir.path()).unwrap().is_empty());
        let mut labels = store::AppLabels::new();
        labels.insert(
            Provider::Codex,
            store::AppLabel {
                name: "Everyday".into(),
                color: "#168b80".into(),
            },
        );
        store::write_app_labels(dir.path(), &labels).unwrap();
        assert_eq!(
            store::read_app_labels(dir.path()).unwrap()[&Provider::Codex].name,
            "Everyday"
        );
        assert!(read(dir.path()).unwrap().is_empty());
        assert!(!dir.path().join("native-profiles").exists());
    }
    #[test]
    fn validation_rejects_bad_input() {
        assert!(validate("  ", "#abcdef").is_err());
        assert!(validate("A", "#abcdzz").is_err());
        assert!(validate("Work", "#abcdef").is_ok());
    }
    #[test]
    fn store_roundtrip_and_corruption_is_not_empty() {
        let d = tempfile::tempdir().unwrap();
        let p = Profile {
            id: Uuid::new_v4(),
            name: "Work".into(),
            provider: Provider::Claude,
            color: "#abcdef".into(),
            hidden: false,
            archived: false,
        };
        write(d.path(), std::slice::from_ref(&p)).unwrap();
        assert_eq!(read(d.path()).unwrap()[0].id, p.id);
        fs::write(d.path().join("profiles.json"), b"broken").unwrap();
        assert!(read(d.path()).is_err());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn launcher_escapes_names_and_references_only_manager() {
        let dir = tempfile::tempdir().unwrap();
        let p = Profile {
            id: Uuid::new_v4(),
            name: "Work & <Team>".into(),
            provider: Provider::Codex,
            color: "#aabbcc".into(),
            hidden: false,
            archived: false,
        };
        let path = create_launcher(dir.path(), &p, Path::new("/tmp/O'Brien/Switchboard")).unwrap();
        assert!(path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("Work  Team - "));
        let plist = fs::read_to_string(path.join("Contents/Info.plist")).unwrap();
        assert!(plist.contains("Work &amp; &lt;Team&gt;"));
        assert!(!plist.contains("CFBundleURLTypes"));
        let script = fs::read_to_string(path.join("Contents/MacOS/launch")).unwrap();
        assert!(script.contains("O'\\''Brien"));
        assert!(script.contains(&p.id.to_string()));
        assert!(path.join("Contents/Resources/Profile.icns").is_file());
    }
    #[test]
    fn legacy_profiles_are_restorable_and_backups_preserve_prior_state() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let legacy = format!(
            r##"[{{"id":"{}","name":"Legacy","provider":"claude","color":"#abcdef","hidden":false}}]"##,
            id
        );
        fs::write(dir.path().join("profiles.json"), legacy).unwrap();
        let mut profiles = read(dir.path()).unwrap();
        assert!(!profiles[0].archived);
        profiles[0].archived = true;
        write(dir.path(), &profiles).unwrap();
        assert!(read(dir.path()).unwrap()[0].archived);
        let backup = fs::read_to_string(dir.path().join("profiles.json.bak")).unwrap();
        assert!(backup.contains("Legacy"));
        assert!(!backup.contains("archived"));
    }
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    #[test]
    fn codex_config_creation_does_not_overwrite_a_concurrent_writer() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        ensure_codex_config(&config, |temporary| {
            temporary.write_all(b"default settings")?;
            // A vendor process creates its own settings before our atomic commit.
            fs::write(&config, b"vendor settings")
        })
        .unwrap();
        assert_eq!(fs::read(&config).unwrap(), b"vendor settings");
        let directory = dir.path().join("not-a-file");
        fs::create_dir(&directory).unwrap();
        assert!(ensure_codex_config(&directory, |_| Ok(())).is_err());
    }
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    #[test]
    fn native_launch_plan_uses_distinct_paths_and_preserves_existing_config() {
        let d = tempfile::tempdir().unwrap();
        let a = Profile {
            id: Uuid::new_v4(),
            name: "One".into(),
            provider: Provider::Codex,
            color: "#aabbcc".into(),
            hidden: false,
            archived: false,
        };
        let mut b = a.clone();
        b.id = Uuid::new_v4();
        let command_a = prepare_native_command(d.path(), &a, Path::new("/bin/true")).unwrap();
        let command_b = prepare_native_command(d.path(), &b, Path::new("/bin/true")).unwrap();
        let arg_a = command_a.get_args().next().unwrap().to_owned();
        let arg_b = command_b.get_args().next().unwrap().to_owned();
        assert_ne!(arg_a, arg_b);
        let home = d
            .path()
            .join("native-profiles")
            .join(a.id.to_string())
            .join("codex-home");
        let config = home.join("config.toml");
        assert!(fs::read_to_string(&config).unwrap().contains("file"));
        fs::write(&config, "user config").unwrap();
        prepare_native_command(d.path(), &a, Path::new("/bin/true")).unwrap();
        assert_eq!(fs::read_to_string(config).unwrap(), "user config");
        assert!(command_a
            .get_envs()
            .any(|(key, value)| key == "CODEX_HOME" && value == Some(home.as_os_str())));
    }
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    #[test]
    fn a_linked_profile_keeps_its_existing_folders() {
        for (provider, variable) in [
            (Provider::Claude, "CLAUDE_CONFIG_DIR"),
            (Provider::Codex, "CODEX_HOME"),
        ] {
            for own_home in [true, false] {
                let root = tempfile::tempdir().unwrap();
                let earlier = tempfile::tempdir().unwrap();
                let desktop = earlier.path().join("desktop");
                let home = earlier.path().join("account");
                fs::create_dir(&desktop).unwrap();
                fs::create_dir(&home).unwrap();
                let profile = Profile {
                    id: Uuid::new_v4(),
                    name: "Earlier".into(),
                    provider,
                    color: "#123456".into(),
                    hidden: false,
                    archived: false,
                };
                let links = root.path().join("linked-native-profiles");
                fs::create_dir(&links).unwrap();
                let record = links.join(format!("{}.json", profile.id));
                let account_home = own_home.then_some(&home);
                fs::write(
                    &record,
                    serde_json::json!({"desktop": desktop, "account_home": account_home})
                        .to_string(),
                )
                .unwrap();
                let prepare =
                    || prepare_native_command(root.path(), &profile, Path::new("/bin/true"));

                let command = prepare().unwrap();
                let mut expected = std::ffi::OsString::from("--user-data-dir=");
                expected.push(&desktop);
                assert_eq!(command.get_args().collect::<Vec<_>>(), [expected]);
                let value = command
                    .get_envs()
                    .find(|(key, _)| *key == variable)
                    .and_then(|(_, value)| value);
                assert_eq!(value, account_home.map(|path| path.as_os_str()));
                assert_eq!(home.read_dir().unwrap().count(), 0);

                // An unusable link must not open an empty replacement profile.
                fs::remove_dir(&desktop).unwrap();
                assert!(prepare().unwrap_err().contains("unavailable"));
                fs::write(&record, "broken").unwrap();
                assert!(prepare().is_err());
                assert!(!desktop.exists());
                assert!(!root.path().join("native-profiles").exists());
            }
        }
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn concurrent_fake_apps_receive_distinct_profile_paths_without_inherited_tokens() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let executable = d.path().join("fake-app");
        fs::write(
            &executable,
            r#"#!/bin/sh
: > "$PROBE_READY"
for pause in 1 2 3 4 5 6 7 8 9 10; do
    if [ -f "$PEER_READY" ]; then
        printf '%s\n%s\n%s\n' "$1" "${CODEX_HOME-unset}" "${OPENAI_API_KEY-unset}" > "$PROBE_OUT"
        exit 0
    fi
    sleep 0.2
done
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let make = || Profile {
            id: Uuid::new_v4(),
            name: "Test".into(),
            provider: Provider::Codex,
            color: "#123456".into(),
            hidden: false,
            archived: false,
        };
        let a = make();
        let b = make();
        let out_a = d.path().join("a.txt");
        let out_b = d.path().join("b.txt");
        let mut cmd_a = prepare_native_command(d.path(), &a, &executable).unwrap();
        let mut cmd_b = prepare_native_command(d.path(), &b, &executable).unwrap();
        let ready_a = d.path().join("a.ready");
        let ready_b = d.path().join("b.ready");
        cmd_a
            .env("PROBE_OUT", &out_a)
            .env("PROBE_READY", &ready_a)
            .env("PEER_READY", &ready_b);
        cmd_b
            .env("PROBE_OUT", &out_b)
            .env("PROBE_READY", &ready_b)
            .env("PEER_READY", &ready_a);
        for command in [&cmd_a, &cmd_b] {
            assert!(command
                .get_envs()
                .any(|(key, value)| key == "OPENAI_API_KEY" && value.is_none()));
        }
        let mut child_a = cmd_a.spawn().unwrap();
        let mut child_b = cmd_b.spawn().unwrap();
        assert!(child_a.wait().unwrap().success());
        assert!(child_b.wait().unwrap().success());
        let output_a = fs::read_to_string(out_a).unwrap();
        let output_b = fs::read_to_string(out_b).unwrap();
        assert!(output_a.contains(&a.id.to_string()));
        assert!(output_b.contains(&b.id.to_string()));
        assert!(!output_a.contains(&b.id.to_string()));
        assert!(!output_b.contains(&a.id.to_string()));
        assert_eq!(output_a.lines().last(), Some("unset"));
        assert_eq!(output_b.lines().last(), Some("unset"));
    }
    #[cfg(unix)]
    #[test]
    fn native_launch_rejects_a_profile_path_linked_to_another_profile() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let first = Profile {
            id: Uuid::new_v4(),
            name: "First".into(),
            provider: Provider::Codex,
            color: "#123456".into(),
            hidden: false,
            archived: false,
        };
        let mut second = first.clone();
        second.id = Uuid::new_v4();
        prepare_native_command(dir.path(), &first, Path::new("/bin/true")).unwrap();
        let profiles = dir.path().join("native-profiles");
        let first_path = profiles.join(first.id.to_string());
        let second_path = profiles.join(second.id.to_string());
        symlink(&first_path, &second_path).unwrap();
        assert!(prepare_native_command(dir.path(), &second, Path::new("/bin/true")).is_err());
        assert!(second_path.is_symlink());
        assert!(first_path.join("codex-home/config.toml").is_file());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn desktop_launcher_escapes_exec_and_does_not_register_callbacks() {
        let dir = tempfile::tempdir().unwrap();
        let p = Profile {
            id: Uuid::new_v4(),
            name: "Work & Team".into(),
            provider: Provider::Claude,
            color: "#123456".into(),
            hidden: false,
            archived: false,
        };
        let path =
            create_linux_launcher(dir.path(), &p, Path::new("/tmp/a %b/$`\"/switchboard")).unwrap();
        let desktop = fs::read_to_string(path).unwrap();
        assert!(desktop.contains("Name=Work & Team"));
        assert!(desktop.contains("%%b"));
        assert!(desktop.contains("\\$"));
        assert!(!desktop.contains("MimeType="));
        assert!(dir
            .path()
            .join("Launchers")
            .join(format!("switchboard-{}.svg", p.id))
            .is_file());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn desktop_launcher_executes_manager_with_profile_id() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("manager with spaces");
        let result = dir.path().join("result");
        let script = format!(
            "#!/bin/sh\nprintf '%s\n%s\n' \"$1\" \"$2\" > '{}'\n",
            result.display()
        );
        fs::write(&bin, script).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        let p = Profile {
            id: Uuid::new_v4(),
            name: "Test".into(),
            provider: Provider::Codex,
            color: "#123456".into(),
            hidden: false,
            archived: false,
        };
        let path = create_linux_launcher(dir.path(), &p, &bin).unwrap();
        assert!(Command::new("gio")
            .arg("launch")
            .arg(path)
            .status()
            .unwrap()
            .success());
        for _ in 0..40 {
            if result.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let data = fs::read_to_string(result).unwrap();
        let expected_id = p.id.to_string();
        assert_eq!(
            data.lines().collect::<Vec<_>>(),
            vec!["--launch-profile", expected_id.as_str()]
        );
    }
    #[test]
    fn concurrent_store_writers_keep_all_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::sync::Arc::new(dir.path().to_path_buf());
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let root = root.clone();
                std::thread::spawn(move || {
                    for _ in 0..8 {
                        let _file_lock = lock_store(&root).unwrap();
                        let mut profiles = read(&root).unwrap();
                        profiles.push(Profile {
                            id: Uuid::new_v4(),
                            name: "Test".into(),
                            provider: Provider::Codex,
                            color: "#123456".into(),
                            hidden: false,
                            archived: false,
                        });
                        write(&root, &profiles).unwrap();
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(read(&root).unwrap().len(), 32);
    }
    #[test]
    fn missing_store_with_backup_does_not_silently_start_empty() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("profiles.json.bak"), "[]").unwrap();
        assert!(read(d.path()).unwrap_err().contains("backup"));
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn bundle_identity_and_version_are_checked() {
        let d = tempfile::tempdir().unwrap();
        let contents = d.path().join("Contents");
        fs::create_dir_all(contents.join("MacOS")).unwrap();
        fs::write(contents.join("MacOS/Fake"), b"fake executable").unwrap();
        let mut info = plist::Dictionary::new();
        info.insert("CFBundleIdentifier".into(), "test.vendor".into());
        info.insert("CFBundleExecutable".into(), "Fake".into());
        info.insert("CFBundleShortVersionString".into(), "1.2".into());
        info.insert("CFBundleVersion".into(), "42".into());
        plist::to_file_xml(contents.join("Info.plist"), &info).unwrap();
        assert!(validate_mac_bundle(d.path(), "other.vendor", "Fake").is_err());
        assert!(validate_mac_bundle(d.path(), "test.vendor", "Other").is_err());
        let version = validate_mac_bundle(d.path(), "test.vendor", "Fake").unwrap();
        assert_eq!(version, "1.2 (42)");
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn mac_signature_check_evaluates_inline_requirements() {
        let signed = Path::new("/usr/bin/codesign");
        assert!(mac_signature_matches(
            signed,
            r#"anchor apple and identifier "com.apple.security.codesign""#,
        )
        .unwrap());
        assert!(!mac_signature_matches(
            signed,
            r#"anchor apple and identifier "com.example.incorrect""#,
        )
        .unwrap());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unsigned_bundle_fails_vendor_signature_check() {
        let d = tempfile::tempdir().unwrap();
        assert!(verify_mac_signature(d.path(), Provider::Claude).is_err());
        assert!(verify_mac_signature(d.path(), Provider::Codex).is_err());
    }
    #[test]
    fn managed_launch_starts_directly_and_rejects_archived_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut profile = Profile {
            id: Uuid::new_v4(),
            name: "Test".into(),
            provider: Provider::Codex,
            color: "#123456".into(),
            hidden: false,
            archived: false,
        };
        write(root, &[profile.clone()]).unwrap();
        let id = profile.id;
        launch_managed(root, id, |path, selected| {
            assert_eq!(path, root);
            assert_eq!(selected.id, id);
            Ok(())
        })
        .unwrap();

        profile.archived = true;
        write(root, &[profile]).unwrap();
        assert!(launch_managed(root, id, |_, _| panic!("Archived profile was launched")).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn existing_app_command_requests_normal_bundle_startup_without_profile_overrides() {
        let bundle = Path::new("/Applications/Example App.app");
        let command = existing_mac_command(bundle);
        assert_eq!(command.get_program(), "/usr/bin/open");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["-n", "-a", bundle.to_str().unwrap()]
        );
        assert!(command.get_envs().all(|(_, value)| value.is_none()));
    }
}
