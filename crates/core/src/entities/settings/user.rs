// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::{Map, Value};
use uuid::Uuid;

use super::keys::{
    Setting, TaskListCompact, TaskListDisplayStyle, TaskListShowCheckboxes, Theme,
    ThemeDarkChrome, ThemeVariant,
};
use crate::{
    database::query::{col, Select},
    utils::error::LateriteError,
    AppState,
};

pub async fn get_user_settings(
    state: &AppState,
    user_id: &Uuid,
) -> Result<Map<String, Value>, LateriteError> {
    let rows = Select::new("settings", state)
        .columns(["setting_key", "setting_value"])
        .filter(col("setting_associated_id").eq(*user_id))
        .limit(None)
        .fetch_all::<(String, Value)>()
        .await?;

    Ok(rows.into_iter().collect())
}

/// Upserts every supplied key for the user; a null value removes the setting.
/// Keys that are not supplied are left unchanged.
pub async fn update_user_settings(
    state: &AppState,
    data: &Map<String, Value>,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    for (key, value) in data {
        match key.as_str() {
            TaskListDisplayStyle::KEY => TaskListDisplayStyle::validate_json(state, value).await?,
            TaskListCompact::KEY => TaskListCompact::validate_json(state, value).await?,
            TaskListShowCheckboxes::KEY => {
                TaskListShowCheckboxes::validate_json(state, value).await?
            }
            Theme::KEY => Theme::validate_json(state, value).await?,
            ThemeVariant::KEY => ThemeVariant::validate_json(state, value).await?,
            ThemeDarkChrome::KEY => ThemeDarkChrome::validate_json(state, value).await?,
            _ => {
                return Err(LateriteError {
                    message: format!("Unknown setting '{}'", key),
                    error: "unknown-setting".to_string(),
                })
            }
        }
    }

    let prefix = &state.config.database.table_prefix;
    let table = format!("{prefix}_settings");
    let delete_sql =
        format!("DELETE FROM {table} WHERE setting_key = $1 AND setting_associated_id = $2");
    let upsert_sql = format!(
        "INSERT INTO {table} (setting_key, setting_associated_id, setting_value) VALUES ($1, $2, $3) \
         ON CONFLICT (setting_key, setting_associated_id) WHERE setting_associated_id IS NOT NULL \
         DO UPDATE SET setting_value = EXCLUDED.setting_value"
    );

    let mut tx = state.db_pool.begin().await?;

    for (key, value) in data {
        if value.is_null() {
            sqlx::query(&delete_sql)
                .bind(key)
                .bind(user_id)
                .execute(&mut *tx)
                .await?;
        } else {
            sqlx::query(&upsert_sql)
                .bind(key)
                .bind(user_id)
                .bind(value)
                .execute(&mut *tx)
                .await?;
        }
    }

    tx.commit().await?;

    Ok(())
}
