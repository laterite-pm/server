// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Update},
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::tasks::{self, task_exists},
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

pub async fn set_task_closed(
    state: &AppState,
    task_id: &Uuid,
    closed: bool,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    task_exists(state, *task_id).await?;

    let resource_ids = tasks::get_task_permission_associated_ids(state, *task_id).await?;
    ensure_permissions(*user_id, &resource_ids, &["tasks:update"], state).await?;

    let update = Update::new("tasks", state).filter(col("task_id").eq(*task_id));
    if closed {
        update.set("task_closed", Utc::now()).execute().await?;
    } else {
        update
            .set_null::<DateTime<Utc>>("task_closed")
            .execute()
            .await?;
    }

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Task,
        log_action: if closed {
            "set-closed".to_string()
        } else {
            "set-open".to_string()
        },
        log_entity_id: *task_id,
        log_associated_id: None,
        log_meta: None,
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}
