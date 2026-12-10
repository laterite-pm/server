// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Serialize;
use uuid::Uuid;

use crate::{config::ConfigRisk, utils::error::LateriteError, AppState};

use super::RiskEventType;

#[derive(Debug, Clone, Copy)]
pub enum RiskSubject<'a> {
    User(Uuid),
    Ip(&'a str),
}

impl RiskSubject<'_> {
    pub(super) fn column(&self) -> &'static str {
        match self {
            RiskSubject::User(_) => "risk_event_user_id",
            RiskSubject::Ip(_) => "risk_event_ip",
        }
    }
}

impl std::fmt::Display for RiskSubject<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RiskSubject::User(user_id) => write!(f, "user {user_id}"),
            RiskSubject::Ip(ip) => write!(f, "ip {ip}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RiskLevel {
    Normal,
    Flagged,
    Blocked,
}

#[derive(Debug, Serialize)]
pub struct RiskContribution {
    pub event_type: RiskEventType,
    pub count: i64,
    pub score: i32,
}

#[derive(Debug, Serialize)]
pub struct RiskScore {
    pub abuse: i32,
    pub anomaly: i32,
    pub total: i32,
    pub level: RiskLevel,
    pub contributions: Vec<RiskContribution>,
}

/// How often one event type was recorded for a subject: in all, on how many
/// distinct resources, and how often without one.
#[derive(Clone, Copy)]
struct EventCount {
    event_type: RiskEventType,
    events: i64,
    resources: i64,
    without_resource: i64,
}

/// Sums what each event type adds, each capped at its own cap.
fn score_events(counts: impl IntoIterator<Item = EventCount>, config: &ConfigRisk) -> RiskScore {
    let mut abuse = 0;
    let mut anomaly = 0;
    let mut contributions = Vec::new();

    for counted in counts {
        // Repeated denials on one resource are usually a stale tab or a client
        // bug. Probing shows up as many distinct resources.
        let events = match counted.event_type {
            RiskEventType::AccessDenied => counted.resources + counted.without_resource.min(1),
            _ => counted.events,
        };

        let score = i32::try_from(events)
            .unwrap_or(i32::MAX)
            .saturating_mul(counted.event_type.weight())
            .min(counted.event_type.cap());

        if counted.event_type.is_anomaly() {
            anomaly += score;
        } else {
            abuse += score;
        }

        contributions.push(RiskContribution {
            event_type: counted.event_type,
            count: events,
            score,
        });
    }

    let total = abuse + anomaly;

    // The cap keeps refusals from reaching the block threshold on their own,
    // so probing has a limit of its own.
    let probing = contributions.iter().any(|added| {
        added.event_type == RiskEventType::AccessDenied
            && added.count >= config.max_denied_resources
    });

    let level = if probing || (total >= config.block_threshold && abuse > 0) {
        RiskLevel::Blocked
    } else if total >= config.flag_threshold {
        RiskLevel::Flagged
    } else {
        RiskLevel::Normal
    };

    RiskScore {
        abuse,
        anomaly,
        total,
        level,
        contributions,
    }
}

/// Sums the subject's events inside the configured window, each event type
/// capped at [`RiskEventType::cap`].
pub async fn score(state: &AppState, subject: RiskSubject<'_>) -> Result<RiskScore, LateriteError> {
    let config = &state.config.risk;

    let sql = format!(
        "SELECT risk_event_type, COUNT(*), COUNT(DISTINCT risk_event_resource_id), \
         COUNT(*) FILTER (WHERE risk_event_resource_id IS NULL) \
         FROM {}_risk_events \
         WHERE {} = $1 AND risk_event_date > NOW() - make_interval(mins => $2) \
         GROUP BY risk_event_type",
        state.config.database.table_prefix,
        subject.column()
    );

    let query = sqlx::query_as::<_, (String, i64, i64, i64)>(&sql);
    let query = match subject {
        RiskSubject::User(user_id) => query.bind(user_id),
        RiskSubject::Ip(ip) => query.bind(ip.to_string()),
    };

    let rows = query
        .bind(config.window_minutes)
        .fetch_all(&state.db_pool)
        .await?;

    let counts = rows
        .into_iter()
        .filter_map(|(stored_type, events, resources, without_resource)| {
            Some(EventCount {
                event_type: RiskEventType::from_stored(&stored_type)?,
                events,
                resources,
                without_resource,
            })
        });

    Ok(score_events(counts, config))
}

