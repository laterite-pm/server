// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Delete},
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

/// Projects created from the template are not affected.
pub async fn delete_template(
    state: &AppState,
    template_id: Uuid,
    actor: Actor,
) -> Result<(), LateriteError> {
    ensure_permissions(actor.as_uuid(), &[], &["templates:delete"], state).await?;

    let deleted = Delete::new("project_templates", state)
        .filter(col("template_id").eq(template_id))
        .execute()
        .await?;

    if deleted == 0 {
        return Err(LateriteError {
            message: format!("Template with ID '{}' does not exist", template_id),
            error: "template-not-found".to_string(),
        });
    }

    Ok(())
}
