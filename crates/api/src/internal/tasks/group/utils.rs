// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Helpers shared by the groupings that cut tasks into date buckets: the due
//! grouping and the grouping by a date field.

use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveTime, Utc};

use laterite_core::entities::tasks::{DueBucket, TaskDueGroup};

/// The buckets as they stand on the day of the request, in UTC. Their windows
/// run end to end, so every task falls in exactly one: a week that has no days
/// left over after tomorrow, or a month with none left after that week, gives
/// an empty window rather than one overlapping the next bucket.
pub(super) fn date_buckets(now: DateTime<Utc>) -> Vec<TaskDueGroup> {
    let today = now.date_naive();
    let midnight = |date: NaiveDate| date.and_time(NaiveTime::MIN).and_utc();

    let monday_after = today + Days::new(7 - today.weekday().num_days_from_monday() as u64);
    let first_of_next_month = match today.month() {
        12 => NaiveDate::from_ymd_opt(today.year() + 1, 1, 1),
        month => NaiveDate::from_ymd_opt(today.year(), month + 1, 1),
    }
    .unwrap_or(today);

    let day = midnight(today);
    let tomorrow = midnight(today + Days::new(1));
    let after_tomorrow = midnight(today + Days::new(2));
    let next_week = after_tomorrow.max(midnight(monday_after));
    let next_month = next_week.max(midnight(first_of_next_month));

    vec![
        date_bucket(DueBucket::Overdue, None, Some(day)),
        date_bucket(DueBucket::Today, Some(day), Some(tomorrow)),
        date_bucket(DueBucket::Tomorrow, Some(tomorrow), Some(after_tomorrow)),
        date_bucket(DueBucket::ThisWeek, Some(after_tomorrow), Some(next_week)),
        date_bucket(DueBucket::ThisMonth, Some(next_week), Some(next_month)),
        date_bucket(DueBucket::Later, Some(next_month), None),
        date_bucket(DueBucket::None, None, None),
    ]
}

fn date_bucket(
    due: DueBucket,
    due_from: Option<DateTime<Utc>>,
    due_to: Option<DateTime<Utc>>,
) -> TaskDueGroup {
    TaskDueGroup {
        due,
        due_from,
        due_to,
        tasks: None,
        has_more_tasks: None,
    }
}

/// The SQL condition for a task to fall in `bucket`. `date` is the SQL
/// expression holding the date the buckets are cut on.
pub(super) fn date_bucket_filter(date: &str, bucket: &TaskDueGroup) -> String {
    let mut bounds = Vec::new();

    if let Some(from) = bucket.due_from {
        bounds.push(format!("{date} >= '{}'", from.to_rfc3339()));
    }

    if let Some(to) = bucket.due_to {
        bounds.push(format!("{date} < '{}'", to.to_rfc3339()));
    }

    if bounds.is_empty() {
        return format!("{date} IS NULL");
    }

    bounds.join(" AND ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(date: &str) -> DateTime<Utc> {
        date.parse::<NaiveDate>()
            .unwrap()
            .and_time(NaiveTime::MIN)
            .and_utc()
    }

    fn window(due: DueBucket, on: &str) -> (Option<DateTime<Utc>>, Option<DateTime<Utc>>) {
        let groups = date_buckets(at(on));
        let group = groups.iter().find(|group| group.due == due).unwrap();
        (group.due_from, group.due_to)
    }

    #[test]
    fn windows_run_end_to_end() {
        let wednesday = "2026-08-19";
        assert_eq!(
            window(DueBucket::ThisWeek, wednesday),
            (Some(at("2026-08-21")), Some(at("2026-08-24")))
        );
        assert_eq!(
            window(DueBucket::ThisMonth, wednesday),
            (Some(at("2026-08-24")), Some(at("2026-09-01")))
        );
        assert_eq!(
            window(DueBucket::Later, wednesday),
            (Some(at("2026-09-01")), None)
        );
    }

    #[test]
    fn the_week_runs_out_on_its_last_day() {
        let sunday = "2026-08-23";
        assert_eq!(
            window(DueBucket::ThisWeek, sunday),
            (Some(at("2026-08-25")), Some(at("2026-08-25")))
        );
        assert_eq!(
            window(DueBucket::ThisMonth, sunday),
            (Some(at("2026-08-25")), Some(at("2026-09-01")))
        );
    }

    #[test]
    fn the_month_runs_out_on_its_last_day() {
        let monday = "2026-08-31";
        assert_eq!(
            window(DueBucket::ThisWeek, monday),
            (Some(at("2026-09-02")), Some(at("2026-09-07")))
        );
        assert_eq!(
            window(DueBucket::ThisMonth, monday),
            (Some(at("2026-09-07")), Some(at("2026-09-07")))
        );
    }
}
