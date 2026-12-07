// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Select},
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
    let collaborators = Select::new("task_associations", state)
        .columns(["task_association_associated_id"])
        .filter(col("task_association_task_id").eq(*task_id))
        .filter(col("task_association_type").eq("user"))
        .limit(100_000)
        .fetch_all::<TaskCollaboratorRow>()
        .await?;

    Ok(collaborators
        .into_iter()
        .map(|collaborator| collaborator.task_association_associated_id)
        .collect())
}
