// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    entities::users::ensure_permissions,
    risk::{RiskEvent, RiskEventType},
    utils::error::LateriteError,
    AppState,
};

/// Checks the `{action}-pages` permission in the scope of the page's
/// association. Pages associated with a user belong to that user alone.
pub async fn ensure_page_permission(
    state: &AppState,
    user_id: &Uuid,
    association_type: &str,
    associated_id: &Uuid,
    action: &str,
) -> Result<(), LateriteError> {
    let permission = match association_type {
        "project" => format!("projects:{}-pages", action),
        "user" if associated_id == user_id => return Ok(()),
        "user" => {
            RiskEvent {
                event_type: RiskEventType::AccessDenied,
                user_id: Some(*user_id),
                ip: None,
                resource_id: Some(*associated_id),
                meta: None,
            }
            .record(state)
            .await;

            return Err(LateriteError {
                message: "You do not have permission to perform this action".to_string(),
                error: "insufficient-permissions".to_string(),
            })
        }
        _ => {
            return Err(LateriteError {
                message: format!("Pages cannot be associated with '{}'", association_type),
                error: "invalid-association-type".to_string(),
            })
        }
    };

    ensure_permissions(*user_id, &[*associated_id], &[permission.as_str()], state).await
}
