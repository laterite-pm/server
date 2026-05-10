// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        actor::Actor,
        database::query::Insert,
        entities::planner::{create_planner_event_association, CreatePlannerEventAssociationData},
    },
    utils::error::LateriteError,
    AppState,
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

    #[serde(default)]
    pub associated_id: Vec<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub association_type: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_type: Option<String>,
}

/// Creates a new planner event in the database.
///
/// # Arguments
///
/// * `state` - Application state
/// * `data` - Planner event data to be inserted into the database.
///
/// # Returns
///
/// * `Result<Uuid, LateriteError>` - Returns the generated event ID on success or a LateriteError on failure.
pub async fn create_planner_event(
    state: &AppState,
    data: &CreatePlannerEventData,
    user_id: Uuid,
) -> Result<Uuid, LateriteError> {
    let mut insert = Insert::new("planner_events", state)
        .set("event_name", data.event_name.clone())
        .set("event_description", data.event_description.clone())
        .set("event_start", data.event_start)
        .set("event_end", data.event_end)
        .entity_column("event_id")
        .returning("event_id");

    if data.resource_id.is_some() ^ data.resource_type.is_some() {
        return Err(LateriteError {
            message: "Both `resource_id` and `resource_type` must be provided to link a resource to an event; received only one of them.".to_string(),
            error: "incomplete-resource-link".to_string()
         });
    }

    if let (Some(resource_id), Some(resource_type)) = (data.resource_id, data.resource_type.clone())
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

    let event = insert.fetch_one::<ReturningPlannerEvent>().await?;

    for associated_id in &data.associated_id {
        create_planner_event_association(
            state,
            &CreatePlannerEventAssociationData {
                event_association_associated_id: *associated_id,
                event_association_event_id: event.event_id,
                event_association_type: data.association_type.clone(),
            },
        )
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
    .insert(state)
    .await?;

    Ok(event.event_id)
}
