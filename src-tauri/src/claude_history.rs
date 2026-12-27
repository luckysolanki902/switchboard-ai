//! Explicit, offline recovery for managed Claude Desktop Code sessions.
//! Each backup is one atomic file: a bounded, allowlisted header followed by
//! the original JSONL. Only counts and safe errors cross the webview bridge.
use crate::{store, Provider};
use atomicwrites::{AllowOverwrite, AtomicFile, DisallowOverwrite};
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const HEADER_LIMIT: usize = 2 << 20;
const LOG_LIMIT: usize = 128 << 20;
const BACKUP_LIMIT: usize = HEADER_LIMIT + 1 + LOG_LIMIT;
const SCOPE_ERROR: &str = "Use one Claude account and workspace per profile. Open Code in the original profile first, then quit Claude.";
const BUSY: &str = "Finish your work and quit Claude before using session history.";
const UNAVAILABLE: &str =
    "Use a visible Switchboard-managed Claude profile with its original folders. Linked 1.x profiles are unsupported.";
const IO_ERROR: &str = "Could not verify the local history files. Check the profile folders and free space before retrying.";

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(super) enum Operation {
    Backup,
    Restore,
}

#[derive(Default, Serialize, Debug)]
pub(super) struct Counts {
    saved: usize,
    skipped: usize,
    conflicts: usize,
}

#[derive(Default, Serialize, Debug)]
pub(super) struct HistoryStatus {
    running: bool,
    backups: usize,
    matching: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    record_kind: String,
    session_id: String,
    cli_session_id: Uuid,
    cwd: String,
    created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_activity_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_focused_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    completed_turns: Option<u64>,
    #[serde(default)]
    is_archived: bool,
}

#[derive(Serialize, Deserialize)]
struct Header {
    profile: Uuid,
    scope: [Uuid; 2],
    record: Record,
}

impl Record {
    fn matches(&self, id: Uuid) -> bool {
        self.record_kind == "ccd"
            && self.session_id == format!("local_{id}")
            && self.cwd.starts_with('/')
            && !self.cwd.chars().any(char::is_control)
            && self.cwd.len() <= 255
            && !self.cli_session_id.is_nil()
    }
    fn project(&self) -> String {
        // Never follow an absolute path read from a record. Only support
        // Claude's simple encoded directory names; skip truncated/hash variants.
        self.cwd
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect()
    }
    fn same_session(&self, other: &Self) -> bool {
        self.session_id == other.session_id
            && self.cli_session_id == other.cli_session_id
            && self.cwd == other.cwd
            && self.created_at == other.created_at
    }
    fn for_desktop(&self) -> Result<Vec<u8>, ()> {
        let mut data = serde_json::to_value(self).map_err(|_| ())?;
        data["permissionMode"] = "default".into();
        data["sessionSettings"] = serde_json::json!({});
        serde_json::to_vec(&data).map_err(|_| ())
    }
}

fn uuid(s: &str) -> Option<Uuid> {
    Uuid::parse_str(s)
        .ok()
        .filter(|v| !v.is_nil() && v.to_string() == s)
}
fn safe_dir(p: &Path) -> bool {
    p.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && m.uid() == unsafe { libc::geteuid() })
}
fn absent(p: &Path) -> bool {
    p.symlink_metadata()
        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}
fn child(dir: &Path, name: &str, create: bool) -> Result<PathBuf, ()> {
    let p = dir.join(name);
    if create && absent(&p) {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&p)
            .map_err(|_| ())?;
    }
    safe_dir(&p).then_some(p).ok_or(())
}
fn sole_scope(dir: &Path) -> Result<Uuid, ()> {
    let mut selected = None;
    for item in fs::read_dir(dir).map_err(|_| ())? {
        let item = item.map_err(|_| ())?;
        if item.file_name() == ".DS_Store" {
            continue;
        }
        let id = uuid(item.file_name().to_str().ok_or(())?).ok_or(())?;
        if !safe_dir(&item.path()) || selected.replace(id).is_some() {
            return Err(());
        }
    }
    selected.ok_or(())
}
fn eligible_file(info: &fs::Metadata, cap: usize) -> bool {
    info.is_file()
        && info.nlink() == 1
        && info.uid() == unsafe { libc::geteuid() }
        && info.len() > 0
        && info.len() <= cap as u64
}

