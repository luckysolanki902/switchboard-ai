//! Count local conversations by their most recent transcript modification day.
//! Google's documented paths: https://antigravity.google/docs/hooks/
//! Only filesystem metadata is needed. Never open transcripts or databases.
use super::{Day, Usage};
use crate::store::is_link;
use chrono::{Local, NaiveDate};
use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use uuid::Uuid;

const SURFACES: [&str; 3] = ["antigravity", "antigravity-ide", "antigravity-cli"];
const MAX_ENTRIES: usize = 2048;

fn directory(base: &Path, parts: &[&str]) -> io::Result<PathBuf> {
    let mut path = base.to_owned();
    for part in parts {
        path.push(part);
        let meta = path.symlink_metadata()?;
        if is_link(&meta) || !meta.is_dir() {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(path)
}

pub(super) fn detected(home: &Path) -> bool {
    #[cfg(target_os = "macos")]
    for base in [Path::new("/"), home] {
        for name in ["Antigravity.app", "Antigravity IDE.app"] {
            if directory(base, &["Applications", name, "Contents"]).is_ok() {
                return true;
            }
        }
    }
    SURFACES
        .iter()
        .any(|surface| directory(home, &[".gemini", surface, "brain"]).is_ok())
}

fn transcript_date(root: &Path, name: &str, now: i64) -> io::Result<NaiveDate> {
    let logs = directory(root, &[name, ".system_generated", "logs"])?;
    let meta = logs.join("transcript.jsonl").symlink_metadata()?;
    if !meta.is_file() || is_link(&meta) || meta.len() == 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let seconds = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .filter(|t| *t <= now)
        .ok_or(io::ErrorKind::InvalidData)?;
    let timestamp =
        chrono::DateTime::from_timestamp(seconds, 0).ok_or(io::ErrorKind::InvalidData)?;
    Ok(timestamp.with_timezone(&Local).date_naive())
}

pub(super) fn collect(home: &Path, today: NaiveDate, now: i64) -> Usage {
    let mut result = Usage::default();
    let mut latest = HashMap::<Uuid, NaiveDate>::new();
    for surface in SURFACES {
        let root = match directory(home, &[".gemini", surface, "brain"]) {
            Ok(path) => path,
            Err(e) => {
                result.partial |= e.kind() != io::ErrorKind::NotFound;
                continue;
            }
        };
        let Ok(entries) = fs::read_dir(&root) else {
            result.partial = true;
            continue;
        };
        for (index, entry) in entries.enumerate() {
            if index >= MAX_ENTRIES {
                result.partial = true;
                break;
            }
            let Ok(entry) = entry else {
                result.partial = true;
                continue;
            };
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|s| s.len() == 36) else {
                continue;
            };
            let Ok(id) = Uuid::parse_str(name) else {
                continue;
            };
            match transcript_date(&root, name, now) {
                Ok(date) => {
                    latest
                        .entry(id)
                        .and_modify(|day| *day = date.max(*day))
                        .or_insert(date);
                }

                // Older conversations may predate transcript logging.
                Err(e) => result.partial |= e.kind() != io::ErrorKind::NotFound,
            }
        }
    }
    if let Some(date) = latest.values().max() {
        result.history = Some(super::History {
            conversations: latest.len() as u64,
            latest: date.to_string(),
        });
    }
    let mut counts = BTreeMap::new();
    for date in latest
        .into_values()
        .filter(|d| (0..7).contains(&(today - *d).num_days()))
    {
        *counts.entry(date).or_insert(0u64) += 1;
    }
    result.days = counts
        .into_iter()
        .map(|(date, count)| Day {
            date: date.to_string(),
            tokens: None,
            sessions: Some(count),
        })
        .collect();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn fixture(home: &Path, surface: &str, id: &str, stamp: i64) -> PathBuf {
        let logs = home
            .join(".gemini")
            .join(surface)
            .join("brain")
            .join(id)
            .join(".system_generated/logs");
        fs::create_dir_all(&logs).unwrap();
        let path = logs.join("transcript.jsonl");
        fs::write(&path, b"opaque").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(stamp as u64))
            .unwrap();
        path
    }

    #[test]
    fn counts_latest_local_day_once_across_products_without_guessing_usage() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let now = Local.with_ymd_and_hms(2026, 10, 15, 12, 0, 0).unwrap();
        let t = now.timestamp();
        let id = Uuid::new_v4().to_string();
        let other = || Uuid::new_v4().to_string();
        fixture(home, SURFACES[0], &id, t - 86400);
        fixture(home, SURFACES[1], &id, t);
        fixture(home, SURFACES[2], &other(), t - 6 * 86400);
        fixture(home, SURFACES[0], &other(), t - 7 * 86400);
        fixture(home, SURFACES[0], "unrelated", t);
        assert!(detected(home));
        let usage = collect(home, now.date_naive(), t);
        assert_eq!(usage.days.len(), 2);
        assert_eq!(usage.days[0].date, "2026-10-09");
        assert_eq!(usage.days[1].date, "2026-10-15");
        assert!(usage
            .days
            .iter()
            .all(|d| d.sessions == Some(1) && d.tokens.is_none()));
        assert!(usage.limits.is_empty());
        assert!(!usage.partial);
        fixture(home, SURFACES[0], &other(), t + 20);
        let usage = collect(home, now.date_naive(), t);
        assert!(usage.partial);
        assert_eq!(usage.days[1].sessions, Some(1));
    }

    #[cfg(unix)]
    #[test]
    fn skips_linked_logs_and_transcripts() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let now = Local::now();
        let stamp = now.timestamp();
        let make = || fixture(home, SURFACES[0], &Uuid::new_v4().to_string(), stamp);
        let target = fixture(home, "other", "other", stamp);
        let file = make();
        fs::remove_file(&file).unwrap();
        symlink(&target, file).unwrap();
        let logs = make().parent().unwrap().to_owned();
        fs::remove_dir_all(&logs).unwrap();
        symlink(target.parent().unwrap(), logs).unwrap();
        let usage = collect(home, now.date_naive(), stamp);
        assert!(usage.partial);
        assert!(usage.days.is_empty());
    }
}
