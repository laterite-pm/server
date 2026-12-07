// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    actor::Actor,
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        database::query::Insert,
        entities::status::StatusType,
    },
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CreateStatusData {
    pub status_name: String,
    pub status_color: String,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_icon: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_is_final: Option<bool>,
}

#[derive(FromRow)]
struct ReturningStatus {
    status_id: Uuid,
}

/// Creates a status owned by the resource `associated_id` of kind
/// `association_type` and returns its ID.
pub async fn create_status(
    state: &AppState,
    status_type: StatusType,
    association_type: &str,
    associated_id: &Uuid,
    data: &CreateStatusData,
    write_activity_log: bool,
    user_id: &Uuid,
) -> Result<Uuid, LateriteError> {
    ensure_permissions(*user_id, &[*associated_id], &["fields:create"], state).await?;

    let status = Insert::new("status", state)
        .set("status_name", data.status_name.clone())
        .set("status_color", data.status_color.clone())
        .set("status_icon", data.status_icon.clone())
        .set("status_type", status_type.as_str())
        .set("status_is_final", data.status_is_final.unwrap_or(false))
        .set("status_association_type", association_type.to_string())
        .set("status_associated_id", *associated_id)
        .returning("status_id")
        .fetch_one::<ReturningStatus>()
        .await?;

    if write_activity_log {
        let log_entity: ActivityLogEntity =
            serde_json::from_value(serde_json::json!(association_type))?;

        CreateActivityLogData {
            log_entity,
            log_action: "create-status".to_string(),
            log_entity_id: *associated_id,
            log_associated_id: None,
            log_meta: Some(serde_json::json!({
                "status_id": status.status_id,
                "status_name": data.status_name,
            })),
            log_user_id: Actor::user(*user_id)?,
        }
        .insert(state)
        .await?;
    }

    Ok(status.status_id)
}