fn read(path: &Path, cap: usize) -> Result<Vec<u8>, ()> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| ())?;
    let info = file.metadata().map_err(|_| ())?;
    if !eligible_file(&info, cap) {
        return Err(());
    }
    let mut buf = Vec::new();
    (&file)
        .take(cap as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| ())?;
    let after = file.metadata().map_err(|_| ())?;
    if buf.len() as u64 != info.len()
        || info.len() != after.len()
        || info.modified().ok() != after.modified().ok()
    {
        return Err(());
    }
    Ok(buf)
}

fn publish(path: &Path, parts: &[&[u8]], replace_backup: bool) -> Result<(), ()> {
    let mode = if replace_backup {
        AllowOverwrite
    } else {
        DisallowOverwrite
    };
    AtomicFile::new(path, mode)
        .write(|file| {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            for bytes in parts {
                file.write_all(bytes)?;
            }
            file.sync_all()
        })
        .map_err(|_| ())
}

fn valid_log(bytes: &[u8], session: Uuid) -> bool {
    #[derive(Deserialize)]
    struct Event {
        #[serde(rename = "sessionId")]
        id: Option<Uuid>,
    }
    let mut matched = false;
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let Ok(event) = serde_json::from_slice::<Event>(line) else {
            return false;
        };
        if let Some(id) = event.id {
            if id != session {
                return false;
            }
            matched = true;
        }
    }
    matched
}

struct Locations {
    profile: Uuid,
    scope: [Uuid; 2],
    catalog: PathBuf,
    code: PathBuf,
    backups: PathBuf,
}
enum Outcome {
    Saved,
    Skipped,
    Conflict,
}

impl Locations {
    // None means a valid profile and workspace with no backup directory yet.
    fn open(root: &Path, profile: Uuid, op: Operation) -> Result<Option<Self>, &'static str> {
        if profile.get_version_num() != 4
            || !safe_dir(root)
            || !store::read(root).map_err(|_| UNAVAILABLE)?.iter().any(|p| {
                p.provider == Provider::Claude && p.id == profile && !p.archived && !p.hidden
            })
            || !absent(&store::link_path(root, profile))
        {
            return Err(UNAVAILABLE);
        }
        let native = child(root, "native-profiles", false).map_err(|_| UNAVAILABLE)?;
        let base = child(&native, &profile.to_string(), false).map_err(|_| UNAVAILABLE)?;
        let code = child(&base, "claude-code", false).map_err(|_| UNAVAILABLE)?;
        let mut catalog = child(&base, "electron", false)
            .and_then(|p| child(&p, "claude-code-sessions", false))
            .map_err(|_| SCOPE_ERROR)?;
        let mut scope = [Uuid::nil(); 2];
        for part in &mut scope {
            *part = sole_scope(&catalog).map_err(|_| SCOPE_ERROR)?;
            catalog = catalog.join(part.to_string());
        }
        let create = matches!(op, Operation::Backup);
        let mut backups = root.to_owned();
        for name in [
            "claude-history".to_owned(),
            profile.to_string(),
            scope[0].to_string(),
            scope[1].to_string(),
        ] {
            if !create && absent(&backups.join(&name)) {
                return Ok(None);
            }
            backups = child(&backups, &name, create).map_err(|_| IO_ERROR)?;
            if backups.symlink_metadata().map_err(|_| IO_ERROR)?.mode() & 0o077 != 0 {
                return Err(IO_ERROR);
            }
        }
        Ok(Some(Self {
            profile,
            scope,
            catalog,
            code,
            backups,
        }))
    }
    fn transcript(&self, r: &Record, create: bool) -> Result<PathBuf, ()> {
        let projects = child(&self.code, "projects", create)?;
        let project = child(&projects, &r.project(), create)?;
        Ok(project.join(format!("{}.jsonl", r.cli_session_id)))
    }
    fn unpack<'a>(&self, id: Uuid, bytes: &'a [u8]) -> Result<(Record, &'a [u8]), ()> {
        let pos = bytes
            .iter()
            .position(|&b| b == b'\n')
            .filter(|&n| n <= HEADER_LIMIT)
            .ok_or(())?;
        let header: Header = serde_json::from_slice(&bytes[..pos]).map_err(|_| ())?;
        let log = &bytes[pos + 1..];
        if header.profile != self.profile
            || header.scope != self.scope
            || !header.record.matches(id)
            || log.len() > LOG_LIMIT
            || !valid_log(log, header.record.cli_session_id)
        {
            return Err(());
        }
        Ok((header.record, log))
    }
    fn backup(&self, id: Uuid) -> Result<Outcome, ()> {
        let index = self.catalog.join(format!("local_{id}.json"));
        let record: Record =
            serde_json::from_slice(&read(&index, HEADER_LIMIT)?).map_err(|_| ())?;
        if !record.matches(id) {
            return Ok(Outcome::Skipped);
        }
        let Ok(path) = self.transcript(&record, false) else {
            return Ok(Outcome::Skipped);
        };
        if absent(&path) {
            return Ok(Outcome::Skipped);
        }
        let log = read(&path, LOG_LIMIT)?;
        if !valid_log(&log, record.cli_session_id) {
            return Ok(Outcome::Skipped);
        }
        let path = self.backups.join(format!("{id}.backup"));
        let replace = !absent(&path);
        if replace {
            let bytes = read(&path, BACKUP_LIMIT)?;
            let (prior, old) = self.unpack(id, &bytes)?;
            if !prior.same_session(&record) || !log.starts_with(old) {
                return Ok(Outcome::Conflict);
            }
        }
        let header = serde_json::to_vec(&Header {
            profile: self.profile,
            scope: self.scope,
            record,
        })
        .map_err(|_| ())?;
        if header.len() > HEADER_LIMIT {
            return Err(());
        }
        publish(&path, &[&header, b"\n", &log], replace)?;
        Ok(Outcome::Saved)
    }
    fn restore(&self, id: Uuid) -> Result<Outcome, ()> {
        let bytes = read(&self.backups.join(format!("{id}.backup")), BACKUP_LIMIT)?;
        let (record, log) = self.unpack(id, &bytes)?;
        let index = self.catalog.join(format!("local_{id}.json"));
        let missing = absent(&index);
        if !missing {
            let existing: Record =
                serde_json::from_slice(&read(&index, HEADER_LIMIT)?).map_err(|_| ())?;
            if !existing.matches(id) || !existing.same_session(&record) {
                return Ok(Outcome::Conflict);
            }
        }
        let path = self.transcript(&record, true)?;
        if !absent(&path) {
            let current = read(&path, LOG_LIMIT)?;
            if !current.starts_with(log) || !valid_log(&current, record.cli_session_id) {
                return Ok(Outcome::Conflict);
            }
            if !missing {
                return Ok(Outcome::Skipped);
            }
        } else {
            publish(&path, &[log], false)?;
        }
        // Never point the desktop at a missing transcript. A retry can finish
        // publishing the catalog entry if the operation was interrupted.
        if missing {
            publish(&index, &[&record.for_desktop()?], false)?;
        }
        Ok(Outcome::Saved)
    }
}

