//! Read the Grok Build TUI's per-turn usage ledgers. The desktop editor and
//! Grok Bot are separate clients. Neither context size nor tokens imply quota.
//! Schema: xai-org/grok-build, xai-grok-shell/src/session/usage_file.rs.
use super::{Day, Usage};
use chrono::{DateTime, Local, NaiveDate};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

const MAX_ENTRIES: usize = 4096;
const MAX_FILES: usize = 256;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TURNS: usize = 100_000;

#[derive(Deserialize)]
struct Ledger<'a> {
    #[serde(borrow)]
    turns: Vec<Turn<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Turn<'a> {
    turn_number: u32,
    ended_at: &'a str,
    total_tokens: u64,
    #[serde(default)]
    usage_is_incomplete: bool,
}

fn directory(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !crate::store::is_link(&m))
}

pub(super) fn detected(home: &Path) -> bool {
    let grok = home.join(".grok");
    // The official installer symlinks the executable. Check presence only.
    directory(&grok)
        && (directory(&grok.join("sessions"))
            || (directory(&grok.join("bin")) && grok.join("bin/grok").is_file()))
}

// Visit exactly sessions/<encoded working directory>/<session>/usage.json.
// Ignore summary.json, signals.json, conversation logs and all other files.
fn files(root: &Path, today: NaiveDate, partial: &mut bool) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut budget = MAX_ENTRIES;
    let mut dirs = vec![(root.to_owned(), 0)];
    'dirs: while let Some((dir, depth)) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            *partial = true;
            continue;
        };
        for entry in entries {
            if budget == 0 {
                *partial = true;
                break 'dirs;
            }
            budget -= 1;
            let Ok(entry) = entry else {
                *partial = true;
                continue;
            };
            if !directory(&entry.path()) {
                continue;
            }
            if depth == 0 {
                dirs.push((entry.path(), 1));
                continue;
            }
            let path = entry.path().join("usage.json");
            let meta = match path.symlink_metadata() {
                Ok(m) if m.is_file() && !crate::store::is_link(&m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                _ => {
                    *partial = true;
                    continue;
                }
            };
            let Ok(modified) = meta.modified().map(DateTime::<Local>::from) else {
                *partial = true;
                continue;
            };
            if today
                .signed_duration_since(modified.date_naive())
                .num_days()
                < 7
            {
                paths.push((modified, path));
            }
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    *partial |= paths.len() > MAX_FILES;
    paths
        .into_iter()
        .take(MAX_FILES)
        .map(|(_, path)| path)
        .collect()
}

fn read(path: &Path, budget: &mut u64) -> io::Result<Vec<u8>> {
    let mut opts = fs::OpenOptions::new();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.read(true).open(path)?;
    let meta = file.metadata()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES.min(*budget) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    *budget -= meta.len();
    let mut bytes = Vec::new();
    file.take(meta.len()).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn collect(home: &Path, today: NaiveDate, now: i64) -> Usage {
    let mut usage = Usage::default();
    let grok = home.join(".grok");
    let sessions = grok.join("sessions");
    if !directory(&grok) || !directory(&sessions) {
        return usage;
    }
    let mut days = BTreeMap::<NaiveDate, (u64, u64)>::new();
    let mut seen = HashSet::new();
    let mut budget = MAX_BYTES;
    'files: for path in files(&sessions, today, &mut usage.partial) {
        let Ok(bytes) = read(&path, &mut budget) else {
            usage.partial = true;
            continue;
        };
        let Ok(ledger) = serde_json::from_slice::<Ledger>(&bytes) else {
            usage.partial = true;
            continue;
        };
        let mut counted = [false; 7];
        for turn in ledger.turns {
            if seen.len() >= MAX_TURNS {
                usage.partial = true;
                break 'files;
            }
            let Ok(stamp) = DateTime::parse_from_rfc3339(turn.ended_at) else {
                usage.partial = true;
                continue;
            };
            let day = stamp.with_timezone(&Local).date_naive();
            let age = today.signed_duration_since(day).num_days();
            if !(0..7).contains(&age) || !(1..=now).contains(&stamp.timestamp()) {
                continue;
            }
            usage.partial |= turn.usage_is_incomplete;
            // A fork can copy the entire parent ledger. Count an identical
            // turn once, without retaining session, model or project names.
            if !seen.insert((stamp, turn.turn_number, turn.total_tokens)) {
                usage.partial = true;
                continue;
            }
            let (tokens, sessions) = days.entry(day).or_default();
            let Some(total) = tokens.checked_add(turn.total_tokens) else {
                usage.partial = true;
                continue;
            };
            *tokens = total;
            if !counted[age as usize] {
                counted[age as usize] = true;
                *sessions += 1;
            }
        }
    }
    usage.days = days
        .into_iter()
        .map(|(date, (tokens, sessions))| Day {
            date: date.to_string(),
            tokens: Some(tokens),
            sessions: Some(sessions),
        })
        .collect();
    usage
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use serde_json::json;

    fn session(home: &Path, id: &str) -> PathBuf {
        let dir = home.join(".grok/sessions/project").join(id);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_counts_recent_turns_once_and_preserves_missing_limits() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        assert!(!detected(home));
        let now = Local::now();
        let turn = |n, at: DateTime<Local>, tokens| json!({"turnNumber":n,"endedAt":at.to_rfc3339(),"totalTokens":tokens});
        let one = turn(1, now, 24);
        let ledger = json!({
            "session":{"totalTokens":9000},
            "turns":[
                one.clone(), turn(2, now, 26),
                turn(3, now - Duration::days(9), 908),
                turn(4, now + Duration::days(1), 102)
            ]
        });
        fs::write(session(home, "a").join("usage.json"), ledger.to_string()).unwrap();
        assert!(detected(home));
        let result = collect(home, now.date_naive(), now.timestamp());
        assert!(!result.partial);
        assert_eq!(result.days.len(), 1);
        assert_eq!(result.days[0].tokens, Some(50));
        assert_eq!(result.days[0].sessions, Some(1));
        assert!(result.limits.is_empty());
        let fork = json!({"turns":[one, turn(5, now, 10)]});
        fs::write(session(home, "b").join("usage.json"), fork.to_string()).unwrap();
        let result = collect(home, now.date_naive(), now.timestamp());
        assert!(result.partial);
        assert_eq!(result.days[0].tokens, Some(60));
        assert_eq!(result.days[0].sessions, Some(2));
    }

    #[test]
    fn no_fallback_to_unrelated_files_or_oversized_ledgers() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = session(tmp.path(), "a");
        let now = Local::now();
        fs::write(dir.join("signals.json"), r#"{"contextTokensUsed":1200}"#).unwrap();
        let result = collect(tmp.path(), now.date_naive(), now.timestamp());
        assert!(result.days.is_empty());
        assert!(!result.partial);
        let path = dir.join("usage.json");
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        let result = collect(tmp.path(), now.date_naive(), now.timestamp());
        assert!(result.days.is_empty());
        assert!(result.partial);
        fs::write(path, r#"{"turns":[{"totalTokens":-1}]}"#).unwrap();
        assert!(collect(tmp.path(), now.date_naive(), now.timestamp()).partial);
    }

    #[cfg(unix)]
    #[test]
    fn skips_linked_ledgers_and_parent_directories() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let now = Local::now();
        let ledger =
            json!({"turns":[{"turnNumber":1,"endedAt":now.to_rfc3339(),"totalTokens":99}]});
        let source = session(other.path(), "foreign").join("usage.json");
        fs::write(&source, ledger.to_string()).unwrap();
        let dir = session(tmp.path(), "own");
        symlink(&source, dir.join("usage.json")).unwrap();
        symlink(
            source.parent().unwrap(),
            dir.parent().unwrap().join("linked"),
        )
        .unwrap();
        let result = collect(tmp.path(), now.date_naive(), now.timestamp());
        assert!(result.days.is_empty());
        assert!(result.partial);
    }
}
