// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::Value;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Select},
    entities::users::ensure_permissions,
    export::Schedule,
    import::{import_project, ProjectImport},
    utils::error::LateriteError,
    AppState,
};

/// The document of the template, which `import_project` takes as well.
pub async fn export_template(
    state: &AppState,
    template_id: Uuid,
    actor: Actor,
) -> Result<Value, LateriteError> {
    ensure_permissions(actor.as_uuid(), &[], &["templates:read"], state).await?;

    match Select::new("project_templates", state)
        .column("template_data")
        .filter(col("template_id").eq(template_id))
        .fetch_one::<(Value,)>()
        .await
    {
        Ok((data,)) => Ok(data),
        Err(e) if e.error == "row-not-found" => Err(LateriteError {
            message: format!("Template with ID '{}' does not exist", template_id),
            error: "template-not-found".to_string(),
        }),
        Err(e) => Err(e),
    }
}

/// Creates a project named `name` from the template and returns its id. Day 0
/// of the template lands on the start date of `schedule`. Needs
/// `projects:create` next to `templates:read`.
pub async fn create_project_from_template(
    state: &AppState,
    template_id: Uuid,
    name: String,
    schedule: Schedule,
    actor: Actor,
) -> Result<Uuid, LateriteError> {
    let data = export_template(state, template_id, actor).await?;
    let data: ProjectImport = serde_json::from_value(data)?;

    import_project(state, data, name, Some(schedule), actor).await
}
