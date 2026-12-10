// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use uuid::Uuid;

use crate::{
    database::query::{col, Delete},
    utils::LateriteError,
    AppState,
};

use super::{NotificationChannel, NotificationType};

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum NotificationPreferenceScope {
    One(String),
    Many(Vec<String>),
}

#[derive(Debug, Clone, Deserialize)]
pub struct NotificationPreferenceUpdate {
    pub scope: Option<NotificationPreferenceScope>,
    pub associated_id: Option<Uuid>,
    pub notification_type: Option<NotificationType>,
    pub channel: NotificationChannel,
    /// `None` removes the override so the broader preference applies.
    pub enabled: Option<bool>,
}

impl NotificationPreferenceUpdate {
    fn validate_scope(value: &str) -> Result<&str, LateriteError> {
        if value.is_empty() || value.trim() != value || value.chars().count() > 50 {
            return Err(LateriteError {
                message: "The scope must contain 1 to 50 characters without surrounding whitespace"
                    .to_owned(),
                error: "invalid-notification-preference".to_owned(),
            });
        }
        Ok(value)
    }

    fn scopes_and_type(&self) -> Result<Vec<(Option<&str>, Option<&str>)>, LateriteError> {
        let scopes = match &self.scope {
            None => Vec::new(),
            Some(NotificationPreferenceScope::One(scope)) => vec![Self::validate_scope(scope)?],
            Some(NotificationPreferenceScope::Many(scopes)) => {
                if scopes.is_empty() {
                    return Err(LateriteError {
                        message: "The scope list must contain at least one scope".to_owned(),
                        error: "invalid-notification-preference".to_owned(),
                    });
                }
                scopes
                    .iter()
                    .map(|scope| Self::validate_scope(scope))
                    .collect::<Result<Vec<_>, _>>()?
            }
        };

        match self.notification_type {
            Some(notification_type) => {
                let (type_scope, notification_type) = notification_type.split_scope();
                for scope in &scopes {
                    if *scope != type_scope {
                        return Err(LateriteError {
                            message: "The scope does not match the notification type".to_owned(),
                            error: "invalid-notification-preference".to_owned(),
                        });
                    }
                }
                Ok(vec![(Some(type_scope), Some(notification_type))])
            }
            None => {
                if scopes.is_empty() {
                    if self.associated_id.is_some() {
                        return Err(LateriteError {
                            message: "An associated ID requires a scope".to_owned(),
                            error: "invalid-notification-preference".to_owned(),
                        });
                    }
                    return Ok(vec![(None, None)]);
                }
                Ok(scopes
                    .into_iter()
                    .map(|scope| (Some(scope), None))
                    .collect())
            }
        }
    }
}

pub async fn update_user_notification_preferences(
    state: &AppState,
    user_id: &Uuid,
    updates: &[NotificationPreferenceUpdate],
) -> Result<(), LateriteError> {
    let targets = updates
        .iter()
        .map(NotificationPreferenceUpdate::scopes_and_type)
        .collect::<Result<Vec<_>, _>>()?;
    if updates.is_empty() {
        return Ok(());
    }

    let prefix = &state.config.database.table_prefix;
    let table = format!("{prefix}_notification_preferences");
    let mut tx = state.db_pool.begin().await?;

    for (update, targets) in updates.iter().zip(targets) {
        for (scope, notification_type) in targets {
            if let Some(enabled) = update.enabled {
                if let Some(associated_id) = update.associated_id {
                    let resource_matches = sqlx::query_scalar::<_, bool>(&format!(
                        "SELECT EXISTS (SELECT 1 FROM {prefix}_resources WHERE resource_id = $1)"
                    ))
                    .bind(associated_id)
                    .fetch_one(&mut *tx)
                    .await?;

                    if !resource_matches {
                        return Err(LateriteError {
                            message:
                                "The associated resource does not exist or does not match the scope"
                                    .to_owned(),
                            error: "invalid-notification-preference".to_owned(),
                        });
                    }
                }

                if let (Some(scope), None) = (scope, notification_type) {
                    // A preference for every type replaces the single-type ones at
                    // its level
                    let resource = col("notification_preference_scope_associated_id");

                    let mut delete = Delete::new("notification_preferences", state)
                        .filter(col("notification_preference_user_id").eq(*user_id))
                        .filter(col("notification_preference_scope").eq(scope.to_string()))
                        .filter(col("notification_preference_channel").eq(update.channel.as_str()))
                        .filter(col("notification_preference_type").is_not_null());

                    delete = match update.associated_id {
                        Some(associated_id) => delete.filter(resource.eq(associated_id)),
                        None => delete.filter(resource.is_null()),
                    };

                    delete.execute_with(&mut *tx).await?;
                }

                let mut columns = vec![
                    "notification_preference_user_id",
                    "notification_preference_channel",
                ];
                let mut conditions = Vec::new();
                for (column, present) in [
                    ("notification_preference_scope", scope.is_some()),
                    (
                        "notification_preference_scope_associated_id",
                        update.associated_id.is_some(),
                    ),
                    ("notification_preference_type", notification_type.is_some()),
                ] {
                    if present {
                        columns.push(column);
                    }
                    conditions.push(format!(
                        "{column} IS {}NULL",
                        if present { "NOT " } else { "" }
                    ));
                }

                let sql = format!(
                "INSERT INTO {table} (notification_preference_user_id, notification_preference_scope, \
                 notification_preference_scope_associated_id, notification_preference_type, \
                 notification_preference_channel, notification_preference_enabled) \
                 VALUES ($1, $2, $3, $4, $5, $6) \
                 ON CONFLICT ({}) WHERE {} \
                 DO UPDATE SET notification_preference_enabled = EXCLUDED.notification_preference_enabled",
                columns.join(", "),
                conditions.join(" AND "),
            );
                sqlx::query(&sql)
                    .bind(user_id)
                    .bind(scope)
                    .bind(update.associated_id)
                    .bind(notification_type)
                    .bind(update.channel.as_str())
                    .bind(enabled)
                    .execute(&mut *tx)
                    .await?;
            } else {
                sqlx::query(&format!(
                    "DELETE FROM {table} WHERE notification_preference_user_id = $1 \
                 AND notification_preference_scope IS NOT DISTINCT FROM $2 \
                 AND notification_preference_scope_associated_id IS NOT DISTINCT FROM $3 \
                 AND notification_preference_type IS NOT DISTINCT FROM $4 \
                 AND notification_preference_channel = $5"
                ))
                .bind(user_id)
                .bind(scope)
                .bind(update.associated_id)
                .bind(notification_type)
                .bind(update.channel.as_str())
                .execute(&mut *tx)
                .await?;
            }
        }
    }

    tx.commit().await?;
    Ok(())
}
