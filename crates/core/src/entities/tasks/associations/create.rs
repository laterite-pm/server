// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    utils::{error::LateriteError, order::validate_order_key},
    AppState,
    {
        database::query::Insert,
        entities::projects::{ensure_project_access, project_exists},
        entities::tasks::{
            ensure_task_access, get_task_ancestor_ids, get_task_permission_associated_ids,
            task_exists,
        },
        entities::users::ensure_permissions,
    },
};

pub struct CreateTaskAssociationData {
    pub task_association_associated_id: Uuid,
    pub task_association_task_id: Uuid,
    pub task_association_order_key: Option<String>,
    pub task_association_section_id: Option<Uuid>,
    pub task_association_type: Option<String>,
}

/// Links a task to a project or to a parent task on behalf of `user_id`, who
/// needs `tasks:update` on the task and `tasks:create` on what it is linked to.
/// A task's permissions are read from its links, so nothing else may be linked
/// here: collaborators and the assignee have functions of their own.
pub async fn link_task(
    state: &AppState,
    user_id: &Uuid,
    data: &CreateTaskAssociationData,
) -> Result<(), LateriteError> {
    let task_id = data.task_association_task_id;
    let linked_to = data.task_association_associated_id;

    task_exists(state, task_id).await?;

    let resource_ids = get_task_permission_associated_ids(state, task_id).await?;
    ensure_permissions(*user_id, &resource_ids, &["tasks:update"], state).await?;

    match data.task_association_type.as_deref() {
        Some("project") => {
            project_exists(state, &linked_to).await?;
            ensure_project_access(state, linked_to, *user_id).await?;
            ensure_permissions(*user_id, &[linked_to], &["tasks:create"], state).await?;
        }
        Some("task") => {
            task_exists(state, linked_to).await?;
            ensure_task_access(state, Some(linked_to), *user_id).await?;

            let parent_ids = get_task_permission_associated_ids(state, linked_to).await?;
            ensure_permissions(*user_id, &parent_ids, &["tasks:create"], state).await?;
        }
        other => {
            return Err(LateriteError {
                message: format!(
                    "The association type has to be 'project' or 'task', got '{}'",
                    other.unwrap_or_default()
                ),
                error: "invalid-association-type".to_string(),
            })
        }
    }

    create_task_association(state, data).await
}

pub async fn create_task_association(
    state: &AppState,
    data: &CreateTaskAssociationData,
) -> Result<(), LateriteError> {
    task_exists(state, data.task_association_task_id).await?;

    if let Some(order_key) = &data.task_association_order_key {
        validate_order_key(order_key)?;
    }

    if data.task_association_type.as_deref() == Some("task") {
        task_exists(state, data.task_association_associated_id).await?;

        let mut ancestors =
            get_task_ancestor_ids(state, data.task_association_associated_id).await?;
        ancestors.push(data.task_association_associated_id);

        if ancestors.contains(&data.task_association_task_id) {
            return Err(LateriteError {
                message: format!(
                    "Task '{}' can't become a subtask of itself or of one of its subtasks",
                    data.task_association_task_id
                ),
                error: "task-cycle".to_string(),
            });
        }
    }

    Insert::new("task_associations", state)
        .set("task_association_associated_id", data.task_association_associated_id)
        .set("task_association_task_id", data.task_association_task_id)
        .set("task_association_order_key", data.task_association_order_key.clone())
        .set("task_association_section_id", data.task_association_section_id)
        .set("task_association_type", data.task_association_type.clone())
        .execute()
        .await?;

    Ok(())
}
