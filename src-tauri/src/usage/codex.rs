//! Opt-in, bounded estimates from recent Codex token_count events only.
use super::{Day, Limit, Usage};
use chrono::{DateTime, Days, Local, NaiveDate};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const MAX_ENTRIES: usize = 1024;
const MAX_FILES: usize = 256;
const MAX_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_LINES: usize = 1_000_000;
const MAX_LINE_BYTES: u64 = 32 * 1024;

#[derive(Deserialize)]
struct Event<'a> {
    timestamp: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(borrow)]
    payload: Payload<'a>,
}

#[derive(Deserialize)]
struct Payload<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    info: Option<Info>,
    #[serde(borrow, alias = "rate_limit")]
    rate_limits: Option<Snapshot<'a>>,
}

#[derive(Deserialize)]
struct Info {
    total_token_usage: Option<Total>,
}

#[derive(Deserialize)]
struct Total {
    total_tokens: u64,
}

#[derive(Deserialize)]
struct Snapshot<'a> {
    #[serde(borrow)]
    limit_id: Option<&'a str>,
    primary: Option<Window>,
    secondary: Option<Window>,
}

#[derive(Deserialize)]
struct Window {
    window_minutes: Option<u32>,
    used_percent: Option<f64>,
    resets_at: Option<i64>,
}

#[derive(Default)]
struct Stats {
    days: BTreeMap<NaiveDate, (u64, u64)>,
    windows: [Option<Limit>; 2],
    partial: bool,
    lines: usize,
}

impl Stats {
    fn limits(&mut self, snapshot: Snapshot<'_>, observed_at: i64) {
        // Older Codex events omit the default bucket ID.
        if !matches!(snapshot.limit_id, None | Some("codex")) {
            return;
        }
        for (slot, window) in self
            .windows
            .iter_mut()
            .zip([snapshot.primary, snapshot.secondary])
        {
            let Some(w) = window else { continue };
            let (Some(minutes), Some(used_percent), Some(resets_at)) =
                (w.window_minutes, w.used_percent, w.resets_at)
            else {
                continue;
            };
            if minutes == 0
                || minutes > 525_600
                || !(0.0..=100.0).contains(&used_percent)
                || resets_at <= observed_at
                || resets_at - observed_at > i64::from(minutes) * 60
            {
                self.partial = true;
                continue;
            }
            if slot
                .as_ref()
                .is_none_or(|old| observed_at >= old.observed_at)
            {
                *slot = Some(Limit {
                    minutes,
                    used_percent,
                    resets_at,
                    observed_at,
                });
            }
        }
    }
}

