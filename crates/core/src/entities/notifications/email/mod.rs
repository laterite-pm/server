// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod notification;
mod projectinvite;
mod taskassigneeset;
mod taskcollaboratoradd;
mod taskcomment;
mod taskpriorityupdate;
mod taskstatusupdate;

use serde_json::Value;
use uuid::Uuid;

use crate::{
    mail::send_email, entities::notifications::NotificationType, entities::users::display_name, utils::LateriteError, AppState,
};

use notification::Notification;

/// Notifications without an email template, or missing the data it needs, are skipped.
pub async fn send_notification_email(
    state: &AppState,
    user_id: Uuid,
    notification: &Value,
) -> Result<(), LateriteError> {
    let notification = Notification(notification);
    let app_url = state.config.server.app_url.as_str();

    let mail = match notification.text("notification_association_type") {
        Some(value) if value == NotificationType::TaskComment.as_str() => {
            taskcomment::email(&notification, app_url)
        }
        Some(value) if value == NotificationType::TaskCommentMention.as_str() => {
            taskcomment::mention_email(&notification, app_url)
        }
        Some(value) if value == NotificationType::TaskCollaboratorAdd.as_str() => {
            taskcollaboratoradd::email(&notification, app_url)
        }
        Some(value) if value == NotificationType::TaskAssigneeSet.as_str() => {
            taskassigneeset::email(&notification, app_url)
        }
        Some(value) if value == NotificationType::TaskStatusUpdate.as_str() => {
            taskstatusupdate::email(&notification, app_url)
        }
        Some(value) if value == NotificationType::TaskPriorityUpdate.as_str() => {
            taskpriorityupdate::email(&notification, app_url)
        }
        Some(value) if value == NotificationType::ProjectInvite.as_str() => {
            projectinvite::email(&notification, app_url)
        }
        _ => None,
    };

    match mail {
        Some(mail) => {
            let mail = if let Some(name) = display_name(
                notification.text("first_name"),
                notification.text("last_name"),
            ) {
                mail.sender_name(format!("{name} (via Laterite)"))
            } else {
                mail
            };
            send_email(state, user_id, mail).await
        }
        None => Ok(()),
    }
}
