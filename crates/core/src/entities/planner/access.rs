// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    entities::users::has_permissions,
    risk::{RiskEvent, RiskEventType},
    utils::error::LateriteError,
    AppState,
};

/// Whether `user_id` may `action` (`read`, `create`, `update` or `delete`)
/// the planner of `owner_id`, a user or a project: a user's own planner
/// always, or any planner they hold `planner:<action>` for, granted on
/// `owner_id` or everywhere.
pub async fn planner_allows(
    state: &AppState,
    association_type: &str,
    owner_id: Uuid,
    user_id: Uuid,
    action: &str,
) -> Result<bool, LateriteError> {
    if association_type == "user" && owner_id == user_id {
        return Ok(true);
    }

    let permission = format!("planner:{action}");
    has_permissions(user_id, &[owner_id], &[&permission], state).await
}

pub async fn ensure_planner_allows(
    state: &AppState,
    association_type: &str,
    owner_id: Uuid,
    user_id: Uuid,
    action: &str,
) -> Result<(), LateriteError> {
    if planner_allows(state, association_type, owner_id, user_id, action).await? {
        return Ok(());
    }

    RiskEvent {
        event_type: RiskEventType::AccessDenied,
        user_id: Some(user_id),
        ip: None,
        resource_id: Some(owner_id),
        meta: None,
    }
    .record(state)
    .await;

    Err(LateriteError {
        message: "You do not have permission to manage this planner".to_string(),
        error: "insufficient-permissions".to_string(),
    })
}

/// Refuses anyone who may not `action` every planner the event is on.
pub async fn ensure_can_change_event(
    state: &AppState,
    event_id: Uuid,
    user_id: Uuid,
    action: &str,
) -> Result<(), LateriteError> {
    // This really does not feel like the right approach though, might want to rethink this.
    let owners: Vec<(Option<String>, Uuid)> = Select::new("event_associations", state)
        .columns(["event_association_type", "event_association_associated_id"])
        .filter(col("event_association_event_id").eq(event_id))
        .limit(100_000)
        .fetch_all::<(Option<String>, Uuid)>()
        .await?;

    let mut allowed = !owners.is_empty();
    for (association_type, owner) in &owners {
        if !planner_allows(
            state,
            association_type.as_deref().unwrap_or(""),
            *owner,
            user_id,
            action,
        )
        .await?
        {
            allowed = false;
            break;
        }
    }

    if allowed {
        return Ok(());
    }

    RiskEvent {
        event_type: RiskEventType::AccessDenied,
        user_id: Some(user_id),
        ip: None,
        resource_id: Some(event_id),
        meta: None,
    }
    .record(state)
    .await;

    Err(LateriteError {
        message: "You do not have permission to access this resource".to_string(),
        error: "insufficient-permissions".to_string(),
    })
}
