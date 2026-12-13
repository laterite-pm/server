// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Select},
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::planner::ensure_can_change_event,
    entities::resources::delete_resources,
    utils::error::LateriteError,
    AppState,
};

/// Permanently deletes the event from every planner it is on.
pub async fn delete_planner_event(
    state: &AppState,
    event_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    let exists = Select::new("planner_events", state)
        .filter(col("event_id").eq(event_id))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("Planner event with ID '{}' does not exist", event_id),
            error: "event-not-found".to_string(),
        });
    }

    ensure_can_change_event(state, event_id, user_id, "delete").await?;

    let mut tx = state.db_pool.begin().await?;

    delete_resources(&mut tx, state, &[event_id]).await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::PlannerEvent,
        log_action: "delete".to_string(),
        log_entity_id: event_id,
        log_associated_id: None,
        log_meta: None,
        log_user_id: Actor::user(user_id)?,
    }
    .insert_with(&mut *tx, state)
    .await?;

    tx.commit().await?;

    Ok(())
}