fn claude_running() -> bool {
    let bundle = NSString::from_str("com.anthropic.claudefordesktop");
    !NSRunningApplication::runningApplicationsWithBundleIdentifier(&bundle).is_empty()
}

fn plausible_file(path: &Path, cap: usize) -> Result<bool, &'static str> {
    match path.symlink_metadata() {
        Ok(info) => Ok(eligible_file(&info, cap)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(IO_ERROR),
    }
}

// Only compare names and metadata. Matching files are not proof of a
// readable transcript or a session that Claude has displayed.
fn status(root: &Path, id: Uuid, running: bool) -> Result<HistoryStatus, &'static str> {
    let mut result = HistoryStatus {
        running,
        ..Default::default()
    };
    let Some(locations) = Locations::open(root, id, Operation::Restore)? else {
        return Ok(result);
    };
    for item in fs::read_dir(&locations.backups).map_err(|_| IO_ERROR)? {
        let item = item.map_err(|_| IO_ERROR)?;
        let Some(session) = item
            .file_name()
            .to_str()
            .and_then(|name| name.strip_suffix(".backup"))
            .and_then(uuid)
        else {
            continue;
        };
        if plausible_file(&item.path(), BACKUP_LIMIT)? {
            result.backups += 1;
            let entry = locations.catalog.join(format!("local_{session}.json"));
            if plausible_file(&entry, HEADER_LIMIT)? {
                result.matching += 1;
            }
        }
    }
    Ok(result)
}

#[tauri::command]
pub(super) async fn claude_history_status(
    app: tauri::AppHandle,
    id: Uuid,
) -> Result<HistoryStatus, String> {
    // A read-only snapshot must not create a store lock or change permissions.
    let root = store::root(&app).map_err(|_| IO_ERROR)?;
    tauri::async_runtime::spawn_blocking(move || status(&root, id, claude_running()))
        .await
        .map_err(|_| IO_ERROR)?
        .map_err(str::to_owned)
}

