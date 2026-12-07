// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Serialize;
use uuid::Uuid;

use crate::{utils::error::LateriteError, AppState};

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

    let mut abuse = 0;
    let mut anomaly = 0;
    let mut contributions = Vec::new();

    for (stored_type, events, resources, without_resource) in rows {
        let Some(event_type) = RiskEventType::from_stored(&stored_type) else {
            continue;
        };

        // Repeated denials on one resource are usually a stale tab or a client
        // bug. Probing shows up as many distinct resources.
        let count = match event_type {
            RiskEventType::AccessDenied => resources + without_resource.min(1),
            _ => events,
        };

        let score = i32::try_from(count)
            .unwrap_or(i32::MAX)
            .saturating_mul(event_type.weight())
            .min(event_type.cap());

        if event_type.is_anomaly() {
            anomaly += score;
        } else {
            abuse += score;
        }

        contributions.push(RiskContribution {
            event_type,
            count,
            score,
        });
    }

    let total = abuse + anomaly;

    let level = if total >= config.block_threshold && abuse > 0 {
        RiskLevel::Blocked
    } else if total >= config.flag_threshold {
        RiskLevel::Flagged
    } else {
        RiskLevel::Normal
    };

    Ok(RiskScore {
        abuse,
        anomaly,
        total,
        level,
        contributions,
    })
}

/// Fails with `risk-blocked` when the subject's score reaches the block
/// threshold and enforcement is on. Fails open: a scoring error is logged and
/// the request is let through.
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

    if !config.enforce {
        log::warn!(
            target: "risk",
            "Risk engine (shadow mode) would block {subject}: score {}",
            score.total
        );

        return Ok(());
    }

    log::warn!(
        target: "risk",
        "Risk engine blocked {subject}: score {}",
        score.total
    );

    Err(LateriteError {
        message: "Too much suspicious activity. Please try again later.".to_string(),
        error: "risk-blocked".to_string(),
    })
}
