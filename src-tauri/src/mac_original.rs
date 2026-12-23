use super::{is_desktop_session_variable, open_mac_bundle_legacy, Provider};
use crate::store::{atomic_write, lock_store, private_dir};
use block2::RcBlock;
use objc2::{rc::Retained, runtime::NSObjectProtocol, sel};
use objc2_app_kit::{
    NSApplicationActivationOptions, NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{NSError, NSURL};
use serde::{Deserialize, Serialize};
use std::{
    ffi::CStr,
    fs::{self, File},
    mem::{size_of, MaybeUninit},
    path::{Path, PathBuf},
};
use tauri::async_runtime::{channel, Mutex};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct OriginalApps {
    claude: OriginalApp,
    codex: OriginalApp,
    antigravity: OriginalApp,
    cursor: OriginalApp,
}

impl OriginalApps {
    pub(super) fn for_provider(&self, provider: Provider) -> &OriginalApp {
        match provider {
            Provider::Claude => &self.claude,
            Provider::Codex => &self.codex,
            Provider::Antigravity => &self.antigravity,
            Provider::Cursor => &self.cursor,
        }
    }
}

#[derive(Default)]
pub(super) struct OriginalApp(Mutex<Option<Retained<NSRunningApplication>>>);

impl OriginalApp {
    /// The caller must verify the signature of this canonical path before opening it.
    pub(super) async fn open(
        &self,
        bundle: &Path,
        data_root: Option<&Path>,
        provider: Provider,
    ) -> Result<(), String> {
        // The per-provider lock covers the asynchronous AppKit launch and the identity write.
        let mut original = self.0.lock().await;
        let cache = if let Some(root) = data_root {
            let root = root.to_owned();
            tauri::async_runtime::spawn_blocking(move || LaunchCache::open(&root, provider))
                .await
                .ok()
                .flatten()
        } else {
            None
        };

        let candidate = original
            .take()
            .filter(|app| is_same_running_process(app) && matches_bundle(app, bundle))
            .or_else(|| cache.as_ref()?.recover(bundle));
        if let Some(app) = candidate {
            if app.isActive() || app.activateWithOptions(NSApplicationActivationOptions::empty()) {
                *original = Some(app);
                return Ok(());
            }
            if is_same_running_process(&app) {
                *original = Some(app);
                return Err("macOS could not bring the original app forward. Select its window and try again.".into());
            }
        }

        *original = start_original(bundle).await?;
        if let (Some(cache), Some(app)) = (cache, original.as_deref()) {
            cache.record(app);
        }
        Ok(())
    }
}

struct LaunchCache {
    path: PathBuf,
    _lock: File,
}

impl LaunchCache {
    fn open(root: &Path, provider: Provider) -> Option<Self> {
        private_dir(root).ok()?;
        let directory = root.join("original-apps");
        private_dir(&directory).ok()?;
        let directory = directory.join(provider.key());
        let lock = lock_store(&directory).ok()?;
        Some(Self {
            path: directory.join("identity.json"),
            _lock: lock,
        })
    }

    fn recover(&self, bundle: &Path) -> Option<Retained<NSRunningApplication>> {
        if !fs::symlink_metadata(&self.path).ok()?.is_file() {
            return None;
        }
        let saved: LaunchIdentity = serde_json::from_slice(&fs::read(&self.path).ok()?).ok()?;
        if saved.pid <= 0 || saved.boot != boot_session()? {
            return None;
        }
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(saved.pid)?;
        (matches_bundle(&app, bundle) && LaunchIdentity::for_app(&app)? == saved).then_some(app)
    }

    fn record(&self, app: &NSRunningApplication) {
        if let Some(saved) = LaunchIdentity::for_app(app) {
            if let Ok(bytes) = serde_json::to_vec(&saved) {
                let _ = atomic_write(&self.path, &bytes);
            }
        }
    }
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct LaunchIdentity {
    pid: i32,
    boot: Uuid,
    start_ticks: u64,
}

impl LaunchIdentity {
    fn for_app(app: &NSRunningApplication) -> Option<Self> {
        let pid = app.processIdentifier();
        if pid <= 0 || !is_same_running_process(app) {
            return None;
        }
        let start_ticks = process_start(pid)?;
        let boot = boot_session()?;
        // The PID could have been reused between fetching the AppKit object and querying libproc.
        is_same_running_process(app).then_some(Self {
            pid,
            boot,
            start_ticks,
        })
    }
}

fn process_start(pid: i32) -> Option<u64> {
    let mut info = MaybeUninit::<libc::rusage_info_v0>::uninit();
    // SAFETY: This flavor writes an rusage_info_v0 to the supplied buffer on success.
    let status =
        unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V0, info.as_mut_ptr().cast()) };
    if status != 0 {
        return None;
    }
    // SAFETY: A successful call initialized the output for the requested flavor.
    let start = unsafe { info.assume_init() }.ri_proc_start_abstime;
    (start != 0).then_some(start)
}

