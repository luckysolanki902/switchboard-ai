//! Fallback when no cached activity is available. Never deserialize chat bodies or identifiers.
use super::{Day, Usage};
use chrono::{DateTime, Local, NaiveDate};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const MAX_ENTRIES: usize = 1024;
const MAX_FILES: usize = 64;
const MAX_LINE: u64 = 128 * 1024;

#[derive(Deserialize)]
enum Kind {
    #[serde(rename = "assistant")]
    Assistant,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Event<'a> {
    #[serde(rename = "type")]
    kind: Kind,
    timestamp: &'a str,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    usage: Counts,
}

#[derive(Deserialize)]
struct Counts {
    input_tokens: u64,
    output_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
}

fn directory(path: &Path) -> io::Result<fs::ReadDir> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || crate::store::is_link(&meta) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    fs::read_dir(path)
}

// Visit only projects/<folder>/*.jsonl. Prefer recent files when budgets are exhausted.
fn files(root: &Path, today: NaiveDate) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut inspected = 0;
    'projects: for project in directory(&root.join("projects"))?
        .take(MAX_ENTRIES)
        .flatten()
    {
        inspected += 1;
        let Ok(entries) = directory(&project.path()) else {
            continue;
        };
        for entry in entries {
            if inspected >= MAX_ENTRIES {
                break 'projects;
            }
            inspected += 1;
            let Ok(entry) = entry else { continue };
            if entry.path().extension().is_none_or(|ext| ext != "jsonl") {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() || crate::store::is_link(&meta) {
                continue;
            }
            let Ok(modified) = meta.modified().map(DateTime::<Local>::from) else {
                continue;
            };
            if today
                .signed_duration_since(modified.date_naive())
                .num_days()
                < 7
            {
                files.push((modified, entry.path()));
            }
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    Ok(files
        .into_iter()
        .take(MAX_FILES)
        .map(|(_, path)| path)
        .collect())
}

struct Estimate {
    bytes: u64,
    lines: usize,
    days: BTreeMap<NaiveDate, (u64, u64)>,
}

impl Estimate {
    fn scan(&mut self, path: &Path, today: NaiveDate, now: i64) -> io::Result<()> {
        let mut opts = fs::OpenOptions::new();
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let mut file = opts.read(true).open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Ok(());
        }
        let bytes = meta.len().min(128 * 1024 * 1024).min(self.bytes);
        self.bytes -= bytes;
        file.seek(SeekFrom::Start(meta.len() - bytes))?;
        let mut reader = BufReader::with_capacity(128 * 1024, file.take(bytes));
        if bytes < meta.len() {
            reader.skip_until(b'\n')?;
        }

        let mut seen = [false; 7];
        let mut previous = None;
        let mut line = Vec::new();
        while self.lines > 0 {
            line.clear();
            let n = reader
                .by_ref()
                .take(MAX_LINE + 1)
                .read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            self.lines -= 1;
            if n as u64 > MAX_LINE {
                if !line.ends_with(b"\n") {
                    reader.skip_until(b'\n')?;
                }
                continue;
            }
            let Ok(event) = serde_json::from_slice::<Event>(&line) else {
                continue;
            };
            if !matches!(event.kind, Kind::Assistant) {
                continue;
            }
            let Ok(time) = DateTime::parse_from_rfc3339(event.timestamp) else {
                continue;
            };
            if !(1..=now).contains(&time.timestamp()) {
                continue;
            }
            let date = time.with_timezone(&Local).date_naive();
            let offset = today.signed_duration_since(date).num_days();
            if !(0..7).contains(&offset) {
                continue;
            }
            let c = event.message.usage;
            let inputs = [
                c.input_tokens,
                c.cache_creation_input_tokens,
                c.cache_read_input_tokens,
            ];
            let Some(sum) = inputs
                .into_iter()
                .try_fold(c.output_tokens, u64::checked_add)
            else {
                continue;
            };
            let mut delta = sum;
            // Approximate streamed updates by their counters and timing, without retaining IDs.
            if let Some((day, at, prior_inputs, output)) = previous {
                if date == day
                    && inputs == prior_inputs
                    && (0..=5000).contains(&(time.timestamp_millis() - at))
                {
                    delta = c.output_tokens.saturating_sub(output);
                    if delta == 0 {
                        continue;
                    }
                }
            }
            previous = Some((date, time.timestamp_millis(), inputs, c.output_tokens));
            let (tokens, sessions) = self.days.entry(date).or_default();
            let Some(total) = tokens.checked_add(delta) else {
                continue;
            };
            *tokens = total;
            if !seen[offset as usize] {
                *sessions += 1;
                seen[offset as usize] = true;
            }
        }
        Ok(())
    }
}

pub(super) fn fill(root: &Path, today: NaiveDate, now: i64, usage: &mut Usage) {
    let paths = match files(root, today) {
        Ok(files) => files,
        Err(e) => {
            usage.partial |= e.kind() != io::ErrorKind::NotFound;
            return;
        }
    };
    usage.partial |= !paths.is_empty();
    let mut estimate = Estimate {
        bytes: 512 * 1024 * 1024,
        lines: 500_000,
        days: BTreeMap::new(),
    };
    for path in paths {
        if estimate.bytes == 0 || estimate.lines == 0 {
            break;
        }
        let _ = estimate.scan(&path, today, now);
    }
    usage.days = estimate
        .days
        .into_iter()
        .map(|(day, (tokens, sessions))| Day {
            date: day.to_string(),
            tokens: Some(tokens),
            sessions: Some(sessions),
        })
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn row(time: DateTime<Local>, output: u64) -> String {
        serde_json::json!({"type":"assistant","timestamp":time.to_rfc3339(),
            "message":{"content":"discard me","usage":{"input_tokens":8,"output_tokens":output,
            "cache_read_input_tokens":3,"cache_creation_input_tokens":2}}})
        .to_string()
            + "\n"
    }

    #[test]
    fn estimates_recent_session_days_and_deduplicates_nearby_updates() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("projects/sample");
        fs::create_dir_all(&project).unwrap();
        let now = Local::now();
        let time = now
            .date_naive()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_local_timezone(Local)
            .unwrap()
            - Duration::days(1);
        let item = row(time, 2);
        fs::write(
            project.join("a.jsonl"),
            "x".repeat(MAX_LINE as usize + 1)
                + "\n"
                + &item
                + &item
                + &row(time + Duration::seconds(1), 6)
                + &row(time - Duration::days(1), 5)
                + &row(time - Duration::days(8), 21)
                + &row(now + Duration::seconds(45), 8),
        )
        .unwrap();
        fs::write(project.join("b.jsonl"), &item).unwrap();
        fs::write(
            project.join("other.jsonl"),
            item.replace("assistant", "user"),
        )
        .unwrap();
        let u = super::super::collect(temp.path(), now.date_naive(), now.timestamp());
        assert!(u.partial);
        assert_eq!(u.days.len(), 2);
        assert_eq!((u.days[0].tokens, u.days[0].sessions), (Some(18), Some(1)));
        assert_eq!((u.days[1].tokens, u.days[1].sessions), (Some(34), Some(2)));
        assert!(!serde_json::to_string(&u).unwrap().contains("discard me"));
        let cache = serde_json::json!({"dailyActivity":[{"date":now.date_naive().to_string(),"sessionCount":7}]});
        fs::write(temp.path().join("stats-cache.json"), cache.to_string()).unwrap();
        let cached = super::super::collect(temp.path(), now.date_naive(), now.timestamp());
        assert_eq!(cached.days.len(), 1);
        assert_eq!(cached.days[0].sessions, Some(7));
    }

    #[cfg(unix)]
    #[test]
    fn skips_linked_files_and_project_folders() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("projects/sample");
        fs::create_dir_all(&project).unwrap();
        let now = Local::now();
        let file = temp.path().join("data.jsonl");
        fs::write(&file, row(now, 2)).unwrap();
        symlink(&file, project.join("linked.jsonl")).unwrap();
        symlink(temp.path(), project.parent().unwrap().join("elsewhere")).unwrap();
        let u = super::super::collect(temp.path(), now.date_naive(), now.timestamp());
        assert!(u.days.is_empty());
    }
}
