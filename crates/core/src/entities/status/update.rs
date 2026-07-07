// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use log::error;
use serde_json::json;
use uuid::Uuid;

use crate::{
    actor::Actor,
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        database::query::{col, Select, Update},
        entities::status::Status,
    },
};

/// Updates the non-null fields of `data` on a status. Requires `fields:update`
/// on the resource owning the status, which is resolved from the status itself.
pub async fn update_status(
    state: &AppState,
    status_id: &Uuid,
    user_id: &Uuid,
    data: &Status,
) -> Result<(), LateriteError> {
    let json_value = match serde_json::to_value(data) {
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

    // Before updating, get the current values for the permission check and
    // activity log
    let mut keys: Vec<String> = object.keys().cloned().collect();
    for column in ["status_association_type", "status_associated_id"] {
        if !keys.iter().any(|key| key == column) {
            keys.push(column.to_string());
        }
    }

    let old_values = Select::new("status", state)
        .columns(keys)
        .filter(col("status_id").eq(*status_id))
        .fetch_one::<Status>()
        .await?;

    let association = old_values
        .status_association_type
        .as_deref()
        .zip(old_values.status_associated_id.as_ref());

    ensure_permissions(
        *user_id,
        old_values.status_associated_id.as_slice(),
        &["fields:update"],
        state,
    )
    .await?;

    let mut update = Update::new("status", state).filter(col("status_id").eq(*status_id));

    let mut changes = serde_json::Map::new();
    let old_values_json = serde_json::to_value(&old_values).unwrap_or(serde_json::Value::Null);

    for (key, value) in object.clone() {
        if !value.is_null() {
            let parsed_value = match &value {
                serde_json::Value::String(s) => serde_json::from_str(s).unwrap_or(value.clone()),
                _ => value.clone(),
            };
            changes.insert(
                key.clone(),
                json!({
                    "from": old_values_json.get(&key).cloned().unwrap_or(serde_json::Value::Null),
                    "to": parsed_value
                }),
            );
        }

        if let Some(value) = value.as_str() {
            update = update.set(key, value.to_string());
        } else if let Some(value) = value.as_bool() {
            update = update.set(key, value);
        }
    }

    update.execute().await?;

    if !changes.is_empty() {
        if let Some((association_type, associated_id)) = association {
            let log_entity: ActivityLogEntity = serde_json::from_value(json!(association_type))?;

            CreateActivityLogData {
                log_entity,
                log_action: "update-status".to_string(),
                log_entity_id: *associated_id,
                log_associated_id: None,
                log_meta: Some(json!({
                    "status_id": status_id,
                    "changes": changes,
                })),
                log_user_id: Actor::user(*user_id)?,
            }
            .insert(state)
            .await?;
        }
    }

    Ok(())
}
