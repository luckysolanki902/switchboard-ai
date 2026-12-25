//! Optional Claude Code aggregates. Never derive subscription limits from token counts.
mod events;

use super::{Day, Limit, Usage};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::Path,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cache {
    last_computed_date: Option<String>,
    #[serde(default)]
    daily_activity: Vec<Activity>,
    #[serde(default)]
    daily_model_tokens: Vec<Tokens>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Activity {
    date: String,
    session_count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tokens {
    date: String,
    tokens_by_model: BTreeMap<String, u64>,
}

// An opt-in snapshot containing only the two documented Claude Code rate windows.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    pub(super) observed_at: i64,
    pub(super) rate_limits: Windows,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Windows {
    pub(super) five_hour: Option<Window>,
    pub(super) seven_day: Option<Window>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Window {
    pub(super) used_percentage: f64,
    pub(super) resets_at: i64,
}

pub(super) fn read_json<T: serde::de::DeserializeOwned>(path: &Path, cap: u64) -> io::Result<T> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || crate::store::is_link(&meta) || meta.len() > cap {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut opts = fs::OpenOptions::new();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.read(true).open(path)?;
    let mut bytes = Vec::new();
    file.take(cap + 1).read_to_end(&mut bytes)?;
    if bytes.len() > cap as usize {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn recent(date: &str, today: NaiveDate) -> bool {
    NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok_and(|day| {
        day.to_string() == date && (0..7).contains(&today.signed_duration_since(day).num_days())
    })
}

fn activity(cache: Cache, today: NaiveDate, usage: &mut Usage) {
    let mut days = BTreeMap::new();
    for row in cache.daily_activity {
        if recent(&row.date, today) {
            let daily = days.entry(row.date).or_insert((None, None));
            daily.0 = Some(row.session_count);
        }
    }
    for row in cache.daily_model_tokens {
        if !recent(&row.date, today) || row.tokens_by_model.is_empty() {
            continue;
        }
        let Some(sum) = row
            .tokens_by_model
            .into_values()
            .try_fold(0u64, u64::checked_add)
        else {
            usage.partial = true;
            continue;
        };
        days.entry(row.date).or_default().1 = Some(sum);
    }
    usage.partial |=
        !days.is_empty() && cache.last_computed_date.as_deref() != Some(today.to_string().as_str());
    usage.days = days
        .into_iter()
        .map(|(date, (sessions, tokens))| Day {
            date,
            tokens,
            sessions,
        })
        .collect();
}

pub(super) fn limits(snapshot: Snapshot, now: i64, usage: &mut Usage) {
    let observed_at = snapshot.observed_at;
    for (minutes, window) in [
        (300u32, snapshot.rate_limits.five_hour),
        (10080, snapshot.rate_limits.seven_day),
    ] {
        let Some(w) = window else { continue };
        if w.resets_at <= now {
            continue;
        }
        if !(1..=now).contains(&observed_at)
            || !(0.0..=100.0).contains(&w.used_percentage)
            || w.resets_at - observed_at > i64::from(minutes) * 60
        {
            usage.partial = true;
            continue;
        }
        usage.limits.push(Limit {
            minutes,
            used_percent: w.used_percentage,
            resets_at: w.resets_at,
            observed_at,
        });
    }
}

pub(super) fn collect(root: &Path, today: NaiveDate, now: i64) -> Usage {
    let mut usage = Usage::default();
    match fs::symlink_metadata(root) {
        Ok(m) if m.is_dir() && !crate::store::is_link(&m) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return usage,
        _ => {
            usage.partial = true;
            return usage;
        }
    }
    match read_json(&root.join("stats-cache.json"), 2 * 1024 * 1024) {
        Ok(cache) => activity(cache, today, &mut usage),
        Err(e) => usage.partial = e.kind() != io::ErrorKind::NotFound,
    }
    if usage.days.is_empty() {
        events::fill(root, today, now, &mut usage);
    }
    read_report(root, now, &mut usage);
    usage
}

pub(super) fn read_report(root: &Path, now: i64, usage: &mut Usage) {
    match read_json(&root.join("switchboard-usage.json"), 4096) {
        Ok(snapshot) => limits(snapshot, now, usage),
        Err(e) => usage.partial |= e.kind() != io::ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(root: &Path) -> Usage {
        collect(root, NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(), 10000)
    }

    #[test]
    fn combines_only_reported_days_and_metrics() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(sample(root).days.is_empty());
        fs::write(root.join("stats-cache.json"), r#"{
            "lastComputedDate":"2026-01-01",
            "dailyActivity":[{"date":"2025-12-26","sessionCount":10},{"date":"2025-12-27","sessionCount":0},
                {"date":"2026-01-01","sessionCount":2},{"date":"2026-01-03","sessionCount":3}],
            "dailyModelTokens":[{"date":"2026-01-01","tokensByModel":{"a":11,"b":20}},
                {"date":"2026-01-02","tokensByModel":{"b":5}}]
        }"#).unwrap();
        let u = sample(root);
        assert!(u.partial && u.limits.is_empty());
        assert_eq!(u.days.len(), 3);
        assert_eq!((u.days[0].sessions, u.days[0].tokens), (Some(0), None));
        assert_eq!((u.days[1].sessions, u.days[1].tokens), (Some(2), Some(31)));
        assert_eq!((u.days[2].sessions, u.days[2].tokens), (None, Some(5)));
    }

    #[test]
    fn limits_require_a_valid_unexpired_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("switchboard-usage.json");
        let snapshot = r#"{"observed_at":9000,"rate_limits":{
            "five_hour":{"used_percentage":19.5,"resets_at":11000},
            "seven_day":{"used_percentage":45,"resets_at":10000}}}"#;
        fs::write(&path, snapshot).unwrap();
        let u = sample(dir.path());
        assert_eq!(u.limits.len(), 1);
        assert_eq!((u.limits[0].minutes, u.limits[0].used_percent), (300, 19.5));
        for invalid in [
            snapshot.replace("19.5", "101"),
            snapshot.replace("9000", "10001"),
            snapshot.replace("11000", "99999"),
            " ".repeat(5000),
        ] {
            fs::write(&path, invalid).unwrap();
            let u = sample(dir.path());
            assert!(u.partial && u.limits.is_empty());
        }
    }

    #[cfg(unix)]
    #[test]
    fn ignores_linked_cache() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("fixture.json");
        fs::write(
            &other,
            r#"{"dailyActivity":[{"date":"2026-01-01","sessionCount":1}]}"#,
        )
        .unwrap();
        std::os::unix::fs::symlink(other, dir.path().join("stats-cache.json")).unwrap();
        let u = sample(dir.path());
        assert!(u.days.is_empty() && u.partial);
    }
}
