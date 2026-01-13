// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use crate::{
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    actor::Actor,
    database::{
        query::{col, Join, Select, Update},
        query_v1::JsonRow,
    },
    entities::notifications::{Notification, NotificationType},
    entities::status::{status_exists, StatusType},
    entities::tasks::{self, get_task_collaborators, task_exists},
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

pub async fn set_task_status(
    state: &AppState,
    task_id: &Uuid,
    associated_id: &Uuid,
    status_id: &Uuid,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    task_exists(state, *task_id).await?;
    status_exists(state, status_id, StatusType::Task).await?;

    let resource_ids = tasks::get_task_permission_associated_ids(state, *task_id).await?;
    ensure_permissions(
        *user_id,
        &resource_ids,
        &["tasks:update", "tasks:set-status"],
        state,
    )
    .await?;

    let association = Select::new("task_associations", state)
        .column("task_association_status")
        .filter(col("task_association_task_id").eq(*task_id))
        .filter(col("task_association_associated_id").eq(*associated_id))
        .join(Some(
            Join::left("status", "task_association_status", "status_id").columns(vec![
                "status_name",
                "status_icon",
                "status_color",
            ]),
        ))
        .fetch_one::<JsonRow>()
        .await
        .map_err(|e| {
            if e.error == "row-not-found" {
                LateriteError {
                    message: format!(
                        "Task '{}' is not associated with '{}'",
                        task_id, associated_id
                    ),
                    error: "task-association-not-found".to_string(),
                }
            } else {
                e
            }
        })?;

    let new_status = Select::new("status", state)
        .columns([
            "status_name",
            "status_icon",
            "status_color",
            "status_is_final",
        ])
        .filter(col("status_id").eq(*status_id))
        .fetch_one::<JsonRow>()
        .await?;

    let is_final = new_status
        .get("status_is_final")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let mut log_meta = json!({"to": new_status});
    let had_status = association
        .get("task_association_status")
        .is_some_and(|v| !v.is_null());

    if had_status {
        if let Some(obj) = log_meta.as_object_mut() {
            obj.insert("from".to_string(), json!(association));
        }
    }

    Update::new("task_associations", state)
        .set("task_association_status", *status_id)
        .set("task_association_status_date", Utc::now())
        .filter(col("task_association_task_id").eq(*task_id))
        .filter(col("task_association_associated_id").eq(*associated_id))
        .execute()
        .await?;

    let closed = Update::new("tasks", state).filter(col("task_id").eq(*task_id));
    if is_final {
        closed.set("task_closed", Utc::now()).execute().await?;
    } else {
        closed
            .set_null::<chrono::DateTime<Utc>>("task_closed")
            .execute()
            .await?;
    }

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Task,
        log_action: "set-status".to_string(),
        log_entity_id: *task_id,
        log_associated_id: Some(*associated_id),
        log_meta: Some(log_meta.clone()),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    let recipients = get_task_collaborators(state, task_id)
        .await?
        .into_iter()
        .filter(|id| id != user_id)
        .collect::<Vec<_>>();

    if !recipients.is_empty() {
        Notification::new(NotificationType::TaskStatusUpdate, Actor::user(*user_id)?)
            .recipients(recipients)
            .association(*task_id)
            .task(*task_id)
            .meta(log_meta)
            .create(state)
            .await?;
    }

    Ok(())
}
