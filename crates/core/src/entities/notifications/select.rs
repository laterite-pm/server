// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Join, Order, Select},
    entities::notifications::NotificationType,
    utils::error::LateriteError,
    AppState,
};

/// Deliveries with their notification and the actor's name columns.
pub fn delivery_select<'a>(state: &'a AppState) -> Select<'a> {
    Select::new("notification_deliveries", state)
        .columns(["delivery_id", "delivery_created", "delivery_read_at"])
        .join(Some(
            Join::inner(
                "notifications",
                "delivery_notification_id",
                "notification_id",
            )
            .columns([
                "notification_id",
                "notification_payload",
                "notification_association_type",
                "notification_associated_id",
                "notification_actor_id",
                "notification_created",
            ]),
        ))
        .join(Some(
            Join::left("users", "notification_actor_id", "user_id")
                .from_table("notifications")
                .columns(["first_name", "last_name"]),
        ))
}

pub fn comments_join() -> Join {
    Join::left("comments", "notification_associated_id", "comment_id")
        .from_table("notifications")
        .columns([
            "comment_id",
            "comment_association_type",
            "comment_associated_id",
            "comment_body",
        ])
}

/// Joins `comments` plus the parent comment and its author, exposed under the `parent_` prefix.
pub fn with_comment<'a>(query: Select<'a>, comments: Join, prefix: &str) -> Select<'a> {
    query
        .join(Some(comments))
        .join(Some(
            Join::left("comments", "comment_parent_id", "comment_id")
                .from_table("comments")
                .alias("parent_comment"),
        ))
        .expression(
            format!("{prefix}_parent_comment.comment_body"),
            "parent_comment_body",
        )
        .expression(
            format!("{prefix}_parent_comment.comment_created"),
            "parent_comment_created",
        )
        .join(Some(
            Join::left("users", "comment_user_id", "user_id")
                .from_table("parent_comment")
                .alias("parent_author"),
        ))
        .expression(
            format!("{prefix}_parent_author.first_name"),
            "parent_first_name",
        )
        .expression(
            format!("{prefix}_parent_author.last_name"),
            "parent_last_name",
        )
}

/// The project association of the task joined as `tasks_alias`.
pub fn project_association_join(tasks_alias: &str, alias: &str) -> Join {
    Join::left("task_associations", "task_id", "task_association_task_id")
        .from_table(tasks_alias)
        .alias(alias)
        .filter(col("task_association_type").table(alias).eq("project"))
}

/// The association type of a user's delivery, for picking the detail joins.
/// Fails with `row-not-found` when the delivery is not the user's.
pub async fn delivery_association_type(
    state: &AppState,
    user_id: Uuid,
    delivery_id: Uuid,
) -> Result<NotificationType, LateriteError> {
    #[derive(FromRow)]
    struct DeliveryType {
        notification_association_type: NotificationType,
    }

    Ok(Select::new("notification_deliveries", state)
        .columns(["delivery_id"])
        .join(Some(
            Join::inner(
                "notifications",
                "delivery_notification_id",
                "notification_id",
            )
            .columns(["notification_association_type"]),
        ))
        .filter(col("delivery_id").eq(delivery_id))
        .filter(col("delivery_user_id").eq(user_id))
        .fetch_one::<DeliveryType>()
        .await?
        .notification_association_type)
}

