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
    use chrono::Duration;

    fn noon(year: i32, month: u32, day: u32) -> DateTime<Utc> {
        NaiveDate::from_ymd_opt(year, month, day)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc()
    }

    /// The six dated buckets, from overdue to later, each as the days its
    /// window runs from and to. An open end leaves its side of the `..` empty.
    fn windows(now: DateTime<Utc>) -> Vec<String> {
        fn day(at: Option<DateTime<Utc>>) -> String {
            at.map(|at| at.format("%Y-%m-%d").to_string())
                .unwrap_or_default()
        }

        date_buckets(now)
            .into_iter()
            .filter(|bucket| bucket.due != DueBucket::None)
            .map(|bucket| format!("{}..{}", day(bucket.due_from), day(bucket.due_to)))
            .collect()
    }

    fn holds(bucket: &TaskDueGroup, at: DateTime<Utc>) -> bool {
        bucket.due_from.is_none_or(|from| from <= at) &&
            bucket.due_to.is_none_or(|to| at < to)
    }

    #[test]
    fn bucket_windows_run_end_to_end_without_a_gap_or_an_overlap() {
        let new_year = noon(2028, 1, 1);

        // Every day of a leap year.
        for day in 0..366 {
            let now = new_year + Duration::days(day);
            let buckets: Vec<_> = date_buckets(now)
                .into_iter()
                .filter(|bucket| bucket.due != DueBucket::None)
                .collect();

            for (window, next) in buckets.iter().zip(&buckets[1..]) {
                assert_eq!(window.due_to, next.due_from, "{now}");
            }

            for hours in -48..64 * 24 {
                let at = now + Duration::hours(hours);
                let holding = buckets.iter().filter(|bucket| holds(bucket, at)).count();

                assert_eq!(holding, 1, "{now}, {at}");
            }
        }
    }

    #[test]
    fn on_the_last_day_of_the_week_the_week_bucket_is_empty() {
        assert_eq!(
            windows(noon(2028, 1, 2)),
            [
                "..2028-01-02",
                "2028-01-02..2028-01-03",
                "2028-01-03..2028-01-04",
                "2028-01-04..2028-01-04",
                "2028-01-04..2028-02-01",
                "2028-02-01..",
            ]
        );
    }

    #[test]
    fn on_the_last_day_of_the_month_the_month_bucket_is_empty() {
        assert_eq!(
            windows(noon(2028, 1, 31)),
            [
                "..2028-01-31",
                "2028-01-31..2028-02-01",
                "2028-02-01..2028-02-02",
                "2028-02-02..2028-02-07",
                "2028-02-07..2028-02-07",
                "2028-02-07..",
            ]
        );
    }

    #[test]
    fn in_december_the_month_ends_on_new_years_day() {
        assert_eq!(
            windows(noon(2028, 12, 1)),
            [
                "..2028-12-01",
                "2028-12-01..2028-12-02",
                "2028-12-02..2028-12-03",
                "2028-12-03..2028-12-04",
                "2028-12-04..2029-01-01",
                "2029-01-01..",
            ]
        );
    }

    #[test]
    fn a_buckets_filter_covers_its_window_and_leaves_its_end_to_the_next_bucket() {
        let [overdue, today, _, _, _, later, none]: [TaskDueGroup; 7] =
            date_buckets(noon(2028, 1, 2)).try_into().unwrap();

        assert_eq!(date_bucket_filter("d", &overdue), "d < '2028-01-02T00:00:00+00:00'");
        assert_eq!(
            date_bucket_filter("d", &today),
            "d >= '2028-01-02T00:00:00+00:00' AND d < '2028-01-03T00:00:00+00:00'"
        );
        assert_eq!(date_bucket_filter("d", &later), "d >= '2028-02-01T00:00:00+00:00'");
        assert_eq!(date_bucket_filter("d", &none), "d IS NULL");
    }
}
