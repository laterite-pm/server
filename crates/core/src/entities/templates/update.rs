// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use super::TemplateDetails;
use crate::{
    actor::Actor,
    database::query::{col, Select, Update},
    entities::users::ensure_permissions,
    export::{export_project, Tz},
    utils::error::LateriteError,
    AppState,
};

/// Replaces the details of the template. A detail left out is cleared.
pub async fn update_template(
    state: &AppState,
    template_id: Uuid,
    details: TemplateDetails,
    actor: Actor,
) -> Result<(), LateriteError> {
    ensure_permissions(actor.as_uuid(), &[], &["templates:update"], state).await?;

    if details.template_name.trim().is_empty() {
        return Err(LateriteError {
            message: "A template needs a name".to_string(),
            error: "missing-template-name".to_string(),
        });
    }

    let exists = Select::new("project_templates", state)
        .filter(col("template_id").eq(template_id))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("Template with ID '{}' does not exist", template_id),
            error: "template-not-found".to_string(),
        });
    }

    Update::new("project_templates", state)
        .set("template_name", details.template_name)
        .set("template_description", details.template_description)
        .set("template_icon", details.template_icon)
        .set("template_color", details.template_color)
        .filter(col("template_id").eq(template_id))
        .execute()
        .await
}

/// Replaces the contents of the template with the project, the way
/// `create_template` saves one. Its details stay as they are.
pub async fn update_template_data(
    state: &AppState,
    template_id: Uuid,
    project_id: Uuid,
    timezone: Tz,
    actor: Actor,
) -> Result<(), LateriteError> {
    ensure_permissions(actor.as_uuid(), &[], &["templates:update"], state).await?;

    let exists = Select::new("project_templates", state)
        .filter(col("template_id").eq(template_id))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("Template with ID '{}' does not exist", template_id),
            error: "template-not-found".to_string(),
        });
    }

    let template = export_project(state, project_id, actor)
        .await?
        .into_template(timezone);

    Update::new("project_templates", state)
        .set("template_data", serde_json::to_value(template)?)
        .filter(col("template_id").eq(template_id))
        .execute()
        .await
}
