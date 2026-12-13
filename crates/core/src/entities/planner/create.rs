// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    utils::error::LateriteError,
    AppState,
    {
        actor::Actor,
        database::query::Insert,
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        entities::planner::ensure_planner_allows,
        entities::projects::project_exists,
        entities::tasks::{ensure_task_access, task_exists},
        entities::users::user_exists,
    },
};

#[derive(FromRow, Debug)]
struct ReturningPlannerEvent {
    event_id: Uuid,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreatePlannerEventData {
    pub event_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_description: Option<Value>,
    pub event_start: DateTime<Utc>,
    pub event_end: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_all_day: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_disallow_overlap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_color: Option<String>,

    #[serde(default)]
    pub associated_id: Vec<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub association_type: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_type: Option<String>,
}

pub async fn create_planner_events(
    state: &AppState,
    events: &[CreatePlannerEventData],
    user_id: Uuid,
) -> Result<Vec<Uuid>, LateriteError> {
    if events.is_empty() {
        return Ok(Vec::new());
    }

    for data in events {
        if data.resource_id.is_some() ^ data.resource_type.is_some() {
            return Err(LateriteError {
                message: "Both `resource_id` and `resource_type` must be provided to link a resource to an event; received only one of them.".to_string(),
                error: "incomplete-resource-link".to_string(),
            });
        }

        if !matches!(data.association_type.as_deref(), Some("user" | "project")) {
            return Err(LateriteError {
                message: "An event can only be put on the planner of a 'user' or a 'project'"
                    .to_string(),
                error: "invalid-association-type".to_string(),
            });
        }

        if data.associated_id.is_empty() {
            return Err(LateriteError {
                message: "An event has to be put on at least one planner".to_string(),
                error: "missing-associated-id".to_string(),
            });
        }

        // For now the only linked resource type can be a task, later we might want to change this
        if let (Some(task_id), Some(resource_type)) =
            (data.resource_id, data.resource_type.as_deref())
        {
            if resource_type != "task" {
                return Err(LateriteError {
                    message: format!(
                        "An event can only be linked to a task, not to a '{resource_type}'"
                    ),
                    error: "invalid-resource-type".to_string(),
                });
            }

            ensure_task_access(state, Some(task_id), user_id).await?;
            task_exists(state, task_id).await?;
        }

        let association_type = data.association_type.as_deref().unwrap_or("");

        for associated_id in &data.associated_id {
            if association_type == "user" && *associated_id == user_id {
                continue;
            }

            ensure_planner_allows(state, association_type, *associated_id, user_id, "create")
                .await?;

            if association_type == "project" {
                project_exists(state, associated_id).await?;
            } else {
                user_exists(state, associated_id).await?;
            }
        }
    }

    let mut tx = state.db_pool.begin().await?;
    let mut event_ids = Vec::with_capacity(events.len());

    for data in events {
        let mut insert = Insert::new("planner_events", state)
            .set("event_name", data.event_name.clone())
            .set("event_description", data.event_description.clone())
            .set("event_start", data.event_start)
            .set("event_end", data.event_end)
            .entity_column("event_id")
            .returning("event_id");

        if let (Some(resource_id), Some(resource_type)) =
            (data.resource_id, data.resource_type.clone())
        {
            insert = insert
                .set("event_resource_id", resource_id)
                .set("event_resource_type", resource_type);
        }

        if let Some(all_day) = data.event_all_day {
            insert = insert.set("event_all_day", all_day);
        }

        if let Some(dissalow_overlap) = data.event_disallow_overlap {
            insert = insert.set("event_disallow_overlap", dissalow_overlap)
        }

        if let Some(color) = data.event_color.clone().filter(|color| !color.is_empty()) {
            insert = insert.set("event_color", color)
        }

        let event = insert
            .fetch_one_with::<_, ReturningPlannerEvent>(&mut *tx)
            .await?;

        for associated_id in &data.associated_id {
            Insert::new("event_associations", state)
                .set("event_association_associated_id", *associated_id)
                .set("event_association_event_id", event.event_id)
                .set("event_association_type", data.association_type.clone())
                .execute_with(&mut *tx)
                .await?;
        }

        CreateActivityLogData {
            log_entity: ActivityLogEntity::PlannerEvent,
            log_action: "create".to_string(),
            log_entity_id: event.event_id,
            log_associated_id: data.associated_id.first().copied(),
            log_meta: None,
            log_user_id: Actor::user(user_id)?,
        }
        .insert_with(&mut *tx, state)
        .await?;

        event_ids.push(event.event_id);
    }

    tx.commit().await?;

    Ok(event_ids)
}