fn transfer(
    root: &Path,
    id: Uuid,
    op: Operation,
    running: impl Fn() -> bool,
) -> Result<Counts, &'static str> {
    if running() {
        return Err(BUSY);
    }
    let locations =
        Locations::open(root, id, op)?.ok_or("No backup for this profile and Claude workspace.")?;
    let (folder, prefix, suffix) = match op {
        Operation::Backup => (&locations.catalog, "local_", ".json"),
        Operation::Restore => (&locations.backups, "", ".backup"),
    };
    let mut counts = Counts::default();
    for entry in fs::read_dir(folder).map_err(|_| IO_ERROR)? {
        let entry = entry.map_err(|_| IO_ERROR)?;
        let file_name = entry.file_name();
        let Some(name) = file_name
            .to_str()
            .and_then(|s| s.strip_prefix(prefix))
            .and_then(|s| s.strip_suffix(suffix))
        else {
            continue;
        };
        let Some(session) = uuid(name) else {
            counts.skipped += 1;
            continue;
        };
        if running() {
            return Err(BUSY);
        }
        let outcome = match op {
            Operation::Backup => locations.backup(session),
            Operation::Restore => locations.restore(session),
        };
        match outcome {
            Ok(Outcome::Saved) => counts.saved += 1,
            Ok(Outcome::Skipped) => counts.skipped += 1,
            Ok(Outcome::Conflict) | Err(()) => counts.conflicts += 1,
        }
    }
    Ok(counts)
}