/// The delivery with its notification plus the association-specific rest:
/// comments for task comments, the task for collaborator adds and task
/// status/priority updates, the invite and project for project invites.
pub fn delivery_detail_select<'a>(
    state: &'a AppState,
    association_type: NotificationType,
) -> Select<'a> {
    let mut query = delivery_select(state);

    match association_type {
        NotificationType::TaskComment | NotificationType::TaskCommentMention => {
            query = with_comment(query, comments_join(), &state.config.database.table_prefix);
            query = query
                .join(Some(
                    Join::left("tasks", "comment_associated_id", "task_id")
                        .from_table("comments")
                        .filter(col("comment_association_type").table("comments").eq("task"))
                        .columns(["task_name"]),
                ))
                .join(Some(
                    project_association_join("tasks", "task_associations")
                        .columns(["task_association_associated_id"]),
                ));
        }
        NotificationType::TaskCollaboratorAdd
        | NotificationType::TaskAssigneeSet
        | NotificationType::TaskStatusUpdate
        | NotificationType::TaskPriorityUpdate => {
            query = query
                .join(Some(
                    Join::left("tasks", "notification_associated_id", "task_id")
                        .from_table("notifications")
                        .columns(["task_name"]),
                ))
                .join(Some(
                    project_association_join("tasks", "task_associations")
                        .columns(["task_association_associated_id"]),
                ));
        }
        NotificationType::ProjectInvite => {
            query = query
                .join(Some(
                    Join::left("invites", "notification_associated_id", "invite_id")
                        .from_table("notifications")
                        .columns(["invite_id", "invite_associated_id"]),
                ))
                .join(Some(
                    Join::left("projects", "invite_associated_id", "project_id")
                        .from_table("invites")
                        .columns(["project_name"]),
                ));
        }
    }

    query
}

/// A user's deliveries, newest first.
/// Every association type's joins are present, gated in their ON clauses, with the task
/// columns coalesced across the comment path and the collaborator/status/priority path.
pub fn user_deliveries_select<'a>(state: &'a AppState, user_id: Uuid) -> Select<'a> {
    let prefix = &state.config.database.table_prefix;
    let comments = comments_join().filter(
        col("notification_association_type")
            .table("notifications")
            .in_values(&[
                NotificationType::TaskComment.as_str(),
                NotificationType::TaskCommentMention.as_str(),
            ]),
    );

    with_comment(delivery_select(state), comments, prefix)
        .join(Some(
            Join::left("tasks", "comment_associated_id", "task_id")
                .from_table("comments")
                .filter(col("comment_association_type").table("comments").eq("task")),
        ))
        .join(Some(
            Join::left("tasks", "notification_associated_id", "task_id")
                .from_table("notifications")
                .alias("assoc_task")
                .filter(
                    col("notification_association_type")
                        .table("notifications")
                        .in_values(&[
                            NotificationType::TaskCollaboratorAdd.as_str(),
                            NotificationType::TaskAssigneeSet.as_str(),
                            NotificationType::TaskStatusUpdate.as_str(),
                            NotificationType::TaskPriorityUpdate.as_str(),
                        ]),
                ),
        ))
        .join(Some(
            Join::left("invites", "notification_associated_id", "invite_id")
                .from_table("notifications")
                .columns(["invite_id", "invite_associated_id", "invite_status", "invite_responded"])
                .filter(
                    col("notification_association_type")
                        .table("notifications")
                        .eq(NotificationType::ProjectInvite.as_str()),
                ),
        ))
        .join(Some(
            Join::left("projects", "invite_associated_id", "project_id")
                .from_table("invites")
                .columns(["project_name"]),
        ))
        .expression(
            format!("COALESCE({prefix}_tasks.task_name, {prefix}_assoc_task.task_name)"),
            "task_name",
        )
        .join(Some(project_association_join("tasks", "task_project")))
        .join(Some(project_association_join("assoc_task", "assoc_task_project")))
        .expression(
            format!(
                "COALESCE({prefix}_task_project.task_association_associated_id, {prefix}_assoc_task_project.task_association_associated_id)"
            ),
            "task_association_associated_id",
        )
        .filter(col("delivery_user_id").eq(user_id))
        .order_by(vec!["delivery_created".to_string()])
        .order(Order::Desc)
}

#[derive(FromRow)]
struct UnreadCount {
    unread: i64,
}

pub async fn unread_delivery_count(state: &AppState, user_id: Uuid) -> Result<i64, LateriteError> {
    let row = Select::new("notification_deliveries", state)
        .columns(Vec::<&str>::new())
        .expression("COUNT(*)", "unread")
        .filter(col("delivery_user_id").eq(user_id))
        .filter(col("delivery_read_at").is_null())
        .fetch_one::<UnreadCount>()
        .await?;

    Ok(row.unread)
}
