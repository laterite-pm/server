// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use log::error;
use serde_json::json;
use uuid::Uuid;

use crate::{
    utils::error::LateriteError,
    AppState,
    {
        actor::Actor,
        database::{
            query::{col, Select, Update},
            query_v1::JsonRow,
        },
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        entities::planner::{ensure_can_change_event, PlannerEvent},
    },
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

    ensure_can_change_event(state, *event_id, *user_id, "update").await?;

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
        Some(v) if !v.is_empty() => v,
        _ => {
            return Err(LateriteError {
                message: "The body does not contain any data.".to_string(),
                error: "empty-body".to_string(),
            })
        }
    };

    let mut tx = state.db_pool.begin().await?;

    let keys: Vec<String> = object.keys().cloned().collect();
    let old_values = Select::new("planner_events", state)
        .columns(keys)
        .filter(col("event_id").eq(*event_id))
        .for_update()
        .fetch_one_with::<_, JsonRow>(&mut *tx)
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
            changes.insert(
                key.clone(),
                json!({
                    "from": old_values_json.get(&key).cloned().unwrap_or(serde_json::Value::Null),
                    "to": parsed_value
                }),
            );
        }

        if key == "event_start" || key == "event_end" {
            let Some(raw) = value.as_str() else {
                continue;
            };
            let dt = raw.parse::<DateTime<Utc>>().map_err(|e| LateriteError {
                message: format!("Invalid datetime for {}: {}", key, e),
                error: "invalid-datetime".to_string(),
            })?;
            update = update.set(&key, dt);
        } else if key == "event_color" && value.as_str() == Some("") {
            update = update.set_null::<String>("event_color");
        } else if key == "event_description" {
            update = update.set(&key, value);
        } else if let Some(b) = value.as_bool() {
            update = update.set(&key, b);
        } else if let Some(s) = value.as_str() {
            update = update.set(&key, s.to_string());
        }
    }

    update.execute_with(&mut *tx).await?;

    if !changes.is_empty() {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::PlannerEvent,
            log_action: "update".to_string(),
            log_entity_id: *event_id,
            log_associated_id: None,
            log_meta: Some(serde_json::Value::Object(changes)),
            log_user_id: Actor::user(*user_id)?,
        }
        .insert_with(&mut *tx, state)
        .await?;
    }

    tx.commit().await?;

    Ok(())
}
