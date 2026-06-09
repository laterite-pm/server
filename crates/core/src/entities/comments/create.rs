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
    database::query::Insert,
    editor::get_editor_mentions,
    entities::notifications::{Notification, NotificationPayloadColor, NotificationType},
    entities::tasks::{get_task_collaborators, TaskCollaborators},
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

    let notification_mentions: Vec<Uuid> = get_editor_mentions(&data.comment_body)
        .iter()
        .filter_map(|m| Uuid::from_str(&m.user_id).ok())
        .filter(|id| *id != user_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    let mut notification_receivers = match data.comment_association_type {
        CommentAssociationType::Task => {
            let mut collaborators =
                get_task_collaborators(state, &data.comment_associated_id).await?;

            collaborators.retain(|id| *id != user_id);

            if !notification_mentions.is_empty() {
                TaskCollaborators::new(
                    data.comment_associated_id,
                    user_id,
                    notification_mentions.clone(),
                )
                .mentioned_in(comment.comment_id)
                .silent()
                .create(state)
                .await?;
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
