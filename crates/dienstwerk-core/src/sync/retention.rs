//! Which history snapshots to keep: everything of the last 30 days, the newest per day for a year, the newest
//! per month forever. Snapshots of generations not yet integrated are always kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use jiff::Timestamp;
use jiff::tz::TimeZone;

const DAY: i64 = 24 * 60 * 60;

/// One snapshot file: when it was written, its generation, its path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub written: Timestamp,
    pub generation: String,
    pub path: PathBuf,
}

/// The snapshots that may be deleted.
pub fn snapshots_to_delete(entries: &[Snapshot], known: &BTreeSet<String>, now: Timestamp) -> Vec<PathBuf> {
    let mut keep: BTreeSet<&PathBuf> = BTreeSet::new();
    let mut per_day: BTreeMap<jiff::civil::Date, (Timestamp, &PathBuf)> = BTreeMap::new();
    let mut per_month: BTreeMap<(i16, i8), (Timestamp, &PathBuf)> = BTreeMap::new();
    for s in entries {
        let age = now.as_second() - s.written.as_second();
        if !known.contains(&s.generation) || age <= 30 * DAY {
            keep.insert(&s.path);
            continue;
        }
        let date = TimeZone::UTC.to_datetime(s.written).date();
        let slot = if age <= 365 * DAY {
            per_day.entry(date).or_insert((s.written, &s.path))
        } else {
            per_month
                .entry((date.year(), date.month()))
                .or_insert((s.written, &s.path))
        };
        if s.written > slot.0 {
            *slot = (s.written, &s.path);
        }
    }
    keep.extend(per_day.values().map(|(_, p)| *p));
    keep.extend(per_month.values().map(|(_, p)| *p));
    entries
        .iter()
        .filter(|s| !keep.contains(&s.path))
        .map(|s| s.path.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_recent_daily_monthly_and_unintegrated() {
        // Same scenario as the Python test.
        let now: Timestamp = "2026-11-24T12:00:00Z".parse().unwrap();
        let entry = |days_ago: f64, gen_: &str| {
            #[allow(clippy::cast_possible_truncation)]
            let seconds = (days_ago * 86_400.0) as i64;
            Snapshot {
                written: Timestamp::from_second(now.as_second() - seconds).unwrap(),
                generation: gen_.into(),
                path: PathBuf::from(format!("{gen_}.gz")),
            }
        };
        let entries = vec![
            entry(1.0, "recent"),
            entry(40.0, "old-day-a"),
            entry(40.1, "old-day-b"), // same day: keep newest only
            entry(400.0, "ancient-a"),
            entry(401.0, "ancient-b"), // same month: keep newest only
            entry(500.0, "orphan"),    // never integrated: always kept
        ];
        let known: BTreeSet<String> = entries
            .iter()
            .map(|e| e.generation.clone())
            .filter(|g| g != "orphan")
            .collect();
        let deleted: BTreeSet<PathBuf> = snapshots_to_delete(&entries, &known, now).into_iter().collect();
        assert_eq!(
            deleted,
            [PathBuf::from("old-day-b.gz"), PathBuf::from("ancient-b.gz")].into()
        );
    }
}
