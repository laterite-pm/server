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

#[cfg(test)]
mod tests {
    use super::*;

    fn preference(
        scope: Option<&str>,
        associated_id: Option<Uuid>,
        notification_type: Option<&str>,
        channel: &str,
        enabled: bool,
    ) -> NotificationPreference {
        NotificationPreference {
            notification_preference_scope: scope.map(str::to_owned),
            notification_preference_scope_associated_id: associated_id,
            notification_preference_type: notification_type.map(str::to_owned),
            notification_preference_channel: channel.to_owned(),
            notification_preference_enabled: enabled,
        }
    }

    #[test]
    fn task_overrides_project_and_removing_overrides_restores_inheritance() {
        let task_id = Uuid::new_v4();
        let project_id = Uuid::new_v4();
        let mut preferences = vec![
            preference(None, None, None, "email", false),
            preference(Some("task"), None, Some("comment"), "email", true),
            preference(Some("task"), Some(project_id), Some("comment"), "email", false),
            preference(Some("task"), Some(task_id), None, "email", true),
        ];

        for expected in [Some(true), Some(false), Some(true), Some(false), None] {
            assert_eq!(channel_preference(&preferences, "email", Some(task_id)), expected);
            preferences.pop();
        }
    }

    #[test]
    fn project_all_types_overrides_global_type_preference() {
        let task_id = Uuid::new_v4();
        let preferences = vec![
            preference(Some("task"), Some(Uuid::new_v4()), None, "inapp", false),
            preference(Some("task"), None, Some("comment"), "inapp", true),
        ];

        assert_eq!(channel_preference(&preferences, "inapp", Some(task_id)), Some(false));
        assert_eq!(channel_preference(&preferences, "email", Some(task_id)), None);
    }

    #[test]
    fn project_type_preference_overrides_project_all_types() {
        let task_id = Uuid::new_v4();
        let project_id = Uuid::new_v4();
        let preferences = vec![
            preference(Some("task"), Some(project_id), Some("comment"), "email", true),
            preference(Some("task"), Some(project_id), None, "email", false),
        ];

        assert_eq!(channel_preference(&preferences, "email", Some(task_id)), Some(true));
    }

    #[test]
    fn conflicting_projects_disable_regardless_of_row_order() {
        let task_id = Uuid::new_v4();
        let mut preferences = vec![
            preference(Some("task"), Some(Uuid::new_v4()), None, "email", false),
            preference(Some("task"), Some(Uuid::new_v4()), None, "email", true),
        ];

        assert_eq!(channel_preference(&preferences, "email", Some(task_id)), Some(false));
        preferences.reverse();
        assert_eq!(channel_preference(&preferences, "email", Some(task_id)), Some(false));
    }
}
