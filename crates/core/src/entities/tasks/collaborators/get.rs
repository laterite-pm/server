// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    entities::tasks::get_task_ancestor_ids,
    utils::error::LateriteError,
    AppState,
};

#[derive(FromRow)]
struct TaskCollaboratorRow {
    task_association_associated_id: Uuid,
}

pub async fn get_task_collaborators(
    state: &AppState,
    task_id: &Uuid,
) -> Result<Vec<Uuid>, LateriteError> {
    // Collaborators on a parent task inherit down to its subtasks, while
    // collaborators added directly to a subtask stay scoped to that subtask.
    let mut task_ids = get_task_ancestor_ids(state, *task_id).await?;
    task_ids.push(*task_id);

    let collaborators = Select::new("task_associations", state)
        .destinct(true)
        .columns(["task_association_associated_id"])
        .filter(col("task_association_task_id").in_values(&task_ids))
        .filter(col("task_association_type").eq("user"))
        .limit(100_000)
        .fetch_all::<TaskCollaboratorRow>()
        .await?;

    Ok(collaborators
        .into_iter()
        .map(|collaborator| collaborator.task_association_associated_id)
        .collect())
}
