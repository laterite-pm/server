// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::{Executor, Postgres};
use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    entities::projects::ensure_project_access,
    entities::tasks::Task,
    entities::users::{ensure_own_resource, ensure_permissions, has_permissions},
    risk::{RiskEvent, RiskEventType},
    utils::error::LateriteError,
    AppState,
};

pub async fn task_exists(state: &AppState, task_id: Uuid) -> Result<(), LateriteError> {
    let exists = Select::new("tasks", state)
        .filter(col("task_id").eq(task_id))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("Task with ID '{}' does not exist", task_id),
            error: "task-not-found".to_string(),
        });
    }

    Ok(())
}

/// The id of the list a section belongs to, a project or a user.
pub async fn get_task_section_associated_id(
    state: &AppState,
    section_id: Uuid,
) -> Result<Uuid, LateriteError> {
    match Select::new("task_sections", state)
        .column("section_associated_id")
        .filter(col("section_id").eq(section_id))
        .fetch_one::<(Uuid,)>()
        .await
    {
        Ok((associated_id,)) => Ok(associated_id),
        Err(e) if e.error == "row-not-found" => Err(LateriteError {
            message: format!("Task section with ID '{section_id}' does not exist"),
            error: "task-section-not-found".to_string(),
        }),
        Err(e) => Err(e),
    }
}

pub async fn is_task_collaborator(
    state: &AppState,
    task_id: Uuid,
    user_id: Uuid,
) -> Result<bool, LateriteError> {
    // Collaborating on a parent task should also automatically count as collaborating on subtask
    let mut task_ids = get_task_ancestor_ids(state, task_id).await?;
    task_ids.push(task_id);

    Select::new("task_associations", state)
        .filter(col("task_association_task_id").in_values(&task_ids))
        .filter(col("task_association_associated_id").eq(user_id))
        .filter(col("task_association_type").eq("user"))
        .exists()
        .await
}

/// The task and its parent tasks, plus every project and user any of them is
/// associated with, for checking task permissions that may be granted on any
/// of them.
pub async fn get_task_permission_associated_ids(
    state: &AppState,
    task_id: Uuid,
) -> Result<Vec<Uuid>, LateriteError> {
    let mut task_ids = get_task_ancestor_ids(state, task_id).await?;
    task_ids.push(task_id);

    let mut resource_ids: Vec<Uuid> = Select::new("task_associations", state)
        .column("task_association_associated_id")
        .filter(col("task_association_task_id").in_values(&task_ids))
        .filter(col("task_association_type").in_values(&["project", "user"]))
        .fetch_all::<(Uuid,)>()
        .await?
        .into_iter()
        .map(|(id,)| id)
        .collect();

    resource_ids.extend(task_ids);

    Ok(resource_ids)
}

/// Every task above `task_id` at any depth.
pub async fn get_task_ancestor_ids(
    state: &AppState,
    task_id: Uuid,
) -> Result<Vec<Uuid>, LateriteError> {
    let prefix = &state.config.database.table_prefix;
    let sql = format!(
        "WITH RECURSIVE ancestors(task_id) AS ( \
             SELECT task_association_associated_id FROM {prefix}_task_associations \
             WHERE task_association_task_id = $1 AND task_association_type = 'task' \
             UNION \
             SELECT a.task_association_associated_id FROM {prefix}_task_associations a \
             JOIN ancestors ON a.task_association_task_id = ancestors.task_id \
             WHERE a.task_association_type = 'task' \
         ) \
         SELECT task_id FROM ancestors"
    );

    let rows: Vec<(Uuid,)> = sqlx::query_as(&sql)
        .bind(task_id)
        .fetch_all(&state.db_pool)
        .await?;

    Ok(rows.into_iter().map(|(id,)| id).collect())
}

