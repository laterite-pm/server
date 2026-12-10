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

    const TASK: Uuid = Uuid::from_u128(1);
    const FIRST_PROJECT: Uuid = Uuid::from_u128(2);
    const SECOND_PROJECT: Uuid = Uuid::from_u128(3);

    /// A `notification_type` of `None` covers every type.
    fn preference(
        scope: Option<&str>,
        associated_id: Option<Uuid>,
        notification_type: Option<&str>,
        enabled: bool,
    ) -> NotificationPreference {
        NotificationPreference {
            notification_preference_type: notification_type.map(str::to_string),
            notification_preference_scope: scope.map(str::to_string),
            notification_preference_scope_associated_id: associated_id,
            notification_preference_channel: "inapp".to_string(),
            notification_preference_enabled: enabled,
        }
    }

    fn global(enabled: bool) -> NotificationPreference {
        preference(None, None, None, enabled)
    }

    fn tasks_in(project_id: Uuid, enabled: bool) -> NotificationPreference {
        preference(Some("task"), Some(project_id), None, enabled)
    }

    fn this_task(enabled: bool) -> NotificationPreference {
        preference(Some("task"), Some(TASK), None, enabled)
    }

    fn comments_about(id: Uuid, enabled: bool) -> NotificationPreference {
        preference(Some("task"), Some(id), Some("comment"), enabled)
    }

    fn in_app(preferences: &[NotificationPreference]) -> Option<bool> {
        channel_preference(preferences, "inapp", Some(TASK))
    }

    #[test]
    fn a_task_overrides_its_project() {
        assert_eq!(
            in_app(&[tasks_in(FIRST_PROJECT, false), this_task(true)]),
            Some(true)
        );
        assert_eq!(
            in_app(&[tasks_in(FIRST_PROJECT, true), this_task(false)]),
            Some(false)
        );
    }

    #[test]
    fn a_project_overrides_the_global_setting() {
        assert_eq!(
            in_app(&[global(false), tasks_in(FIRST_PROJECT, true)]),
            Some(true)
        );
        assert_eq!(
            in_app(&[global(true), tasks_in(FIRST_PROJECT, false)]),
            Some(false)
        );
    }

    #[test]
    fn a_type_specific_preference_overrides_an_all_types_one_at_the_same_level() {
        assert_eq!(in_app(&[this_task(false), comments_about(TASK, true)]), Some(true));
        assert_eq!(
            in_app(&[tasks_in(FIRST_PROJECT, false), comments_about(FIRST_PROJECT, true)]),
            Some(true)
        );

        // A more specific resource wins before a more specific type.
        assert_eq!(
            in_app(&[comments_about(FIRST_PROJECT, true), this_task(false)]),
            Some(false)
        );
    }

    #[test]
    fn removing_an_override_restores_inheritance() {
        // Narrowest last: each shorter slice drops one more override.
        let preferences = [global(false), tasks_in(FIRST_PROJECT, true), this_task(false)];

        assert_eq!(in_app(&preferences), Some(false));
        assert_eq!(in_app(&preferences[..2]), Some(true));
        assert_eq!(in_app(&preferences[..1]), Some(false));
        assert_eq!(in_app(&preferences[..0]), None);
    }

    #[test]
    fn conflicting_projects_disable_whatever_the_row_order() {
        let on = || tasks_in(FIRST_PROJECT, true);
        let off = || tasks_in(SECOND_PROJECT, false);

        assert_eq!(in_app(&[on(), off()]), Some(false));
        assert_eq!(in_app(&[off(), on()]), Some(false));
    }
}
