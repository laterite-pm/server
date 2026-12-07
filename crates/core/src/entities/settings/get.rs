// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::{Map, Value};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use super::keys::Setting;
use crate::{
    database::query::{col, Select},
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

#[derive(FromRow)]
struct SettingRow {
    setting_key: String,
    setting_value: Value,
}

pub async fn get_settings(
    state: &AppState,
    user_id: &Uuid,
) -> Result<Map<String, Value>, LateriteError> {
    ensure_permissions(*user_id, &[], &["settings:read"], state).await?;

    let rows = Select::new("settings", state)
        .columns(["setting_key", "setting_value"])
        .filter(col("setting_associated_id").is_null())
        .limit(None)
        .fetch_all::<SettingRow>()
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| (row.setting_key, row.setting_value))
        .collect())
}

/// Internal read without a permission check. `None` when the setting is unset
/// or the stored value no longer parses as `S::Value`.
pub async fn get_setting<S: Setting>(state: &AppState) -> Result<Option<S::Value>, LateriteError> {
    let rows = Select::new("settings", state)
        .column("setting_value")
        .filter(col("setting_key").eq(S::KEY))
        .filter(col("setting_associated_id").is_null())
        .fetch_all::<(Value,)>()
        .await?;

    Ok(rows
        .into_iter()
        .next()
        .and_then(|(value,)| serde_json::from_value(value).ok()))
}
