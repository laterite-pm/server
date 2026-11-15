// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{Duration, Utc};
use serde_json::json;

use crate::{
    database::query::{col, Insert, Select},
    entities::users::user_id_by_email,
    utils::error::LateriteError,
    AppState,
};

use super::{ensure_allowed, RiskEvent, RiskEventType, RiskSubject};

/// Sign-ins a user needs before their history counts as a baseline.
const MIN_BASELINE_SIGN_INS: i64 = 5;

/// Checks the IP and the targeted account before credentials are verified.
/// On top of the score this applies a hard limit on recent failed sign-ins.
pub async fn ensure_sign_in_allowed(
    state: &AppState,
    email: &str,
    ip: Option<String>,
) -> Result<(), LateriteError> {
    let config = &state.config.risk;

    if !config.enabled {
        return Ok(());
    }

    let mut subjects = Vec::new();

    if let Some(ip) = &ip {
        subjects.push(RiskSubject::Ip(ip));
    }

    if let Ok(user_id) = user_id_by_email(state, email).await {
        subjects.push(RiskSubject::User(user_id));
    }

    for subject in subjects {
        let failed =
            match Select::new("risk_events", state)
                .columns(Vec::<&str>::new())
                .expression("COUNT(*)", "failed")
                .filter(match subject {
                    RiskSubject::User(user_id) => col("risk_event_user_id").eq(user_id),
                    RiskSubject::Ip(ip) => col("risk_event_ip").eq(ip.to_string()),
                })
                .filter(col("risk_event_type").eq(RiskEventType::FailedSignIn.as_str().to_string()))
                .filter(
                    col("risk_event_date")
                        .gt(Utc::now()
                            - Duration::minutes(config.failed_sign_in_window_minutes.into())),
                )
                .fetch_one::<(i64,)>()
                .await
            {
                Ok((failed,)) => failed,
                Err(e) => {
                    log::error!("Failed to count failed sign-ins for {subject}: {e}");
                    0
                }
            };

        if failed >= config.max_failed_sign_ins {
            if config.enforce {
                log::warn!(
                    target: "risk",
                    "Risk engine blocked sign-in for {subject}: {failed} failed sign-ins"
                );

                return Err(LateriteError {
                    message: "Too many failed sign-in attempts. Please try again later."
                        .to_string(),
                    error: "risk-blocked".to_string(),
                });
            }

            log::warn!(
                target: "risk",
                "Risk engine (shadow mode) would block sign-in for {subject}: {failed} failed sign-ins"
            );
        }

        ensure_allowed(state, subject).await?;
    }

    Ok(())
}

pub async fn record_failed_sign_in(state: &AppState, email: &str, ip: Option<String>) {
    if !state.config.risk.enabled {
        return;
    }

    RiskEvent {
        event_type: RiskEventType::FailedSignIn,
        user_id: user_id_by_email(state, email).await.ok(),
        ip,
        resource_id: None,
        meta: None,
    }
    .record(state)
    .await;
}

/// Stores a successful sign-in and records an anomaly event when it falls
/// outside the user's own history: a country they never signed in from, or a
/// time of day or part of the week they never signed in at.
pub async fn record_sign_in(
    state: &AppState,
    email: &str,
    ip: Option<String>,
    country: Option<String>,
) {
    if !state.config.risk.enabled {
        return;
    }

    let Ok(user_id) = user_id_by_email(state, email).await else {
        return;
    };

    // Hours are compared within one hour either side, wrapping around midnight.
    match Select::new("sign_ins", state)
        .columns(Vec::<&str>::new())
        .expression("COUNT(*)", "total")
        .expression(
            "COUNT(*) FILTER (WHERE sign_in_country IS NOT NULL)",
            "with_country",
        )
        .expression(
            "COUNT(*) FILTER (WHERE MOD(EXTRACT(HOUR FROM sign_in_date)::int - EXTRACT(HOUR FROM NOW())::int + 25, 24) <= 2)",
            "near_hour",
        )
        .expression(
            "COUNT(*) FILTER (WHERE (EXTRACT(ISODOW FROM sign_in_date) >= 6) = (EXTRACT(ISODOW FROM NOW()) >= 6))",
            "same_part_of_week",
        )
        .filter(col("sign_in_user_id").eq(user_id))
        .fetch_one::<(i64, i64, i64, i64)>()
        .await
    {
        Ok((total, with_country, near_hour, same_part_of_week)) => {
            if total >= MIN_BASELINE_SIGN_INS {
                if let Some(country) = &country {
                    let seen_country = Select::new("sign_ins", state)
                        .filter(col("sign_in_user_id").eq(user_id))
                        .filter(col("sign_in_country").eq(country.to_string()))
                        .exists()
                        .await;

                    if with_country > 0 && matches!(seen_country, Ok(false)) {
                        RiskEvent {
                            event_type: RiskEventType::NewCountry,
                            user_id: Some(user_id),
                            ip: ip.clone(),
                            resource_id: None,
                            meta: Some(json!({ "country": country })),
                        }
                        .record(state)
                        .await;
                    }
                }

                if near_hour == 0 || same_part_of_week == 0 {
                    RiskEvent {
                        event_type: RiskEventType::UnusualTime,
                        user_id: Some(user_id),
                        ip: ip.clone(),
                        resource_id: None,
                        meta: Some(json!({
                            "unusual_hour": near_hour == 0,
                            "unusual_part_of_week": same_part_of_week == 0,
                        })),
                    }
                    .record(state)
                    .await;
                }
            }
        }
        Err(e) => log::error!("Failed to load sign-in history for user {user_id}: {e}"),
    }

    let mut insert = Insert::new("sign_ins", state).set("sign_in_user_id", user_id);

    if let Some(ip) = ip {
        insert = insert.set("sign_in_ip", ip.to_string());
    }

    if let Some(country) = country {
        insert = insert.set("sign_in_country", country.to_string());
    }

    if let Err(e) = insert.execute().await {
        log::error!("Failed to store sign-in for user {user_id}: {e}");
    }
}
