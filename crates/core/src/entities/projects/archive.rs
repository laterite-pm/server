// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::Utc;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Update},
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::projects::project_exists,
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

pub enum ArchiveProjectOptions {
    Archive,
    Unarchive,
}

pub async fn archive_project(
    state: &AppState,
    project_id: &Uuid,
    user_id: Uuid,
    options: ArchiveProjectOptions,
) -> Result<(), LateriteError> {
    ensure_permissions(user_id, &[*project_id], &["projects:update"], state).await?;
    project_exists(state, project_id).await?;

    let mut update = Update::new("projects", state).filter(col("project_id").eq(*project_id));

    match options {
        ArchiveProjectOptions::Archive => update = update.set("project_archived", Utc::now()),
        ArchiveProjectOptions::Unarchive => {
            update = update.set_null::<chrono::DateTime<chrono::Utc>>("project_archived")
        }
    }

    update.execute().await?;

    let log_action = match options {
        ArchiveProjectOptions::Archive => "archive",
        ArchiveProjectOptions::Unarchive => "unarchive",
    };

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Project,
        log_action: log_action.to_string(),
        log_entity_id: *project_id,
        log_associated_id: None,
        log_meta: None,
        log_user_id: Actor::user(user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}
