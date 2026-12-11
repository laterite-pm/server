// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Serialize;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Join, Select, Subquery},
    utils::error::LateriteError,
    AppState,
};

#[derive(Serialize, FromRow, Debug)]
pub struct SharedWithUser {
    /// Tasks both users collaborate on that are neither closed nor trashed.
    pub open_tasks: i64,
    /// Projects both users are a member of that are neither archived nor trashed.
    pub projects: i64,
}

/// Counts what `user_id` shares with `other_user_id`. Only counts tasks and
/// projects `user_id` is on, so the counts reveal nothing they can't already see.
pub async fn get_shared_with_user(
    state: &AppState,
    user_id: &Uuid,
    other_user_id: &Uuid,
) -> Result<SharedWithUser, LateriteError> {
    // Both counts start from the user's own row so they come back in one
    // query. The self-joins are answered from the partial unique indexes on
    // the 'user' associations.
    Select::new("users", state)
        .columns(Vec::<&str>::new())
        .filter(col("user_id").eq(*user_id))
        .subquery(
            Subquery::count("task_associations", "user_id", "task_association_associated_id")
                .alias("my_tasks")
                .filter(col("task_association_type").table("my_tasks").eq("user"))
                .join(
                    Join::inner(
                        "task_associations",
                        "task_association_task_id",
                        "task_association_task_id",
                    )
                    .alias("their_tasks")
                    .columns(Vec::<&str>::new())
                    .filter(
                        col("task_association_associated_id")
                            .table("their_tasks")
                            .eq(*other_user_id),
                    )
                    .filter(col("task_association_type").table("their_tasks").eq("user")),
                )
                .join(
                    Join::inner("tasks", "task_association_task_id", "task_id")
                        .columns(Vec::<&str>::new())
                        .filter(col("task_closed").table("tasks").is_null())
                        .filter(col("task_trashed").table("tasks").is_null()),
                ),
            "open_tasks",
        )
        .subquery(
            Subquery::count(
                "project_associations",
                "user_id",
                "project_association_associated_id",
            )
            .alias("my_projects")
            .filter(col("project_association_type").table("my_projects").eq("user"))
            .join(
                Join::inner(
                    "project_associations",
                    "project_association_project_id",
                    "project_association_project_id",
                )
                .alias("their_projects")
                .columns(Vec::<&str>::new())
                .filter(
                    col("project_association_associated_id")
                        .table("their_projects")
                        .eq(*other_user_id),
                )
                .filter(col("project_association_type").table("their_projects").eq("user")),
            )
            .join(
                Join::inner("projects", "project_association_project_id", "project_id")
                    .columns(Vec::<&str>::new())
                    .filter(col("project_archived").table("projects").is_null())
                    .filter(col("project_trashed").table("projects").is_null()),
            ),
            "projects",
        )
        .fetch_one::<SharedWithUser>()
        .await
}
