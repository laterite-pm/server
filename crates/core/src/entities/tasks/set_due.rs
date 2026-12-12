// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde_json::json;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Select, Update},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        tasks::{get_task_permission_associated_ids, task_exists, Task},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

pub async fn set_task_due(
    state: &AppState,
    task_id: &Uuid,
    start: &Option<DateTime<Utc>>,
    mut end: &Option<DateTime<Utc>>,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    task_exists(state, *task_id).await?;

    let resource_ids = get_task_permission_associated_ids(state, *task_id).await?;
    ensure_permissions(*user_id, &resource_ids, &["tasks:update"], state).await?;

    if start.is_none() {
        end = &None;
    }

    let mut log_meta = json!({"to": {"task_due_start": start, "task_due_end": end}});

    if let Ok(old_due) = Select::new("tasks", state)
        .columns(["task_due_start", "task_due_end"])
        .filter(col("task_id").eq(task_id.clone()))
        .fetch_one::<Task>()
        .await
    {
        if let Some(obj) = log_meta.as_object_mut() {
            obj.insert("from".to_string(), json!(old_due));
        }
    }

    Update::new("tasks", state)
        .set("task_due_start", start.clone())
        .set("task_due_end", end.clone())
        .filter(col("task_id").eq(task_id.clone()))
        .execute()
        .await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Task,
        log_action: "set-due".to_string(),
        log_entity_id: *task_id,
        log_associated_id: None,
        log_meta: Some(log_meta),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}
