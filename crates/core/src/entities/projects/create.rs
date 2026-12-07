// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    utils::error::LateriteError,
    AppState,
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        actor::Actor,
        database::query::Insert,
        entities::projects::{create_project_collaborators, ensure_visibility_allowed},
        entities::settings::ensure_project_creator_role,
        entities::tasks::sections::{create_task_section, CreateTaskSectionData},
        entities::users::ensure_permissions,
    },
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CreateProjectData {
    project_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_description: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_status: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_visibility: Option<i32>,
}

#[derive(FromRow)]
struct ReturningProject {
    project_id: Uuid,
}

/// Creates a new project in the database.
///
/// # Arguments
///
/// * `app_data` - Application state
/// * `data` - Project data to be inserted into the database.
///
/// # Returns
///
/// * `Result<String, LateriteError>` - Returns the generated project ID on success or a LateriteError on failure.
///
/// # Example
///
/// ```
/// let project_data = CreateProjectData {
///     project_id: None,
///     project_name: "My New Project".to_string(),
///     project_description: Some("This is a description".to_string()),
///     project_status: Some(status_id),
/// };
///
/// match new_project(&app_data, &project_data).await {
///     Ok(project_id) => println!("Created project with ID: {}", project_id),
///     Err(e) => eprintln!("Failed to create project: {}", e),
/// }
/// ```
pub async fn create_project(
    state: &AppState,
    user_id: &Uuid,
    data: &CreateProjectData,
) -> Result<Uuid, LateriteError> {
    ensure_permissions(*user_id, &[], &["projects:create"], state).await?;
    ensure_visibility_allowed(state, data.project_visibility)?;

    // Resolved before the transaction so a project can never exist without its
    // creator holding the role.
    let creator_role_id = ensure_project_creator_role(state).await?;

    let mut tx = state.db_pool.begin().await?;

    let project = Insert::new("projects", state)
        .set("project_name", data.project_name.clone())
        .set("project_description", data.project_description.clone())
        .set("project_status", data.project_status)
        .set("project_color", data.project_color.clone())
        .set("project_icon", data.project_icon.clone())
        .set("project_visibility", data.project_visibility)
        .entity_column("project_id")
        .returning("project_id")
        .fetch_one_with::<_, ReturningProject>(&mut *tx)
        .await?;

    Insert::new("user_roles", state)
        .set("role_user_id", *user_id)
        .set("role_id", creator_role_id)
        .set("role_associated_id", project.project_id)
        .execute_with(&mut *tx)
        .await?;

    tx.commit().await?;

    create_project_collaborators(
        state,
        &project.project_id,
        user_id,
        &vec![*user_id],
        false,
        false,
    )
    .await?;

    create_task_section(
        state,
        &CreateTaskSectionData {
            section_id: None,
            section_name: "recently-assigned".to_string(), // Will in the front-end be used as a translation key
            section_associated_id: project.project_id,
            previous_order_key: None,
            next_order_key: None,
            section_color: data.project_color.clone(),
        },
        false,
        user_id,
    )
    .await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Project,
        log_action: "create".to_string(),
        log_entity_id: project.project_id,
        log_associated_id: None,
        log_meta: None,
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(project.project_id)
}
