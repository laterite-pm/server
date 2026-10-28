// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::database::query::{col, Join, Select};
use crate::entities::resources::DeleteSummary;
use crate::entities::tasks::delete_tasks;
use crate::runner::utils::get_cutoff;
use crate::utils::error::LateriteError;
use crate::AppState;

#[derive(FromRow)]
struct TrashedTask {
    task_id: Uuid,
}

pub async fn process_trash(state: &AppState) -> Result<DeleteSummary, LateriteError> {
    let cutoff = get_cutoff(state.config.tasks.trash_retention_days);

    let tasks = Select::new("tasks", state)
        .columns(["task_id"])
        .join(Some(
            Join::left("task_associations", "task_id", "task_association_task_id")
                .alias("parent_assoc")
                .columns(Vec::<&str>::new())
                .filter(
                    col("task_association_type")
                        .table("parent_assoc")
                        .eq("task"),
                ),
        ))
        .join(Some(
            Join::left("tasks", "task_association_associated_id", "task_id")
                .alias("parent")
                .from_table("parent_assoc")
                .columns(Vec::<&str>::new())
                .filter(col("task_trashed").table("parent").lt(cutoff)),
        ))
        .filter(col("task_trashed").table("tasks").lt(cutoff))
        .filter(col("task_id").table("parent").is_null())
        .fetch_all::<TrashedTask>()
        .await?;

    let mut summary = DeleteSummary::default();

    for task in tasks {
        let result = async {
            let mut tx = state.db_pool.begin().await?;
            let deleted = delete_tasks(&mut tx, state, &[task.task_id]).await?;
            tx.commit().await?;
            Ok::<_, LateriteError>(deleted)
        }
        .await;

        match result {
            Ok(deleted) => summary += deleted,
            Err(e) => log::error!("Failed to delete task {}: {}", task.task_id, e),
        }
    }

    Ok(summary)
}