fn boot_session() -> Option<Uuid> {
    let mut buffer = [0_u8; 37];
    let mut size = size_of::<[u8; 37]>();
    // SAFETY: The output buffer matches its length and this is a read-only sysctl query.
    let status = unsafe {
        libc::sysctlbyname(
            c"kern.bootsessionuuid".as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    let value = CStr::from_bytes_with_nul(buffer.get(..size)?)
        .ok()?
        .to_str()
        .ok()?;
    Uuid::parse_str(value).ok()
}

async fn start_original(bundle: &Path) -> Result<Option<Retained<NSRunningApplication>>, String> {
    if !can_track_launch() {
        let bundle = bundle.to_owned();
        tauri::async_runtime::spawn_blocking(move || open_mac_bundle_legacy(&bundle))
            .await
            .map_err(|error| format!("Could not open the installed app: {error}"))??;
        return Ok(None);
    }
    let (reply, mut result) = channel(1);
    {
        let workspace = NSWorkspace::sharedWorkspace();
        let url = NSURL::from_file_path(bundle).ok_or("Invalid app path")?;
        let configuration = NSWorkspaceOpenConfiguration::new();
        configuration.setCreatesNewApplicationInstance(true);
        configuration.setAllowsRunningApplicationSubstitution(false);
        let complete = RcBlock::new(move |app: *mut NSRunningApplication, error: *mut NSError| {
            // SAFETY: AppKit passes live objects or null for the duration of its callback.
            let outcome = unsafe {
                if let Some(error) = error.as_ref() {
                    Err(format!(
                        "Could not open the installed app: {}",
                        error.localizedDescription()
                    ))
                } else {
                    Retained::retain(app)
                        .ok_or_else(|| "macOS did not identify the launched app.".into())
                }
            };
            let _ = reply.try_send(outcome);
        });
        workspace.openApplicationAtURL_configuration_completionHandler(
            &url,
            &configuration,
            Some(&complete),
        );
    }
    let app = result
        .recv()
        .await
        .ok_or("macOS did not report the launch result.")??;
    if !matches_bundle(&app, bundle) {
        return Err(
            "macOS returned an unexpected app identity. Open the installed app from Applications."
                .into(),
        );
    }
    Ok(Some(app))
}

pub(super) fn can_track_launch() -> bool {
    // NSWorkspace can inherit the manager's environment. Use the scrubbed subprocess when
    // Switchboard itself was started with profile or credential overrides.
    !std::env::vars_os().any(|(key, _)| key.to_str().is_some_and(is_desktop_session_variable))
        && NSWorkspace::sharedWorkspace()
            .respondsToSelector(sel!(openApplicationAtURL:configuration:completionHandler:))
}

fn matches_bundle(app: &NSRunningApplication, bundle: &Path) -> bool {
    app.bundleURL()
        .and_then(|url| url.to_file_path())
        .and_then(|path| path.canonicalize().ok())
        .is_some_and(|path| path == bundle)
}

fn is_same_running_process(app: &NSRunningApplication) -> bool {
    !app.isTerminated()
        && NSRunningApplication::runningApplicationWithProcessIdentifier(app.processIdentifier())
            .is_some_and(|current| &*current == app)
}
