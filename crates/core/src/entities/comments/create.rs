// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use serde_json::Value;
use sqlx::prelude::FromRow;
use std::collections::HashSet;
use std::str::FromStr;
use uuid::Uuid;

use crate::{
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    actor::Actor,
    entities::comments::CommentAssociationType,
    database::query::{col, Insert, Select},
    editor::get_editor_mentions,
    entities::notifications::{Notification, NotificationPayloadColor, NotificationType},
    entities::tasks::{
        ensure_task_access, get_task_collaborators, get_task_permission_associated_ids,
        task_exists, TaskCollaborators,
    },
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

#[derive(FromRow, Debug)]
struct ReturningComment {
    comment_id: Uuid,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreateCommentData {
    pub comment_association_type: CommentAssociationType,
    pub comment_associated_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment_parent_id: Option<Uuid>,
    pub comment_body: Value,
}

pub async fn create_comment(
    state: &AppState,
    data: &CreateCommentData,
    user_id: Uuid,
) -> Result<Uuid, LateriteError> {
    let notification_mentions: Vec<Uuid> = get_editor_mentions(&data.comment_body)
        .iter()
        .filter_map(|m| Uuid::from_str(&m.user_id).ok())
        .filter(|id| *id != user_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    let (mut collaborators, new_collaborators) = match data.comment_association_type {
        CommentAssociationType::Task => {
            task_exists(state, data.comment_associated_id).await?;
            ensure_task_access(state, Some(data.comment_associated_id), user_id).await?;

            let resource_ids =
                get_task_permission_associated_ids(state, data.comment_associated_id).await?;
            ensure_permissions(user_id, &resource_ids, &["tasks:comment"], state).await?;

            let collaborators = get_task_collaborators(state, &data.comment_associated_id).await?;
            let new_collaborators: Vec<Uuid> = notification_mentions
                .iter()
                .copied()
                .filter(|id| !collaborators.contains(id))
                .collect();

            // Mentioning a non-collaborator adds them to the task, which grants
            // read access and therefore requires `tasks:update`.
            if !new_collaborators.is_empty() {
                ensure_permissions(user_id, &resource_ids, &["tasks:update"], state).await?;
            }

            (collaborators, new_collaborators)
        }
    };

    let mut insert = Insert::new("comments", state)
        .entity_column("comment_id")
        .set(
            "comment_association_type",
            data.comment_association_type.clone(),
        )
        .set("comment_associated_id", data.comment_associated_id)
        .set("comment_user_id", user_id)
        .set("comment_body", data.comment_body.clone())
        .returning("comment_id");

    if let Some(parent_id) = data.comment_parent_id {
        insert = insert.set("comment_parent_id", parent_id);
    }

    let comment = insert.fetch_one::<ReturningComment>().await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Comment,
        log_action: "create".to_string(),
        log_entity_id: comment.comment_id,
        log_associated_id: Some(data.comment_associated_id),
        log_meta: None,
        log_user_id: Actor::user(user_id)?,
    }
    .insert(state)
    .await?;

    let mut notification_receivers = match data.comment_association_type {
        CommentAssociationType::Task => {
            collaborators.retain(|id| *id != user_id);

            if !new_collaborators.is_empty() {
                TaskCollaborators::new(
                    data.comment_associated_id,
                    user_id,
                    new_collaborators.clone(),
                )
                .mentioned_in(comment.comment_id)
                .silent()
                .create(state)
                .await?;

                // Users added as collaborators through a comment mention get
                // `tasks:comment` on that task so they can reply. Written directly
                // instead of through `grant_permissions`, which requires
                // `users:grant-permissions`.
                for mentioned_id in &new_collaborators {
                    let already_granted = Select::new("user_permissions", state)
                        .filter(col("user_id").eq(*mentioned_id))
                        .filter(col("permission").eq("tasks:comment"))
                        .filter(col("resource_id").eq(data.comment_associated_id))
                        .exists()
                        .await?;

                    if !already_granted {
                        Insert::new("user_permissions", state)
                            .set("user_id", *mentioned_id)
                            .set("permission", "tasks:comment")
                            .set("resource_id", data.comment_associated_id)
                            .execute()
                            .await?;
                    }
                }
            }

            collaborators
        }
    };

    notification_receivers.retain(|id| !notification_mentions.contains(id));

    if !notification_receivers.is_empty() {
        Notification::new(NotificationType::TaskComment, Actor::user(user_id)?)
            .recipients(notification_receivers)
            .association(comment.comment_id)
            .task(data.comment_associated_id)
            .icon("check")
            .color(NotificationPayloadColor::Notice)
            .create(state)
            .await?;
    }

    if !notification_mentions.is_empty() {
        Notification::new(NotificationType::TaskCommentMention, Actor::user(user_id)?)
            .recipients(notification_mentions)
            .association(comment.comment_id)
            .task(data.comment_associated_id)
            .icon("at-sign")
            .color(NotificationPayloadColor::Notice)
            .create(state)
            .await?;
    }

    Ok(comment.comment_id)
}
