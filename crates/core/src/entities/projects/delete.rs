// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::Utc;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Join, Select, Update},
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::files::delete_owned_files,
    entities::notifications::delete_notifications,
    entities::projects::project_exists,
    entities::resources::{delete_resources, owned_resource_ids, DeleteSummary, ResourceRow},
    entities::tasks::delete_tasks,
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

pub enum TrashProjectOptions {
    Trash,
    Restore,
}

pub async fn trash_project(
    state: &AppState,
    project_id: &Uuid,
    actor: Actor,
    options: TrashProjectOptions,
) -> Result<(), LateriteError> {
    ensure_permissions(actor.as_uuid(), &[*project_id], &["projects:delete"], state).await?;
    project_exists(state, project_id).await?;

    let mut update = Update::new("projects", state).filter(col("project_id").eq(*project_id));

    match options {
        TrashProjectOptions::Trash => update = update.set("project_trashed", Utc::now()),
        TrashProjectOptions::Restore => {
            update = update.set_null::<chrono::DateTime<chrono::Utc>>("project_trashed")
        }
    }

    update.execute().await?;

    let log_action = match options {
        TrashProjectOptions::Trash => "trash",
        TrashProjectOptions::Restore => "restore",
    };

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Project,
        log_action: log_action.to_string(),
        log_entity_id: *project_id,
        log_associated_id: None,
        log_meta: None,
        log_user_id: actor,
    }
    .insert(state)
    .await?;

    Ok(())
}

/// Permanently deletes a project with its sections, directories, planner
/// events, and the tasks and files no other project uses. Tasks also in
/// another project are kept; only their association to this project goes.
pub async fn delete_project(
    state: &AppState,
    project_id: Uuid,
) -> Result<DeleteSummary, LateriteError> {
    let prefix = &state.config.database.table_prefix;

    let mut tx = state.db_pool.begin().await?;

    let task_ids: Vec<Uuid> = Select::new("task_associations", state)
        .columns(Vec::<&str>::new())
        .expression(
            format!("{prefix}_task_associations.task_association_task_id"),
            "resource_id",
        )
        .join(Some(
            Join::left(
                "task_associations",
                "task_association_task_id",
                "task_association_task_id",
            )
            .alias("other_project")
            .columns(Vec::<&str>::new())
            .filter(col("task_association_type").table("other_project").eq("project"))
            .filter(
                col("task_association_associated_id")
                    .table("other_project")
                    .ne(project_id),
            ),
        ))
        .filter(
            col("task_association_associated_id")
                .table("task_associations")
                .eq(project_id),
        )
        .filter(col("task_association_type").table("task_associations").eq("project"))
        .filter(col("task_association_id").table("other_project").is_null())
        .fetch_all_with::<_, ResourceRow>(&mut *tx)
        .await?
        .into_iter()
        .map(|row| row.resource_id)
        .collect();

    let mut summary = delete_tasks(&mut tx, state, &task_ids).await?;

    // Runs after the tasks are gone, so files shared only between this project
    // and its deleted tasks count as owned by the project.
    let files = delete_owned_files(&mut tx, state, &[project_id]).await?;

    let section_ids = owned_resource_ids(
        &mut tx,
        state,
        "task_sections",
        "section_id",
        "section_associated_id",
        &[project_id],
    )
    .await?;
    let directory_ids = owned_resource_ids(
        &mut tx,
        state,
        "directories",
        "directory_id",
        "directory_associated_id",
        &[project_id],
    )
    .await?;
    let mut event_ids = owned_resource_ids(
        &mut tx,
        state,
        "planner_events",
        "event_id",
        "event_resource_id",
        &[project_id],
    )
    .await?;
    // The events on the planner of the project
    event_ids.extend(
        Select::new("event_associations", state)
            .columns(Vec::<&str>::new())
            .expression(
                format!("{prefix}_event_associations.event_association_event_id"),
                "resource_id",
            )
            .filter(col("event_association_associated_id").eq(project_id))
            .filter(col("event_association_type").eq("project"))
            .limit(100_000)
            .fetch_all_with::<_, ResourceRow>(&mut *tx)
            .await?
            .into_iter()
            .map(|row| row.resource_id),
    );
    event_ids.sort();
    event_ids.dedup();
    let invite_ids = owned_resource_ids(
        &mut tx,
        state,
        "invites",
        "invite_id",
        "invite_associated_id",
        &[project_id],
    )
    .await?;

    delete_notifications(&mut tx, state, &invite_ids).await?;

    summary += DeleteSummary {
        projects: 1,
        files,
        sections: section_ids.len(),
        directories: directory_ids.len(),
        events: event_ids.len(),
        ..Default::default()
    };

    let mut resource_ids = section_ids;
    resource_ids.extend(directory_ids);
    resource_ids.extend(event_ids);
    resource_ids.push(project_id);

    delete_resources(&mut tx, state, &resource_ids).await?;

    tx.commit().await?;

    Ok(summary)
}
