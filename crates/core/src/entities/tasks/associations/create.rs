// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    utils::{error::LateriteError, order::validate_order_key},
    AppState,
    {
        database::query::Insert,
        entities::tasks::{get_task_ancestor_ids, task_exists},
    },
};

pub struct CreateTaskAssociationData {
    pub task_association_associated_id: Uuid,
    pub task_association_task_id: Uuid,
    pub task_association_order_key: Option<String>,
    pub task_association_section_id: Option<Uuid>,
    pub task_association_type: Option<String>,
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
