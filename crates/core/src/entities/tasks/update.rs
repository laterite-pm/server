// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::str::FromStr;

use log::error;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    actor::Actor,
    database::query::{col, Select, Update},
    editor::get_editor_mentions,
    entities::tasks::{self, Task},
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

pub async fn update_task(
    state: &AppState,
    task_id: &Uuid,
    user_id: &Uuid,
    data: &Task,
) -> Result<(), LateriteError> {
    tasks::task_exists(state, *task_id).await?;

    let resource_ids = tasks::get_task_permission_associated_ids(state, *task_id).await?;
    ensure_permissions(*user_id, &resource_ids, &["tasks:update"], state).await?;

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

    // Before updating, get the current values for activity log
    let keys: Vec<String> = object.keys().cloned().collect();
    let old_values = Select::new("tasks", state)
        .columns(keys)
        .filter(col("task_id").eq(*task_id))
        .fetch_one::<Task>()
        .await?;

    let mut update = Update::new("tasks", state).filter(col("task_id").eq(*task_id));
    let mut changes = serde_json::Map::new();
    let old_values_json = serde_json::to_value(&old_values).unwrap_or(serde_json::Value::Null);

    for (key, value) in object.clone() {
        if !value.is_null() {
            let parsed_value = match &value {
                Value::String(s) => serde_json::from_str(s).unwrap_or(value.clone()),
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
            update = update.set(&key, value.to_string());

            if key == "task_description" {
                let mentions = get_editor_mentions(&Value::from_str(value)?);
                let user_ids: Result<Vec<Uuid>, uuid::Error> = mentions
                    .iter()
                    .map(|m| Uuid::from_str(&m.user_id))
                    .collect();

                if let Ok(user_ids) = user_ids {
                    tasks::TaskCollaborators::new(*task_id, *user_id, user_ids)
                        .create(state)
                        .await?;
                }
            }
        }
    }

    update.execute().await?;

    if !changes.is_empty() {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::Task,
            log_action: "update".to_string(),
            log_entity_id: *task_id,
            log_associated_id: None,
            log_meta: Some(serde_json::Value::Object(changes)),
            log_user_id: Actor::user(*user_id)?,
        }
        .insert(state)
        .await?;
    }

    Ok(())
}