/// The id and name of every task above `task_id`, top-level task first.
pub async fn get_task_parents(state: &AppState, task_id: Uuid) -> Result<Vec<Task>, LateriteError> {
    let prefix = &state.config.database.table_prefix;
    let sql = format!(
        "WITH RECURSIVE parents(task_id, depth) AS ( \
             SELECT task_association_associated_id, 1 FROM {prefix}_task_associations \
             WHERE task_association_task_id = $1 AND task_association_type = 'task' \
             UNION ALL \
             SELECT a.task_association_associated_id, parents.depth + 1 \
             FROM {prefix}_task_associations a \
             JOIN parents ON a.task_association_task_id = parents.task_id \
             WHERE a.task_association_type = 'task' \
         ) CYCLE task_id SET is_cycle USING path \
         SELECT t.task_id, t.task_name FROM parents \
         JOIN {prefix}_tasks t ON t.task_id = parents.task_id \
         WHERE NOT parents.is_cycle \
         ORDER BY parents.depth DESC"
    );

    Ok(sqlx::query_as(&sql)
        .bind(task_id)
        .fetch_all(&state.db_pool)
        .await?)
}

/// Every task below `task_ids` at any depth, without `task_ids` themselves.
pub async fn get_subtask_ids<'e, E>(
    executor: E,
    state: &AppState,
    task_ids: &[Uuid],
) -> Result<Vec<Uuid>, LateriteError>
where
    E: Executor<'e, Database = Postgres>,
{
    let prefix = &state.config.database.table_prefix;
    let sql = format!(
        "WITH RECURSIVE subtasks(task_id) AS ( \
             SELECT task_association_task_id FROM {prefix}_task_associations \
             WHERE task_association_associated_id = ANY($1) AND task_association_type = 'task' \
             UNION \
             SELECT a.task_association_task_id FROM {prefix}_task_associations a \
             JOIN subtasks ON a.task_association_associated_id = subtasks.task_id \
             WHERE a.task_association_type = 'task' \
         ) \
         SELECT task_id FROM subtasks WHERE NOT task_id = ANY($1)"
    );

    let rows: Vec<(Uuid,)> = sqlx::query_as(&sql)
        .bind(task_ids)
        .fetch_all(executor)
        .await?;

    Ok(rows.into_iter().map(|(id,)| id).collect())
}

/// Whether `user_id` may read `task_id`: through `tasks:read` on it or on a
/// resource it is associated with, or as a collaborator of it or of a task
/// above it.
pub async fn can_access_task(
    state: &AppState,
    task_id: Uuid,
    user_id: Uuid,
) -> Result<bool, LateriteError> {
    let resource_ids = get_task_permission_associated_ids(state, task_id).await?;

    Ok(has_permissions(user_id, &resource_ids, &["tasks:read"], state).await?
        || is_task_collaborator(state, task_id, user_id).await?)
}

pub async fn ensure_task_access(
    state: &AppState,
    task_id: Option<Uuid>,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    let allowed = match task_id {
        Some(task_id) => can_access_task(state, task_id, user_id).await?,
        None => has_permissions(user_id, &[], &["tasks:read"], state).await?,
    };

    if !allowed {
        RiskEvent {
            event_type: RiskEventType::AccessDenied,
            user_id: Some(user_id),
            ip: None,
            resource_id: task_id,
            meta: None,
        }
        .record(state)
        .await;

        return Err(LateriteError {
            message: "You do not have permission to access this resource".to_string(),
            error: "insufficient-permissions".to_string(),
        });
    }

    Ok(())
}

/// Sections of a project's board need `tasks:update` on that project; a
/// user's own task list only accepts its owner.
pub async fn ensure_section_access(
    state: &AppState,
    section_associated_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    let is_project = Select::new("projects", state)
        .filter(col("project_id").eq(section_associated_id))
        .exists()
        .await?;

    if is_project {
        ensure_project_access(state, section_associated_id, user_id).await?;
        return ensure_permissions(user_id, &[section_associated_id], &["tasks:update"], state).await;
    }

    ensure_own_resource(state, section_associated_id, user_id).await
}
