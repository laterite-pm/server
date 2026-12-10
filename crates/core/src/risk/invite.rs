// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{Duration, Utc};
use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    utils::error::LateriteError,
    AppState,
};

use super::{ensure_allowed, RiskEventType, RiskSubject};

/// Checks the user before `invites` more are sent. On top of the score this
/// applies a hard limit on the invites sent within the window, which refuses
/// invites and nothing else.
pub async fn ensure_invite_allowed(
    state: &AppState,
    user_id: Uuid,
    invites: usize,
) -> Result<(), LateriteError> {
    let config = &state.config.risk;

    if !config.enabled {
        return Ok(());
    }

    let sent = match Select::new("risk_events", state)
        .columns(Vec::<&str>::new())
        .expression("COUNT(*)", "sent")
        .filter(col("risk_event_user_id").eq(user_id))
        .filter(col("risk_event_type").eq(RiskEventType::InviteSent.as_str().to_string()))
        .filter(
            col("risk_event_date")
                .gt(Utc::now() - Duration::minutes(config.window_minutes.into())),
        )
        .fetch_one::<(i64,)>()
        .await
    {
        Ok((sent,)) => sent,
        Err(e) => {
            log::error!("Failed to count invites sent by user {user_id}: {e}");
            0
        }
    };

    let requested = i64::try_from(invites).unwrap_or(i64::MAX);

    if sent.saturating_add(requested) > config.max_invites {
        if config.enforce {
            log::warn!(
                target: "risk",
                "Risk engine blocked {requested} invites from user {user_id}: {sent} sent already"
            );

            return Err(LateriteError {
                message: "Too many invites. Send fewer at a time or try again later.".to_string(),
                error: "risk-blocked".to_string(),
            });
        }

        log::warn!(
            target: "risk",
            "Risk engine (shadow mode) would block {requested} invites from user {user_id}: \
             {sent} sent already"
        );
    }

    ensure_allowed(state, RiskSubject::User(user_id)).await
}