/// Fails with `risk-blocked` when the subject is blocked and enforcement is on.
/// Fails open: a scoring error is logged and the request is let through.
pub async fn ensure_allowed(
    state: &AppState,
    subject: RiskSubject<'_>,
) -> Result<(), LateriteError> {
    let config = &state.config.risk;

    if !config.enabled {
        return Ok(());
    }

    let score = match score(state, subject).await {
        Ok(score) => score,
        Err(e) => {
            log::error!("Failed to score risk for {subject}: {e}");
            return Ok(());
        }
    };

    if score.level != RiskLevel::Blocked {
        return Ok(());
    }

    // Below the block threshold only the limit on refused resources blocks.
    let reason = if score.total >= config.block_threshold {
        format!("score {}", score.total)
    } else {
        "refused on too many resources".to_string()
    };

    if !config.enforce {
        log::warn!(
            target: "risk",
            "Risk engine (shadow mode) would block {subject}: {reason}"
        );

        return Ok(());
    }

    log::warn!(target: "risk", "Risk engine blocked {subject}: {reason}");

    Err(LateriteError {
        message: "Too much suspicious activity. Please try again later.".to_string(),
        error: "risk-blocked".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `events` of the type, none of them on a resource.
    fn recorded(event_type: RiskEventType, events: i64) -> EventCount {
        EventCount {
            event_type,
            events,
            resources: 0,
            without_resource: events,
        }
    }

    /// Scored against thresholds a handful of events reach.
    fn scored(counts: &[EventCount]) -> RiskScore {
        let config = ConfigRisk {
            flag_threshold: 10,
            block_threshold: 30,
            ..ConfigRisk::default()
        };

        score_events(counts.iter().copied(), &config)
    }

    #[test]
    fn a_type_of_event_adds_no_more_than_its_cap_to_the_score() {
        assert_eq!(scored(&[recorded(RiskEventType::FailedSignIn, 5)]).abuse, 50);
        assert_eq!(scored(&[recorded(RiskEventType::FailedSignIn, 15)]).abuse, 60);

        // The cap is per type, so another type adds its own on top.
        let both = [
            recorded(RiskEventType::FailedSignIn, 15),
            recorded(RiskEventType::UploadRejected, 10),
        ];

        assert_eq!(scored(&both).abuse, 100);
    }

    #[test]
    fn access_denied_counts_distinct_resources_not_events() {
        let on_resources = EventCount {
            event_type: RiskEventType::AccessDenied,
            events: 10,
            resources: 2,
            without_resource: 3,
        };

        assert_eq!(scored(&[on_resources]).abuse, 15);

        // Those without a resource count once at most.
        assert_eq!(scored(&[recorded(RiskEventType::AccessDenied, 5)]).abuse, 5);
    }

    #[test]
    fn anomalies_flag_on_their_own_but_only_abuse_blocks() {
        let anomalies = [
            recorded(RiskEventType::NewCountry, 1),
            recorded(RiskEventType::UnusualTime, 1),
        ];

        let flagged = scored(&anomalies);

        assert_eq!((flagged.anomaly, flagged.abuse), (40, 0));
        assert_eq!(flagged.level, RiskLevel::Flagged);

        let with_abuse = [
            recorded(RiskEventType::NewCountry, 1),
            recorded(RiskEventType::UnusualTime, 1),
            recorded(RiskEventType::Upload, 1),
        ];

        assert_eq!(scored(&with_abuse).level, RiskLevel::Blocked);
    }

    #[test]
    fn refusals_on_too_many_different_resources_block_whatever_the_score() {
        let config = ConfigRisk {
            flag_threshold: 50,
            block_threshold: 100,
            max_denied_resources: 20,
            ..ConfigRisk::default()
        };
        let refused_on = |resources| EventCount {
            event_type: RiskEventType::AccessDenied,
            events: 500,
            resources,
            without_resource: 0,
        };
        let level = |resources| score_events([refused_on(resources)], &config).level;

        // The cap holds the score at 60, under the block threshold.
        assert_eq!(score_events([refused_on(20)], &config).total, 60);

        assert_eq!(level(19), RiskLevel::Flagged);
        assert_eq!(level(20), RiskLevel::Blocked);

        // However often, one resource counts once.
        assert_eq!(level(1), RiskLevel::Normal);

        // Only refusals count, not any event there are many of.
        let uploads = score_events([recorded(RiskEventType::Upload, 500)], &config);

        assert_eq!(uploads.level, RiskLevel::Normal);
    }
}
