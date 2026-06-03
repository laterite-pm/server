// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use log::error;
use serde_json::json;
use uuid::Uuid;

use crate::{
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        actor::Actor,
        database::{
            query::{col, Select, Update},
            query_v1::JsonRow,
        },
        entities::planner::PlannerEvent,
    },
    utils::error::LateriteError,
    AppState,
};

pub async fn update_planner_event(
    state: &AppState,
    event_id: &Uuid,
    user_id: &Uuid,
    data: &PlannerEvent,
) -> Result<(), LateriteError> {
    let exists = Select::new("planner_events", state)
        .filter(col("event_id").eq(*event_id))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("Planner event with ID '{}' does not exist", event_id),
            error: "event-not-found".to_string(),
        });
    }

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

    let keys: Vec<String> = object.keys().cloned().collect();
    let old_values = Select::new("planner_events", state)
        .columns(keys)
        .filter(col("event_id").eq(*event_id))
        .fetch_one::<JsonRow>()
        .await?;

    let mut update = Update::new("planner_events", state).filter(col("event_id").eq(*event_id));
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
            if key == "event_start" || key == "event_end" {
                let dt = value.parse::<DateTime<Utc>>().map_err(|e| LateriteError {
                    message: format!("Invalid datetime for {}: {}", key, e),
                    error: "invalid-datetime".to_string(),
                })?;
                update = update.set(&key, dt);
            } else {
                update = update.set(&key, value.to_string());
            }
        }
    }

    update.execute().await?;

    if !changes.is_empty() {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::PlannerEvent,
            log_action: "update".to_string(),
            log_entity_id: *event_id,
            log_associated_id: None,
            log_meta: Some(serde_json::Value::Object(changes)),
            log_user_id: Actor::user(*user_id)?,
        }
        .insert(state)
        .await?;
    }

    Ok(())
}
