// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    entities::users::has_permissions,
    risk::{RiskEvent, RiskEventType},
    utils::error::LateriteError,
    AppState,
};

/// Whether `user_id` manages the planner of `owner_id`: their own, or one they
/// hold `planner:manage` for, granted on `owner_id` or everywhere.
pub async fn can_manage_planner(
    state: &AppState,
    owner_id: Uuid,
    user_id: Uuid,
) -> Result<bool, LateriteError> {
    Ok(owner_id == user_id
        || has_permissions(user_id, &[owner_id], &["planner:manage"], state).await?)
}

pub async fn ensure_can_manage_planner(
    state: &AppState,
    owner_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    if can_manage_planner(state, owner_id, user_id).await? {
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
