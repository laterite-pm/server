// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    entities::users::has_permissions,
    risk::{RiskEvent, RiskEventType},
    utils::error::LateriteError,
    AppState,
};

pub async fn project_exists(state: &AppState, project_id: &Uuid) -> Result<(), LateriteError> {
    let exists = Select::new("projects", state)
        .filter(col("project_id").eq(*project_id))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("Project with ID '{}' does not exist", project_id),
            error: "project-not-found".to_string(),
        });
    }

    Ok(())
}

/// Rejects a public visibility value when `projects.allow_public_projects` is disabled.
pub fn ensure_visibility_allowed(
    state: &AppState,
    visibility: Option<i32>,
) -> Result<(), LateriteError> {
    if visibility == Some(1) && !state.config.projects.allow_public_projects {
        return Err(LateriteError {
            message: "Public projects are not allowed by the server configuration.".to_string(),
            error: "public-projects-not-allowed".to_string(),
        });
    }

    Ok(())
}

pub async fn is_project_collaborator(
    state: &AppState,
    project_id: Uuid,
    user_id: Uuid,
) -> Result<bool, LateriteError> {
    Select::new("project_associations", state)
        .filter(col("project_association_project_id").eq(project_id))
        .filter(col("project_association_associated_id").eq(user_id))
        .filter(col("project_association_type").eq("user"))
        .exists()
        .await
}

pub async fn ensure_project_access(
    state: &AppState,
    project_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    if has_permissions(user_id, &[project_id], &["projects:read"], state).await? {
        return Ok(());
    }

    if is_project_collaborator(state, project_id, user_id).await? {
        return Ok(());
    }

    RiskEvent {
        event_type: RiskEventType::AccessDenied,
        user_id: Some(user_id),
        ip: None,
        resource_id: Some(project_id),
        meta: None,
    }
    .record(state)
    .await;

    Err(LateriteError {
        message: "You do not have permission to access this resource".to_string(),
        error: "insufficient-permissions".to_string(),
    })
}
