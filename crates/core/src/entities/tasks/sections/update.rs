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
        entities::tasks::{ensure_section_access, get_task_section_associated_id, TaskSection},
    },
    utils::error::LateriteError,
    AppState,
};

pub async fn update_task_section(
    state: &AppState,
    section_id: &Uuid,
    user_id: &Uuid,
    data: &TaskSection,
) -> Result<(), LateriteError> {
    let section_associated_id = get_task_section_associated_id(state, *section_id).await?;
    ensure_section_access(state, section_associated_id, *user_id).await?;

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
    let old_values = Select::new("task_sections", state)
        .columns(keys)
        .filter(col("section_id").eq(section_id.clone()))
        .fetch_one::<TaskSection>()
        .await?;

    let mut update =
        Update::new("task_sections", &state).filter(col("section_id").eq(section_id.clone()));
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
            update = update.set(key, value.to_string());
        }
    }

    update.execute().await?;

    if !changes.is_empty() {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::TaskSection,
            log_action: "update".to_string(),
            log_entity_id: *section_id,
            log_associated_id: None,
            log_meta: Some(serde_json::Value::Object(changes)),
            log_user_id: Actor::user(*user_id)?,
        }
        .insert(&state)
        .await?;
    }

    Ok(())
}