// No recursion or following directory links. The date is the file's local creation day.
fn entries(root: &Path, day: NaiveDate) -> io::Result<fs::ReadDir> {
    let mut dir = PathBuf::new();
    let date = day.format("%Y/%m/%d").to_string();
    for part in [root, Path::new("sessions")]
        .into_iter()
        .chain(date.split('/').map(Path::new))
    {
        dir.push(part);
        let meta = fs::symlink_metadata(&dir)?;
        if !meta.is_dir() || crate::store::is_link(&meta) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    fs::read_dir(dir)
}

fn files(root: &Path, today: NaiveDate, partial: &mut bool) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut seen = 0;
    'days: for offset in 0..7 {
        let Some(day) = today.checked_sub_days(Days::new(offset)) else {
            break;
        };
        let entries = match entries(root, day) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => {
                *partial = true;
                continue;
            }
        };
        for entry in entries {
            if seen == MAX_ENTRIES {
                *partial = true;
                break 'days;
            }
            seen += 1;
            let Ok(entry) = entry else {
                *partial = true;
                continue;
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.starts_with("rollout-") || !name.ends_with(".jsonl") {
                continue;
            }
            match entry.metadata() {
                Ok(m) if m.is_file() && !crate::store::is_link(&m) => {
                    files.push((m.modified().ok(), entry.path()));
                }
                _ => *partial = true,
            }
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    *partial |= files.len() > MAX_FILES;
    files
        .into_iter()
        .take(MAX_FILES)
        .map(|(_, path)| path)
        .collect()
}

fn scan(
    path: &Path,
    today: NaiveDate,
    now: i64,
    remaining: &mut u64,
    stats: &mut Stats,
) -> io::Result<()> {
    let mut opts = fs::OpenOptions::new();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = opts.read(true).open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let bytes = meta.len().min(MAX_FILE_BYTES).min(*remaining);
    *remaining -= bytes;
    let clipped = bytes < meta.len();
    if clipped {
        stats.partial = true;
        file.seek(SeekFrom::Start(meta.len() - bytes))?;
    }
    let mut reader = BufReader::with_capacity(128 * 1024, file.take(bytes));
    if clipped {
        reader.skip_until(b'\n')?;
    }
    // A partial file's first cumulative sample is a baseline, never a daily total.
    let mut previous = (!clipped).then_some(0u64);
    let mut counted = [false; 7];
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = reader
            .by_ref()
            .take(MAX_LINE_BYTES + 1)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if stats.lines == MAX_LINES {
            stats.partial = true;
            break;
        }
        stats.lines += 1;
        if n as u64 > MAX_LINE_BYTES && !line.ends_with(b"\n") {
            reader.skip_until(b'\n')?;
        }
        // Check just the event header before decoding. Long chat/tool entries
        // do not signal a truncated usage sample.
        let head = &line[..line.len().min(512)];
        if !head.windows(13).any(|w| w == br#""token_count""#)
            || !head.windows(11).any(|w| w == br#""event_msg""#)
        {
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Event>(&line) else {
            stats.partial = true;
            continue;
        };
        if event.kind != "event_msg" || event.payload.kind != "token_count" {
            continue;
        }
        let Ok(time) = DateTime::parse_from_rfc3339(event.timestamp) else {
            stats.partial = true;
            continue;
        };
        let timestamp = time.timestamp();
        if !(1..=now).contains(&timestamp) {
            stats.partial = true;
            continue;
        }
        let day = time.with_timezone(&Local).date_naive();
        let offset = today.signed_duration_since(day).num_days();
        if (0..7).contains(&offset) {
            if let Some(snapshot) = event.payload.rate_limits {
                stats.limits(snapshot, timestamp);
            }
        }
        let Some(info) = event.payload.info else {
            continue;
        };
        let Some(total) = info.total_token_usage.map(|t| t.total_tokens) else {
            stats.partial = true;
            continue;
        };
        let baseline = previous.unwrap_or(total);
        if total < baseline {
            stats.partial = true;
            continue;
        }
        previous = Some(total);
        let delta = total - baseline;
        if delta == 0 || !(0..7).contains(&offset) {
            continue;
        }
        let (tokens, sessions) = stats.days.entry(day).or_default();
        let Some(sum) = tokens.checked_add(delta) else {
            stats.partial = true;
            continue;
        };
        *tokens = sum;
        if !std::mem::replace(&mut counted[offset as usize], true) {
            *sessions += 1;
        }
    }
    Ok(())
}

pub(super) fn collect(root: &Path, today: NaiveDate, now: i64) -> Usage {
    let mut stats = Stats::default();
    let mut remaining = MAX_BYTES;
    for path in files(root, today, &mut stats.partial) {
        if remaining == 0 || stats.lines == MAX_LINES {
            stats.partial = true;
            break;
        }
        if scan(&path, today, now, &mut remaining, &mut stats).is_err() {
            stats.partial = true;
        }
    }
    Usage {
        days: stats
            .days
            .into_iter()
            .map(|(date, (tokens, sessions))| Day {
                date: date.to_string(),
                tokens: Some(tokens),
                sessions: Some(sessions),
            })
            .collect(),
        limits: stats
            .windows
            .into_iter()
            .flatten()
            .filter(|w| w.resets_at > now)
            .collect(),
        partial: stats.partial,
        history: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::{json, Value};

    fn fixture() -> (tempfile::TempDir, PathBuf, DateTime<Local>) {
        let dir = tempfile::tempdir().unwrap();
        let time = Local
            .with_ymd_and_hms(2026, 2, 11, 12, 0, 0)
            .single()
            .unwrap();
        let path = dir
            .path()
            .join(time.format("sessions/%Y/%m/%d").to_string());
        fs::create_dir_all(&path).unwrap();
        (dir, path, time)
    }

    fn event(time: DateTime<Local>, tokens: Option<u64>, limits: Value) -> String {
        let info = tokens.map(|t| json!({"total_token_usage": {"total_tokens": t}}));
        format!(
            "{}\n",
            json!({
                "timestamp": time.to_utc().to_rfc3339(), "type": "event_msg",
                "payload": {"type":"token_count", "info":info, "rate_limits":limits}
            })
        )
    }

    #[test]
    fn deltas_and_sessions_are_counted_once_per_local_day() {
        let (dir, path, time) = fixture();
        let day = time.date_naive();
        let before = time - chrono::Duration::days(1);
        let earlier = dir
            .path()
            .join(before.format("sessions/%Y/%m/%d").to_string());
        fs::create_dir_all(&earlier).unwrap();
        let lines = [
            event(before, Some(300), Value::Null),
            event(time, None, Value::Null),
            event(time, Some(300), Value::Null),
            event(time, Some(380), Value::Null),
            event(time, Some(390), Value::Null),
        ];
        fs::write(earlier.join("rollout-a.jsonl"), lines.concat()).unwrap();
        let other = event(time, Some(10), Value::Null);
        fs::write(path.join("rollout-b.jsonl"), &other).unwrap();
        fs::write(path.join("ignored.jsonl"), &other).unwrap();
        let result = collect(dir.path(), day, time.timestamp());
        assert!(!result.partial);
        assert_eq!(result.days.len(), 2);
        assert_eq!(result.days[0].tokens, Some(300));
        assert_eq!(result.days[1].date, day.to_string());
        assert_eq!(result.days[1].sessions, Some(2));
        assert_eq!(result.days[1].tokens, Some(100));
    }

    #[test]
    fn windows_are_independent_and_null_usage_is_not_zero() {
        let (dir, path, time) = fixture();
        let now = time.timestamp();
        let old = time - chrono::Duration::seconds(60);
        let previous = json!({
            "limit_id":"codex",
            "primary":{"used_percent":10.0, "window_minutes":300, "resets_at":now+600},
            "secondary":{"used_percent":5.5, "window_minutes":10080, "resets_at":now+900}
        });
        let current = json!({
            "limit_id":"codex",
            "primary":{"used_percent":25.0, "window_minutes":300, "resets_at":now+600}
        });
        let unrelated = json!({
            "limit_id":"other",
            "primary":{"used_percent":99.0, "window_minutes":300, "resets_at":now+600}
        });
        let lines = [
            event(time, None, current),
            event(old, None, previous),
            event(time, None, unrelated),
        ];
        fs::write(path.join("rollout-a.jsonl"), lines.concat()).unwrap();
        let result = collect(dir.path(), time.date_naive(), now);
        assert!(result.days.is_empty());
        assert_eq!(result.limits.len(), 2);
        assert_eq!(result.limits[0].used_percent, 25.0);
        assert_eq!(result.limits[1].used_percent, 5.5);
        let later = collect(dir.path(), time.date_naive(), now + 600);
        assert_eq!(later.limits.len(), 1);
        assert_eq!(later.limits[0].minutes, 10080);
    }

    #[test]
    fn oversize_and_partial_lines_do_not_break_the_next_record() {
        let (dir, path, time) = fixture();
        let item = event(time, Some(25), Value::Null);
        let text = format!(
            "{}\n{}\n{}",
            "x".repeat(MAX_LINE_BYTES as usize + 1),
            r#"{"type":"event_msg","payload":{"type":"token_count""#,
            item
        );
        fs::write(path.join("rollout-a.jsonl"), text).unwrap();
        let result = collect(dir.path(), time.date_naive(), time.timestamp());
        assert!(result.partial);
        assert_eq!(result.days[0].tokens, Some(25));
    }

    #[test]
    fn clipped_tail_keeps_only_known_deltas() {
        let (_dir, path, time) = fixture();
        let file = path.join("rollout-a.jsonl");
        let head = event(time, Some(700), Value::Null);
        let tail = event(time, Some(820), Value::Null) + &event(time, Some(900), Value::Null);
        let mut remaining = tail.len() as u64 + 5;
        fs::write(&file, head + &tail).unwrap();
        let mut stats = Stats::default();
        scan(
            &file,
            time.date_naive(),
            time.timestamp(),
            &mut remaining,
            &mut stats,
        )
        .unwrap();
        assert!(stats.partial);
        assert_eq!(stats.days[&time.date_naive()], (80, 1));
    }

    #[cfg(unix)]
    #[test]
    fn file_and_dated_folder_links_are_skipped() {
        use std::os::unix::fs::symlink;
        let (dir, path, time) = fixture();
        let file = dir.path().join("rollout-elsewhere.jsonl");
        fs::write(&file, event(time, Some(20), Value::Null)).unwrap();
        symlink(&file, path.join("rollout-link.jsonl")).unwrap();
        symlink(dir.path(), path.parent().unwrap().join("10")).unwrap();
        let result = collect(dir.path(), time.date_naive(), time.timestamp());
        assert!(result.partial);
        assert!(result.days.is_empty());
    }
}
