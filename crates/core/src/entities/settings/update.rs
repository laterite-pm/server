// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::{Map, Value};
use uuid::Uuid;

use super::keys::{ProjectCreatorRole, Setting};
use crate::{entities::users::ensure_permissions, utils::error::LateriteError, AppState};

/// Upserts every supplied key; a null value removes the setting. Keys that are
/// not supplied are left unchanged.
pub async fn update_settings(
    state: &AppState,
    data: &Map<String, Value>,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    ensure_permissions(*user_id, &[], &["settings:update"], state).await?;

    for (key, value) in data {
        match key.as_str() {
            ProjectCreatorRole::KEY => ProjectCreatorRole::validate_json(state, value).await?,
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
    let delete_sql = format!("DELETE FROM {table} WHERE setting_key = $1 AND setting_associated_id IS NULL");
    let upsert_sql = format!(
        "INSERT INTO {table} (setting_key, setting_value) VALUES ($1, $2) \
         ON CONFLICT (setting_key) WHERE setting_associated_id IS NULL \
         DO UPDATE SET setting_value = EXCLUDED.setting_value"
    );

    let mut tx = state.db_pool.begin().await?;

    for (key, value) in data {
        if value.is_null() {
            sqlx::query(&delete_sql)
                .bind(key)
                .execute(&mut *tx)
                .await?;
        } else {
            sqlx::query(&upsert_sql)
                .bind(key)
                .bind(value)
                .execute(&mut *tx)
                .await?;
        }
    }

    tx.commit().await?;

    Ok(())
}
