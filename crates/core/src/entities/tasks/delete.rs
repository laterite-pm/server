// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Select, Update},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        files::delete_owned_files,
        notifications::delete_notifications,
        resources::{delete_resources, owned_resource_ids, DeleteSummary},
        tasks::{get_subtask_ids, get_task_permission_associated_ids, task_exists},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

pub enum TrashTaskOptions {
    Trash,
    Restore,
}

/// Sets or unsets the trash flag on a task in the database.
pub async fn trash_task(
    state: &AppState,
    task_id: &Uuid,
    user_id: Uuid,
    options: TrashTaskOptions,
) -> Result<(), LateriteError> {
    task_exists(state, *task_id).await?;

    let resource_ids = get_task_permission_associated_ids(state, *task_id).await?;
    ensure_permissions(user_id, &resource_ids, &["tasks:delete"], state).await?;

    let mut task_ids = get_subtask_ids(&state.db_pool, state, &[*task_id]).await?;
    task_ids.push(*task_id);

    let mut update = Update::new("tasks", state).filter(col("task_id").in_values(&task_ids));

    match options {
        TrashTaskOptions::Trash => update = update.set("task_trashed", Utc::now()),
        TrashTaskOptions::Restore => {
            let (trashed,) = Select::new("tasks", state)
                .column("task_trashed")
                .filter(col("task_id").eq(*task_id))
                .fetch_one::<(Option<DateTime<Utc>>,)>()
                .await?;

            update = update
                .filter(col("task_trashed").eq(trashed))
                .set_null::<DateTime<Utc>>("task_trashed")
        }
    }

    update.execute().await?;

    let log_action = match options {
        TrashTaskOptions::Trash => "trash",
        TrashTaskOptions::Restore => "restore",
    };

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Task,
        log_action: log_action.to_string(),
        log_entity_id: *task_id,
        log_associated_id: None,
        log_meta: None,
        log_user_id: Actor::user(user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}

pub async fn delete_tasks(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    task_ids: &[Uuid],
) -> Result<DeleteSummary, LateriteError> {
    if task_ids.is_empty() {
        return Ok(DeleteSummary::default());
    }

    // Subtasks are not directly associated to a project, so when a project is deleted we need this
    // to also delete any subtasks of tasks associated to it
    let mut with_subtasks = task_ids.to_vec();
    with_subtasks.extend(get_subtask_ids(&mut **tx, state, task_ids).await?);
    let task_ids = with_subtasks.as_slice();

    let files = delete_owned_files(tx, state, task_ids).await?;

    let comment_ids = owned_resource_ids(
        tx,
        state,
        "comments",
        "comment_id",
        "comment_associated_id",
        task_ids,
    )
    .await?;
    let event_ids = owned_resource_ids(
        tx,
        state,
        "planner_events",
        "event_id",
        "event_resource_id",
        task_ids,
    )
    .await?;

    let summary = DeleteSummary {
        tasks: task_ids.len(),
        files,
        comments: comment_ids.len(),
        events: event_ids.len(),
        ..Default::default()
    };

    let mut resource_ids = comment_ids;
    resource_ids.extend(event_ids);
    resource_ids.extend(task_ids);

    delete_notifications(tx, state, &resource_ids).await?;
    delete_resources(tx, state, &resource_ids).await?;

    Ok(summary)
}
