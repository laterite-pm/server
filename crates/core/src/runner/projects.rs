// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::database::query::{col, Select};
use crate::entities::projects::delete_project;
use crate::entities::resources::DeleteSummary;
use crate::runner::utils::get_cutoff;
use crate::utils::error::LateriteError;
use crate::AppState;

#[derive(FromRow)]
struct TrashedProject {
    project_id: Uuid,
}

pub async fn process_trash(state: &AppState) -> Result<DeleteSummary, LateriteError> {
    let cutoff = get_cutoff(state.config.projects.trash_retention_days);

    let projects = Select::new("projects", state)
        .columns(["project_id"])
        .filter(col("project_trashed").lt(cutoff))
        .fetch_all::<TrashedProject>()
        .await?;

    let mut summary = DeleteSummary::default();

    for project in projects {
        match delete_project(state, project.project_id).await {
            Ok(deleted) => summary += deleted,
            Err(e) => log::error!("Failed to delete project {}: {}", project.project_id, e),
        }
    }

    Ok(summary)
}
