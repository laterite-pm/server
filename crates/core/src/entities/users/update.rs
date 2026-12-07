// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use log::error;
use serde_json::json;
use uuid::Uuid;

use crate::{
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        actor::Actor,
        database::query::{col, Select, Update},
        entities::users::{self},
    },
    utils::error::LateriteError,
    AppState,
};

pub async fn update_user(
    state: &AppState,
    target_user_id: &Uuid,
    user_id: &Uuid,
    data: &users::User,
) -> Result<(), LateriteError> {
    users::user_exists(state, target_user_id).await?;

    let json_value = match serde_json::to_value(&data) {
        Ok(v) => v,
        Err(e) => {
            error!("{e}");

            return Err(LateriteError {
                message: "Could not serialize the body. Not valid JSON.".to_string(),
                error: "invalid-json-body".to_string(),
            });
        }
    };

    let object = match json_value.as_object() {
        Some(v) => v,
        None => {
            return Err(LateriteError {
                message: "The body does not contain any data.".to_string(),
                error: "empty-body".to_string(),
            })
        }
    };

    // Before updating, get the current values for activity log
    let keys: Vec<String> = object.keys().cloned().collect();
    let old_values = Select::new("users", state)
        .columns(keys)
        .filter(col("user_id").eq(target_user_id.clone()))
        .fetch_one::<users::UserRow>()
        .await?;

    let mut update = Update::new("users", &state).filter(col("user_id").eq(target_user_id.clone()));
    let mut changes = serde_json::Map::new();
    let old_values_json = serde_json::to_value(&old_values).unwrap_or(serde_json::Value::Null);

    for (key, value) in object.clone() {
        if !value.is_null() {
            let parsed_value = match &value {
                serde_json::Value::String(s) => serde_json::from_str(s).unwrap_or(value.clone()),
                _ => value.clone(),
            };
            changes.insert(key.clone(), json!({
                "from": old_values_json.get(&key).cloned().unwrap_or(serde_json::Value::Null),
                "to": parsed_value
            }));
        }

        if let Some(value) = value.as_str() {
            update = update.set(&key, value.to_string());
        }
    }

    update.execute().await?;

    if !changes.is_empty() {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::User,
            log_action: "update".to_string(),
            log_entity_id: *target_user_id,
            log_associated_id: None,
            log_meta: Some(serde_json::Value::Object(changes)),
            log_user_id: Actor::user(*user_id)?,
        }
        .insert(&state)
        .await?;
    }

    Ok(())
}
