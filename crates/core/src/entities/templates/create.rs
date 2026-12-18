// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::TemplateDetails;
use crate::{
    actor::Actor,
    database::query::Insert,
    entities::users::ensure_permissions,
    export::{export_project, Tz, FORMAT_VERSION},
    import::ProjectImport,
    utils::error::LateriteError,
    AppState,
};

async fn insert_template(
    state: &AppState,
    details: TemplateDetails,
    data: Value,
    actor: Actor,
) -> Result<Uuid, LateriteError> {
    if details.template_name.trim().is_empty() {
        return Err(LateriteError {
            message: "A template needs a name".to_string(),
            error: "missing-template-name".to_string(),
        });
    }

    let user_id = match actor {
        Actor::User(user_id) => Some(user_id.as_uuid()),
        Actor::System(_) => None,
    };

    let (template_id,) = Insert::new("project_templates", state)
        .set("template_name", details.template_name)
        .set("template_description", details.template_description)
        .set("template_icon", details.template_icon)
        .set("template_color", details.template_color)
        .set("template_data", data)
        .set("template_user_id", user_id)
        .returning("template_id")
        .fetch_one::<(Uuid,)>()
        .await?;

    Ok(template_id)
}

/// Saves the project as a template and returns its id. The template holds
/// what the actor may export of the project, see `ProjectExport::into_template`
/// for what is left of that. Days and times are kept as they are in `timezone`.
pub async fn create_template(
    state: &AppState,
    project_id: Uuid,
    timezone: Tz,
    details: TemplateDetails,
    actor: Actor,
) -> Result<Uuid, LateriteError> {
    ensure_permissions(actor.as_uuid(), &[], &["templates:create"], state).await?;

    let template = export_project(state, project_id, actor)
        .await?
        .into_template(timezone);

    insert_template(state, details, serde_json::to_value(template)?, actor).await
}

/// Saves a project document as a template, as it is: its users, comments and
/// absolute dates stay in it.
pub async fn import_template(
    state: &AppState,
    data: Value,
    details: TemplateDetails,
    actor: Actor,
) -> Result<Uuid, LateriteError> {
    ensure_permissions(actor.as_uuid(), &[], &["templates:create"], state).await?;

    if data["format_version"] != FORMAT_VERSION {
        return Err(LateriteError {
            message: format!(
                "Format version '{}' is not supported, expected '{}'",
                data["format_version"], FORMAT_VERSION
            ),
            error: "unsupported-format-version".to_string(),
        });
    }

    if let Err(e) = ProjectImport::deserialize(&data) {
        return Err(LateriteError {
            message: format!("The document is not a project export: {e}"),
            error: "invalid-template-document".to_string(),
        });
    }

    insert_template(state, details, data, actor).await
}
