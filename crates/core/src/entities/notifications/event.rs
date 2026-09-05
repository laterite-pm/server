// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use log::warn;
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::{
    database::{query::col, query_v1::JsonRow},
    entities::notifications::{
        email::send_notification_email, get_user_notification_channels,
        select::{delivery_association_type, delivery_detail_select},
        NotificationChannel, NotificationType,
    },
    utils::LateriteError,
    AppState,
};

#[derive(Clone, Debug, Serialize)]
pub struct NotificationEvent {
    pub user_id: Uuid,
    pub notification: Value,
}

pub async fn dispatch_notification(
    state: &AppState,
    user_id: Uuid,
    delivery_id: Uuid,
) -> Result<(), LateriteError> {
    let association_type =
        delivery_association_type(state, user_id, delivery_id).await?;

    let query = delivery_detail_select(state, association_type)
        .filter(col("delivery_id").eq(delivery_id))
        .filter(col("delivery_user_id").eq(user_id));

    let notification = query.fetch_one::<JsonRow>().await?;

    let event = NotificationEvent {
        user_id,
        notification: notification.0,
    };

    let associated_id = match association_type {
        NotificationType::TaskComment | NotificationType::TaskCommentMention => {
            serde_json::from_value::<Option<Uuid>>(
                event.notification["comment_associated_id"].clone(),
            )?
        }
        NotificationType::TaskCollaboratorAdd
        | NotificationType::TaskAssigneeSet
        | NotificationType::TaskStatusUpdate
        | NotificationType::TaskPriorityUpdate => serde_json::from_value::<Option<Uuid>>(
            event.notification["notification_associated_id"].clone(),
        )?,
        NotificationType::ProjectInvite => serde_json::from_value::<Option<Uuid>>(
            event.notification["invite_associated_id"].clone(),
        )?,
    };

    for channel in
        get_user_notification_channels(state, &user_id, association_type, associated_id).await?
    {
        match channel {
            NotificationChannel::InApp => {
                let _ = state.notification_events.send(event.clone());
            }
            NotificationChannel::Email => {
                if let Err(e) = send_notification_email(state, user_id, &event.notification).await {
                    warn!(
                        "Failed to email notification {} to {}: {}",
                        delivery_id, user_id, e
                    );
                    return Err(e);
                }
            }
        }
    }

    Ok(())
}
