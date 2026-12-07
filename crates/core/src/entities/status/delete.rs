// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::json;
use uuid::Uuid;

use crate::{
    actor::Actor,
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        database::{
            query::{col, Delete, Select, Update},
        },
        entities::status::Status,
    },
};

/// Deletes a status. Requires `fields:delete` on the resource owning the
/// status, which is resolved from the status itself.
pub async fn delete_status(
    state: &AppState,
    status_id: &Uuid,
    user_id: &Uuid,
    write_activity_log: bool,
) -> Result<(), LateriteError> {
    let status = Select::new("status", state)
        .columns(vec![
            "status_name",
            "status_association_type",
            "status_associated_id",
        ])
        .filter(col("status_id").eq(*status_id))
        .fetch_one::<Status>()
        .await?;

    let association = status
        .status_association_type
        .as_deref()
        .zip(status.status_associated_id.as_ref());

    ensure_permissions(
        *user_id,
        status.status_associated_id.as_slice(),
        &["fields:delete"],
        state,
    )
    .await?;

    // The FK would null the status column on delete, but not the status date,
    // so clear both here.
    Update::new("task_associations", state)
        .set_null::<Uuid>("task_association_status")
        .set_null::<chrono::DateTime<chrono::Utc>>("task_association_status_date")
        .filter(col("task_association_status").eq(*status_id))
        .execute()
        .await?;

    Delete::new("status", state)
        .filter(col("status_id").eq(*status_id))
        .execute()
        .await?;

    if write_activity_log {
        if let Some((association_type, associated_id)) = association {
            let log_entity: ActivityLogEntity = serde_json::from_value(json!(association_type))?;

            CreateActivityLogData {
                log_entity,
                log_action: "delete-status".to_string(),
                log_entity_id: *associated_id,
                log_associated_id: None,
                log_meta: Some(json!({
                    "status_id": status_id,
                    "status_name": status.status_name,
                })),
                log_user_id: Actor::user(*user_id)?,
            }
            .insert(state)
            .await?;
        }
    }

    Ok(())
}