#[tauri::command]
pub(super) async fn claude_history(
    app: tauri::AppHandle,
    id: Uuid,
    operation: Operation,
) -> Result<Counts, String> {
    store::store_task(app, move |root| {
        transfer(root, id, operation, claude_running).map_err(str::to_owned)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::{Operation::*, *};
    use crate::Profile;
    use std::os::unix::fs::symlink;

    struct Fixture {
        root: tempfile::TempDir,
        profile: Uuid,
        index: PathBuf,
        log: PathBuf,
        backup: PathBuf,
    }
    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let profile = Uuid::new_v4();
            store::write(
                root.path(),
                &[Profile {
                    id: profile,
                    provider: Provider::Claude,
                    name: "Work".into(),
                    color: "original".into(),
                    archived: false,
                    hidden: false,
                }],
            )
            .unwrap();
            let base = root
                .path()
                .join("native-profiles")
                .join(profile.to_string());
            let scope = PathBuf::from(Uuid::new_v4().to_string()).join(Uuid::new_v4().to_string());
            let session = Uuid::new_v4();
            let cli = Uuid::new_v4();
            let index = base
                .join("electron/claude-code-sessions")
                .join(&scope)
                .join(format!("local_{session}.json"));
            let backup = root
                .path()
                .join("claude-history")
                .join(profile.to_string())
                .join(&scope)
                .join(format!("{session}.backup"));
            let log = base
                .join("claude-code/projects/-sample-work")
                .join(format!("{cli}.jsonl"));
            for p in [&index, &log] {
                fs::create_dir_all(p.parent().unwrap()).unwrap();
            }
            fs::write(
                &index,
                serde_json::json!({
                    "recordKind":"ccd","sessionId":format!("local_{session}"),"cliSessionId":cli,
                    "cwd":"/sample/work","title":"Example","createdAt":123,
                    "sessionPermissionUpdates":["DO_NOT_IMPORT"],"permissionMode":"DO_NOT_IMPORT",
                    "remoteMcpServersConfig":{"credentials":"DO_NOT_IMPORT"}
                })
                .to_string(),
            )
            .unwrap();
            fs::write(
                &log,
                format!("{{\"sessionId\":\"{cli}\",\"type\":\"user\"}}\n"),
            )
            .unwrap();
            Self {
                root,
                profile,
                index,
                log,
                backup,
            }
        }
        fn run(&self, op: Operation) -> Counts {
            transfer(self.root.path(), self.profile, op, || false).unwrap()
        }
        fn status(&self) -> HistoryStatus {
            status(self.root.path(), self.profile, true).unwrap()
        }
    }

    #[test]
    fn status_is_available_while_running_and_never_initializes_a_store() {
        let f = Fixture::new();
        let result = f.status();
        assert!(result.running);
        assert_eq!((result.backups, result.matching), (0, 0));
        for name in ["claude-history", "profiles.lock"] {
            assert!(!f.root.path().join(name).exists());
        }
        let second = f
            .index
            .parent()
            .unwrap()
            .with_file_name(Uuid::new_v4().to_string());
        fs::create_dir(second).unwrap();
        assert_eq!(
            status(f.root.path(), f.profile, false).unwrap_err(),
            SCOPE_ERROR
        );
    }

    #[test]
    fn status_counts_matching_desktop_filenames_even_without_a_transcript() {
        let f = Fixture::new();
        assert_eq!(f.run(Backup).saved, 1);
        fs::remove_file(&f.log).unwrap();
        fs::write(&f.index, "opaque").unwrap();
        fs::write(&f.backup, "opaque").unwrap();
        let result = f.status();
        assert_eq!((result.backups, result.matching), (1, 1));
        fs::remove_file(&f.index).unwrap();
        let result = status(f.root.path(), f.profile, false).unwrap();
        assert!(!result.running);
        assert_eq!((result.backups, result.matching), (1, 0));
        assert!(!f.index.exists());
    }

    #[test]
    fn status_is_scoped_to_a_visible_unlinked_profile_even_with_the_same_name() {
        let f = Fixture::new();
        let root = f.root.path();
        assert_eq!(f.run(Backup).saved, 1);
        let mut profiles = store::read(root).unwrap();
        let mut other = profiles[0].clone();
        other.id = Uuid::new_v4();
        let other_id = other.id;
        profiles.push(other);
        store::write(root, &profiles).unwrap();
        let native = root.join("native-profiles");
        fs::rename(
            native.join(f.profile.to_string()),
            native.join(other_id.to_string()),
        )
        .unwrap();
        let result = status(root, other_id, true).unwrap();
        assert_eq!((result.backups, result.matching), (0, 0));
        profiles[1].hidden = true;
        store::write(root, &profiles).unwrap();
        assert_eq!(status(root, other_id, true).unwrap_err(), UNAVAILABLE);
        profiles[1].hidden = false;
        store::write(root, &profiles).unwrap();
        let link = store::link_path(root, other_id);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        fs::write(link, "{}").unwrap();
        assert_eq!(status(root, other_id, true).unwrap_err(), UNAVAILABLE);
    }

    #[test]
    fn status_ignores_links_empty_files_and_unrecognized_backup_names() {
        let f = Fixture::new();
        assert_eq!(f.run(Backup).saved, 1);
        let folder = f.backup.parent().unwrap();
        let name = || folder.join(format!("{}.backup", Uuid::new_v4()));
        fs::write(name(), "").unwrap();
        fs::write(folder.join("invalid.backup"), "data").unwrap();
        let target = folder.join("link-target");
        fs::write(&target, "data").unwrap();
        symlink(&target, name()).unwrap();
        fs::hard_link(&target, name()).unwrap();
        fs::remove_file(&f.index).unwrap();
        symlink(&target, &f.index).unwrap();
        let result = f.status();
        assert_eq!((result.backups, result.matching), (1, 0));
    }

    #[test]
    fn relogin_rebuilds_catalog_and_transcript_without_restoring_permissions() {
        let f = Fixture::new();
        let log = fs::read(&f.log).unwrap();
        assert_eq!(f.run(Backup).saved, 1);
        assert_eq!(f.backup.metadata().unwrap().mode() & 0o777, 0o600);
        assert!(!fs::read_to_string(&f.backup)
            .unwrap()
            .contains("DO_NOT_IMPORT"));
        fs::remove_file(&f.index).unwrap();
        fs::remove_dir_all(f.log.parent().unwrap()).unwrap();
        assert_eq!(f.run(Restore).saved, 1);
        assert_eq!(fs::read(&f.log).unwrap(), log);
        let data = fs::read_to_string(&f.index).unwrap();
        assert!(data.contains("Example") && !data.contains("DO_NOT_IMPORT"));
        assert_eq!(f.run(Restore).skipped, 1);
        fs::remove_file(&f.index).unwrap();
        assert_eq!(f.run(Restore).saved, 1);
        fs::remove_file(&f.log).unwrap();
        assert_eq!(f.run(Restore).saved, 1);
    }

    #[test]
    fn later_turns_survive_a_missing_index_and_a_truncated_log_cannot_replace_a_backup() {
        let f = Fixture::new();
        f.run(Backup);
        let first = fs::read(&f.log).unwrap();
        let newer = first.repeat(2);
        fs::write(&f.log, &newer).unwrap();
        fs::remove_file(&f.index).unwrap();
        assert_eq!(f.run(Restore).saved, 1);
        assert_eq!(fs::read(&f.log).unwrap(), newer);
        assert_eq!(f.run(Backup).saved, 1);
        fs::write(&f.log, first).unwrap();
        assert_eq!(f.run(Backup).conflicts, 1);
        assert_eq!(f.run(Restore).conflicts, 1);
        fs::remove_file(&f.log).unwrap();
        assert_eq!(f.run(Restore).saved, 1);
        assert_eq!(fs::read(&f.log).unwrap(), newer);
    }

    #[test]
    fn a_matching_prefix_does_not_authorize_attaching_an_unrelated_session() {
        let f = Fixture::new();
        assert_eq!(f.run(Backup).saved, 1);
        fs::remove_file(&f.index).unwrap();
        let mut log = fs::read(&f.log).unwrap();
        log.extend(format!("{{\"sessionId\":\"{}\"}}\n", Uuid::new_v4()).as_bytes());
        fs::write(&f.log, &log).unwrap();
        assert_eq!(f.run(Restore).conflicts, 1);
        assert!(!f.index.exists());
        assert_eq!(fs::read(&f.log).unwrap(), log);
    }

    #[test]
    fn no_overwrite_for_either_live_file_or_a_concurrently_created_file() {
        let f = Fixture::new();
        f.run(Backup);
        fs::write(&f.log, "other").unwrap();
        fs::remove_file(&f.index).unwrap();
        assert_eq!(f.run(Restore).conflicts, 1);
        assert!(!f.index.exists());
        assert!(publish(&f.log, &[b"bad"], false).is_err());
        assert_eq!(fs::read_to_string(&f.log).unwrap(), "other");
        fs::write(&f.index, "unrelated").unwrap();
        fs::remove_file(&f.log).unwrap();
        assert_eq!(f.run(Restore).conflicts, 1);
        assert!(!f.log.exists());
        assert_eq!(fs::read_to_string(&f.index).unwrap(), "unrelated");
    }

    #[test]
    fn mixed_workspaces_and_foreign_backups_fail_closed() {
        let f = Fixture::new();
        f.run(Backup);
        let other = Fixture::new();
        other.run(Backup);
        fs::copy(&other.backup, &f.backup).unwrap();
        fs::remove_file(&f.index).unwrap();
        assert_eq!(f.run(Restore).conflicts, 1);
        assert!(!f.index.exists());
        let scope = f.index.parent().unwrap();
        let second = scope.with_file_name(Uuid::new_v4().to_string());
        fs::create_dir(&second).unwrap();
        assert_eq!(
            transfer(f.root.path(), f.profile, Restore, || false).unwrap_err(),
            SCOPE_ERROR
        );
        fs::remove_dir(scope).unwrap();
        assert!(transfer(f.root.path(), f.profile, Restore, || false).is_err());
        assert_eq!(second.read_dir().unwrap().count(), 0);
    }

    #[test]
    fn refuses_running_apps_and_linked_or_unknown_profiles() {
        let f = Fixture::new();
        assert_eq!(
            transfer(f.root.path(), f.profile, Backup, || true).unwrap_err(),
            BUSY
        );
        assert!(transfer(f.root.path(), Uuid::new_v4(), Backup, || false).is_err());
        let link = store::link_path(f.root.path(), f.profile);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        fs::write(link, "{}").unwrap();
        assert!(transfer(f.root.path(), f.profile, Backup, || false).is_err());
        assert!(!f.backup.exists());
    }

    #[test]
    fn malformed_records_links_and_unrelated_logs_never_enter_the_backup() {
        let f = Fixture::new();
        let log = fs::read(&f.log).unwrap();
        fs::write(&f.log, format!("{{\"sessionId\":\"{}\"}}", Uuid::new_v4())).unwrap();
        assert_eq!(f.run(Backup).skipped, 1);
        let alt = f.log.with_extension("other");
        fs::write(&alt, log).unwrap();
        fs::remove_file(&f.log).unwrap();
        symlink(&alt, &f.log).unwrap();
        assert_eq!(f.run(Backup).conflicts, 1);
        fs::write(&f.index, b"not a record").unwrap();
        assert_eq!(f.run(Backup).conflicts, 1);
        assert!(!f.backup.exists());
    }
}
