// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::json;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Delete, Select},
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::tasks::{get_task_permission_associated_ids, task_exists},
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

/// Fails with `collaborator-is-assignee` when one of the users is the task's
/// assignee, who has to stay a collaborator to keep access to the task.
pub async fn delete_task_collaborators(
    state: &AppState,
    task_id: &Uuid,
    user_id: &Uuid,
    user_ids: &Vec<Uuid>,
) -> Result<(), LateriteError> {
    task_exists(state, *task_id).await?;

    let resource_ids = get_task_permission_associated_ids(state, *task_id).await?;
    ensure_permissions(*user_id, &resource_ids, &["tasks:update"], state).await?;

    let removed = Select::new("task_associations", state)
        .filter(col("task_association_task_id").eq(*task_id))
        .filter(col("task_association_type").eq("assignee"))
        .filter(col("task_association_associated_id").in_values(user_ids))
        .exists()
        .await?;

    if removed {
        return Err(LateriteError {
            message: "The assignee of a task can not be removed as a collaborator".to_string(),
            error: "collaborator-is-assignee".to_string(),
        });
    }

    let mut tx = state.db_pool.begin().await?;

    for collaborator_id in user_ids {
        Delete::new("task_associations", state)
            .filter(col("task_association_task_id").eq(*task_id))
            .filter(col("task_association_type").eq("user"))
            .filter(col("task_association_associated_id").eq(*collaborator_id))
            .execute_with(&mut *tx)
            .await?;

        Delete::new("user_permissions", state)
            .filter(col("user_id").eq(*collaborator_id))
            .filter(col("permission").eq("tasks:comment"))
            .filter(col("resource_id").eq(*task_id))
            .execute_with(&mut *tx)
            .await?;
    }

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Task,
        log_action: "remove-collaborator".to_string(),
        log_entity_id: *task_id,
        log_associated_id: None,
        log_meta: Some(json!({"user_ids": user_ids})),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert_with(&mut *tx, state)
    .await?;

    tx.commit().await?;

    Ok(())
}
