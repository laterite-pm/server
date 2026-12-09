// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, or, Select},
    entities::notifications::NotificationType,
    utils::LateriteError,
    AppState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationChannel {
    InApp,
    Email,
}

impl NotificationChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InApp => "inapp",
            Self::Email => "email",
        }
    }
}

#[derive(FromRow)]
struct NotificationPreference {
    notification_preference_type: Option<String>,
    notification_preference_scope: Option<String>,
    notification_preference_scope_associated_id: Option<Uuid>,
    notification_preference_channel: String,
    notification_preference_enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoredNotificationPreference {
    pub scope: Option<String>,
    pub associated_id: Option<Uuid>,
    pub notification_type: Option<String>,
    pub channel: String,
    pub enabled: bool,
}

fn channel_preference(
    preferences: &[NotificationPreference],
    channel: &str,
    associated_id: Option<Uuid>,
) -> Option<bool> {
    preferences
        .iter()
        .filter(|preference| preference.notification_preference_channel == channel)
        .max_by_key(|preference| {
            (
                preference.notification_preference_scope.is_some(),
                match preference.notification_preference_scope_associated_id {
                    Some(id) if Some(id) == associated_id => 2,
                    Some(_) => 1,
                    None => 0,
                },
                preference.notification_preference_type.is_some(),
                // Conflicting project preferences at the same specificity favor disabling.
                !preference.notification_preference_enabled,
            )
        })
        .map(|preference| preference.notification_preference_enabled)
}

pub async fn list_user_notification_preferences(
    state: &AppState,
    user_id: &Uuid,
) -> Result<Vec<StoredNotificationPreference>, LateriteError> {
    let rows = Select::new("notification_preferences", state)
        .columns([
            "notification_preference_type",
            "notification_preference_scope",
            "notification_preference_scope_associated_id",
            "notification_preference_channel",
            "notification_preference_enabled",
        ])
        .filter(col("notification_preference_user_id").eq(*user_id))
        .fetch_all::<NotificationPreference>()
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let notification_type = match (
                row.notification_preference_scope.as_deref(),
                row.notification_preference_type.as_deref(),
            ) {
                (Some(scope), Some(notification_type)) => {
                    Some(format!("{scope}.{notification_type}"))
                }
                _ => None,
            };

            StoredNotificationPreference {
                scope: row.notification_preference_scope,
                associated_id: row.notification_preference_scope_associated_id,
                notification_type,
                channel: row.notification_preference_channel,
                enabled: row.notification_preference_enabled,
            }
        })
        .collect())
}

pub async fn get_user_notification_channels(
    state: &AppState,
    user_id: &Uuid,
    notification_type: NotificationType,
    associated_id: Option<Uuid>,
) -> Result<Vec<NotificationChannel>, LateriteError> {
    let (scope, notification_type) = notification_type.split_scope();
    let mut query = Select::new("notification_preferences", state)
        .columns([
            "notification_preference_type",
            "notification_preference_scope",
            "notification_preference_scope_associated_id",
            "notification_preference_channel",
            "notification_preference_enabled",
        ])
        .filter(col("notification_preference_user_id").eq(*user_id))
        .filter(col("notification_preference_channel").in_values(&["inapp", "email"]))
        .filter_group(or(&[
            col("notification_preference_type").eq(notification_type),
            col("notification_preference_type").is_null(),
        ]))
        .filter_group(or(&[
            col("notification_preference_scope").eq(scope),
            col("notification_preference_scope").is_null(),
        ]));

    query = match associated_id {
        Some(id) => {
            let mut resource_ids = vec![id];
            if scope == "task" {
                let projects = Select::new("task_associations", state)
                    .columns(["task_association_associated_id"])
                    .filter(col("task_association_task_id").eq(id))
                    .filter(col("task_association_type").eq("project"))
                    .fetch_all::<(Uuid,)>()
                    .await?;
                resource_ids.extend(projects.into_iter().map(|(project_id,)| project_id));
            }
            query.filter_group(or(&[
                col("notification_preference_scope_associated_id").in_values(&resource_ids),
                col("notification_preference_scope_associated_id").is_null(),
            ]))
        }
        None => query.filter(col("notification_preference_scope_associated_id").is_null()),
    };

    let preferences = query.fetch_all::<NotificationPreference>().await?;
    let mut channels = vec![];

    if channel_preference(&preferences, "inapp", associated_id).unwrap_or(true) {
        channels.push(NotificationChannel::InApp);
    }

    if state.mailer.is_some() && channel_preference(&preferences, "email", associated_id).unwrap_or(true) {
        channels.push(NotificationChannel::Email);
    }

    Ok(channels)
}
