// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use laterite_core::{
    database::query::{col, Join, Order, Select, Subquery},
    entities::users::has_permissions,
    AppState,
};

use super::TaskAssociationType;

pub(super) const USER_COLUMNS: [&str; 3] = ["user_id", "first_name", "last_name"];

const TASK_COLUMNS: [&str; 8] = [
    "task_id",
    "task_name",
    "task_description",
    "task_due_start",
    "task_due_end",
    "task_closed",
    "task_creator_id",
    "task_created",
];

/// The tasks of `associated_id` as every group renders them. The caller
/// narrows it down to a single group and adds paging.
pub(super) async fn grouped_tasks<'a>(
    state: &'a AppState,
    user_id: &Uuid,
    association_type: &TaskAssociationType,
    associated_id: Uuid,
    search: &str,
) -> Select<'a> {
    let select = Select::new("task_associations", state)
        .column("task_association_id")
        .column("task_association_status")
        .column("task_association_order_key")
        .filter(
            col("task_association_associated_id")
                .table("task_associations")
                .eq(associated_id),
        )
        .filter(
            col("task_association_type")
                .table("task_associations")
                .eq(association_type.to_string()),
        )
        .filter(col("task_name").table("tasks").ilike(search.to_string()))
        .join(Some(
            Join::left("tasks", "task_association_task_id", "task_id")
                .columns(TASK_COLUMNS)
                .filter(col("task_trashed").is_null()),
        ))
        // The task's assignee association, joined as `user_assoc`, and the
        // user behind it
        .join(Some(
            Join::left("task_associations", "task_association_task_id", "task_id")
                .alias("user_assoc")
                .from_table("user_assoc")
                .to_table("tasks")
                .filter(
                    col("task_association_type")
                        .table("user_assoc")
                        .eq("assignee"),
                ),
        ))
        .join(Some(
            Join::left("users", "task_association_associated_id", "user_id")
                .from_table("user_assoc")
                .columns(USER_COLUMNS),
        ));

    let (mut select, status_table) = match association_type {
        TaskAssociationType::Assignee => (select.join(Some(project_association())), "extra_assoc"),
        TaskAssociationType::Project => (select, "user_assoc"),
    };

    select = select
        .join(Some(
            Join::left("status", "task_association_status", "status_id")
                .from_table(status_table)
                .columns(["status_id", "status_name", "status_color"]),
        ))
        .subquery(
            Subquery::count("comments", "task_id", "comment_associated_id").from_table("tasks"),
            "comment_count",
        )
        .subquery(
            Subquery::count("task_associations", "task_id", "task_association_associated_id")
                .alias("subtask_assoc")
                .from_table("tasks")
                .filter(
                    col("task_association_type")
                        .table("subtask_assoc")
                        .eq("task"),
                )
                .join(
                    Join::inner("tasks", "task_association_task_id", "task_id")
                        .alias("subtask")
                        .columns(Vec::<&str>::new())
                        .filter(col("task_trashed").table("subtask").is_null()),
                ),
            "subtask_count",
        );

    if !has_permissions(*user_id, &[associated_id], &["tasks:read"], state)
        .await
        .unwrap_or(false)
    {
        select = select.join(Some(
            Join::inner("task_associations", "task_association_task_id", "task_id")
                .alias("collab_assoc")
                .from_table("collab_assoc")
                .to_table("tasks")
                .columns(Vec::<&str>::new())
                .filter(
                    col("task_association_type")
                        .table("collab_assoc")
                        .eq("user"),
                )
                .filter(
                    col("task_association_associated_id")
                        .table("collab_assoc")
                        .eq(*user_id),
                ),
        ));
    }

    select
}

/// The task's first project association. Its status is selected under the name
/// the base association uses, taking its place in the response.
pub(crate) fn project_association() -> Join {
    Join::left_lateral("task_associations", "task_id", "task_association_task_id")
        .alias("extra_assoc")
        .from_table("tasks")
        .columns(["task_association_status"])
        .filter(
            col("task_association_type")
                .table("extra_assoc")
                .eq("project"),
        )
        .order_by("task_association_order_key")
        .order(Order::Asc)
        .collate("C")
        .limit(1)
}
