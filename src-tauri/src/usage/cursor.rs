//! Grok Build desktop (Cursor). Count each conversation on the local day
//! its main transcript was last updated. No files are opened by the reader.
//! https://docs.grok.com/build/agents-window/hooks
//! https://forum.cursor.com/t/cant-access-chat-history-since-latest-update/158688/8
use super::{Day, History, Usage};
use crate::store::is_link;
use chrono::{DateTime, Local, NaiveDate};
use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use uuid::Uuid;

const MAX_PROJECTS: usize = 512;
const MAX_ENTRIES: usize = 4096;

fn directory(path: &Path) -> io::Result<()> {
    let m = path.symlink_metadata()?;
    if !m.is_dir() || is_link(&m) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn projects(home: &Path) -> io::Result<PathBuf> {
    let base = home.join(".cursor");
    directory(&base)?;
    let root = base.join("projects");
    directory(&root)?;
    Ok(root)
}

// App discovery can run before consent. Don't enumerate any projects then.
pub(super) fn detected(home: &Path) -> bool {
    projects(home).is_ok()
}

fn last_update(path: &Path, now: i64) -> io::Result<Option<NaiveDate>> {
    let m = path.symlink_metadata()?;
    if !m.is_file() || is_link(&m) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if m.len() == 0 {
        return Ok(None);
    }
    let stamp = m
        .modified()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .filter(|&s| s <= now)
        .and_then(|s| DateTime::from_timestamp(s, 0))
        .ok_or(io::ErrorKind::InvalidData)?;
    Ok(Some(stamp.with_timezone(&Local).date_naive()))
}

#[derive(Default)]
struct Scan {
    latest: HashMap<Uuid, NaiveDate>,
    partial: bool,
}

impl Scan {
    fn record(&mut self, id: Uuid, path: &Path, now: i64) {
        match last_update(path, now) {
            Ok(Some(day)) => {
                // An older copy may remain after a workspace is moved or renamed.
                self.latest
                    .entry(id)
                    .and_modify(|d| *d = day.max(*d))
                    .or_insert(day);
            }
            Ok(None) => {}
            Err(e) => self.partial |= e.kind() != io::ErrorKind::NotFound,
        }
    }

    fn visit(&mut self, entry: fs::DirEntry, now: i64) {
        let path = entry.path();
        let Some(stem) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| s.len() == 36)
        else {
            return;
        };
        let Ok(id) = Uuid::parse_str(stem) else {
            return;
        };
        match path.extension().and_then(|s| s.to_str()) {
            Some("jsonl" | "txt") => self.record(id, &path, now),
            None if path.extension().is_none() => {
                if directory(&path).is_err() {
                    self.partial = true;
                    return;
                }
                // Modern layout: <uuid>/<uuid>.jsonl. Ignore subagents and backups.
                self.record(id, &path.join(format!("{stem}.jsonl")), now);
            }
            _ => {}
        }
    }

    fn run(
        &mut self,
        home: &Path,
        now: i64,
        project_cap: usize,
        mut budget: usize,
    ) -> io::Result<()> {
        let root = projects(home)?;
        for (index, project) in fs::read_dir(root)?.enumerate() {
            if index >= project_cap {
                self.partial = true;
                break;
            }
            let Ok(project) = project else {
                self.partial = true;
                continue;
            };
            match project.metadata() {
                Ok(m) if m.is_dir() && !is_link(&m) => {}
                // macOS can leave regular files such as .DS_Store among projects.
                Ok(m) if m.is_file() && !is_link(&m) => continue,
                _ => {
                    self.partial = true;
                    continue;
                }
            }
            let root = project.path().join("agent-transcripts");
            let entries = match directory(&root).and_then(|()| fs::read_dir(&root)) {
                Ok(entries) => entries,
                Err(e) => {
                    self.partial |= e.kind() != io::ErrorKind::NotFound;
                    continue;
                }
            };
            for entry in entries {
                if budget == 0 {
                    self.partial = true;
                    return Ok(());
                }
                budget -= 1;
                match entry {
                    Ok(entry) => self.visit(entry, now),
                    Err(_) => self.partial = true,
                }
            }
        }
        Ok(())
    }
}

