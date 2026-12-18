// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! The dates of a document: a moment, or a day counted from the day the
//! document is imported on.

use chrono::{DateTime, Duration, LocalResult, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{error::BoxDynError, postgres::PgTypeInfo, Decode, Postgres, Type};

use crate::utils::error::LateriteError;

/// The day relative dates count from, and the timezone their days and times
/// are in.
#[derive(Deserialize, Clone, Copy)]
pub struct Schedule {
    pub start: NaiveDate,
    pub timezone: Tz,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(untagged)]
pub enum TemplateDate {
    At(DateTime<Utc>),
    /// `day` 0 is the start date. `time` is the time of day as `HH:MM`.
    /// Without one the date is midnight, which is how a date picked without a
    /// time is stored.
    Relative {
        day: i64,
        #[serde(default, skip_serializing_if = "Option::is_none", with = "time_of_day")]
        time: Option<NaiveTime>,
    },
}

mod time_of_day {
    use chrono::{NaiveTime, Timelike};
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        time: &Option<NaiveTime>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match time {
            Some(time) if time.second() == 0 => serializer.collect_str(&time.format("%H:%M")),
            Some(time) => serializer.collect_str(&time.format("%H:%M:%S")),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<NaiveTime>, D::Error> {
        let Some(text) = Option::<String>::deserialize(deserializer)? else {
            return Ok(None);
        };

        NaiveTime::parse_from_str(&text, "%H:%M")
            .or_else(|_| NaiveTime::parse_from_str(&text, "%H:%M:%S"))
            .map(Some)
            .map_err(|_| D::Error::custom(format!("'{text}' is not a time as HH:MM")))
    }
}

impl TemplateDate {
    pub(super) fn relative(at: DateTime<Utc>, schedule: &Schedule) -> Self {
        let local = at.with_timezone(&schedule.timezone).naive_local();

        TemplateDate::Relative {
            day: (local.date() - schedule.start).num_days(),
            time: Some(local.time()).filter(|time| *time != NaiveTime::MIN),
        }
    }

    /// The moment of the date. A relative one needs a `schedule`.
    pub fn resolve(self, schedule: Option<&Schedule>) -> Result<DateTime<Utc>, LateriteError> {
        let (day, time) = match self {
            TemplateDate::At(at) => return Ok(at),
            TemplateDate::Relative { day, time } => (day, time),
        };

        let schedule = schedule.ok_or_else(|| LateriteError {
            message: "The document holds relative dates, which need a start date and a timezone"
                .to_string(),
            error: "missing-start-date".to_string(),
        })?;

        let local = Duration::try_days(day)
            .and_then(|days| schedule.start.checked_add_signed(days))
            .map(|date| date.and_time(time.unwrap_or(NaiveTime::MIN)));

        // Daylight saving skips an hour once a year and repeats one. A skipped
        // time moves an hour on, a repeated one is taken the first time.
        let moment = local.and_then(|local| match schedule.timezone.from_local_datetime(&local) {
            LocalResult::None => schedule
                .timezone
                .from_local_datetime(&(local + Duration::hours(1)))
                .earliest(),
            found => found.earliest(),
        });

        moment
            .map(|moment| moment.with_timezone(&Utc))
            .ok_or_else(|| LateriteError {
                message: format!("Day {day} is out of range of the start date"),
                error: "invalid-relative-date".to_string(),
            })
    }
}

impl Type<Postgres> for TemplateDate {
    fn type_info() -> PgTypeInfo {
        <DateTime<Utc> as Type<Postgres>>::type_info()
    }
}

impl<'r> Decode<'r, Postgres> for TemplateDate {
    fn decode(value: <Postgres as sqlx::Database>::ValueRef<'r>) -> Result<Self, BoxDynError> {
        Ok(TemplateDate::At(<DateTime<Utc> as Decode<Postgres>>::decode(value)?))
    }
}

/// Called with every moment of a document. The date it returns takes the
/// place of the moment.
pub(super) type Visit<'a> = &'a mut dyn FnMut(DateTime<Utc>) -> Option<TemplateDate>;

pub(super) fn visit_date(date: &mut Option<TemplateDate>, visit: Visit) {
    if let Some(TemplateDate::At(at)) = date {
        if let Some(replacement) = visit(*at) {
            *date = Some(replacement);
        }
    }
}

/// The value of a date field is a moment, or `start` and `end` for a range.
pub(super) fn visit_value(value: &mut Value, visit: Visit) {
    match value {
        Value::String(text) => {
            let replacement = DateTime::parse_from_rfc3339(text)
                .ok()
                .and_then(|at| visit(at.with_timezone(&Utc)));

            if let Some(replacement) = replacement {
                *value = json!(replacement);
            }
        }
        Value::Object(range) => {
            for date in range.values_mut() {
                visit_value(date, visit);
            }
        }
        _ => {}
    }
}

/// Replaces the relative dates in the value of a date field with their moments.
pub(crate) fn resolve_value(
    value: &mut Value,
    schedule: Option<&Schedule>,
) -> Result<(), LateriteError> {
    if value.get("day").is_some() {
        let date: TemplateDate = serde_json::from_value(value.clone())?;
        *value = json!(date.resolve(schedule)?);

        return Ok(());
    }

    if let Value::Object(range) = value {
        for date in range.values_mut() {
            resolve_value(date, schedule)?;
        }
    }

    Ok(())
}