pub(super) fn collect(home: &Path, today: NaiveDate, now: i64) -> Usage {
    let mut scan = Scan::default();
    if let Err(e) = scan.run(home, now, MAX_PROJECTS, MAX_ENTRIES) {
        scan.partial |= e.kind() != io::ErrorKind::NotFound;
    }
    let history = scan.latest.values().max().map(|latest| History {
        conversations: scan.latest.len() as u64,
        latest: latest.to_string(),
    });
    let mut counts = BTreeMap::new();
    for date in scan.latest.into_values() {
        if (0..7).contains(&(today - date).num_days()) {
            *counts.entry(date).or_insert(0u64) += 1;
        }
    }
    let days = counts
        .into_iter()
        .map(|(date, count)| Day {
            date: date.to_string(),
            tokens: None,
            sessions: Some(count),
        })
        .collect();
    Usage {
        days,
        history,
        partial: scan.partial,
        ..Usage::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use std::time::Duration;

    fn fixture(home: &Path, project: &str, relative: &str, stamp: i64) -> PathBuf {
        let path = home
            .join(".cursor/projects")
            .join(project)
            .join("agent-transcripts")
            .join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, [0xff]).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(stamp as u64))
            .unwrap();
        path
    }

    #[test]
    fn deduplicates_main_transcripts_and_counts_only_latest_day() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        assert!(!detected(home));
        let now = Local.with_ymd_and_hms(2026, 10, 15, 12, 0, 0).unwrap();
        let t = now.timestamp();
        let id = Uuid::new_v4();
        fixture(home, "old", &format!("{id}.txt"), t - 86_400);
        fixture(home, "new", &format!("{id}/{id}.jsonl"), t);
        fixture(
            home,
            "new",
            &format!("{id}/subagents/{}.jsonl", Uuid::new_v4()),
            t,
        );
        fixture(
            home,
            "new",
            &format!("{}.jsonl", Uuid::new_v4()),
            t - 6 * 86_400,
        );
        fixture(
            home,
            "new",
            &format!("{}.txt", Uuid::new_v4()),
            t - 7 * 86_400,
        );
        fixture(home, "new", "other.txt", t);
        assert!(detected(home));
        let usage = collect(home, now.date_naive(), t);
        assert!(!usage.partial);
        assert_eq!(usage.days.len(), 2);
        assert_eq!(usage.days[0].date, "2026-10-09");
        assert_eq!(usage.days[1].date, "2026-10-15");
        assert!(usage
            .days
            .iter()
            .all(|d| d.sessions == Some(1) && d.tokens.is_none()));
        assert!(usage.limits.is_empty());
        let history = usage.history.unwrap();
        assert_eq!(history.conversations, 3);
        assert_eq!(history.latest, "2026-10-15");
        let later = now + chrono::Duration::days(10);
        let old = collect(home, later.date_naive(), later.timestamp());
        assert!(old.days.is_empty());
        assert!(!old.partial);
        assert_eq!(old.history.unwrap().conversations, 3);
    }

    #[test]
    fn bounds_metadata_scans_and_rejects_future_timestamps() {
        let dir = tempfile::tempdir().unwrap();
        let now = Local::now();
        let t = now.timestamp();
        for project in ["one", "two"] {
            fixture(dir.path(), project, &format!("{}.txt", Uuid::new_v4()), t);
        }
        for (cap, budget) in [(1, MAX_ENTRIES), (MAX_PROJECTS, 1)] {
            let mut scan = Scan::default();
            scan.run(dir.path(), t, cap, budget).unwrap();
            assert!(scan.partial);
            assert_eq!(scan.latest.len(), 1);
        }
        let result = collect(dir.path(), now.date_naive(), t - 1);
        assert!(result.partial);
        assert!(result.history.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn skips_linked_transcripts_and_directories() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let now = Local::now();
        let id = Uuid::new_v4();
        let source = fixture(
            other.path(),
            "other",
            &format!("{id}.jsonl"),
            now.timestamp(),
        );
        let root = dir.path().join(".cursor/projects/one/agent-transcripts");
        fs::create_dir_all(&root).unwrap();
        symlink(&source, root.join(format!("{id}.txt"))).unwrap();
        symlink(source.parent().unwrap(), root.join(id.to_string())).unwrap();
        let result = collect(dir.path(), now.date_naive(), now.timestamp());
        assert!(result.partial);
        assert!(result.history.is_none());
    }
}
