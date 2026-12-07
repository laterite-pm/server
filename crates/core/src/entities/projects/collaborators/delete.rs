// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::to_value;
use uuid::Uuid;

use crate::{
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    actor::Actor,
    database::query::{col, Delete},
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

pub async fn delete_project_collaborators(
    state: &AppState,
    project_id: &Uuid,
    user_id: &Uuid,
    user_ids: &Vec<Uuid>,
    write_activity_log: bool,
) -> Result<(), LateriteError> {
    ensure_permissions(
        *user_id,
        &[*project_id],
        &["projects:manage-collaborators"],
        state,
    )
    .await?;

    for collaborator_id in user_ids {
        Delete::new("project_associations", state)
            .filter(col("project_association_project_id").eq(*project_id))
            .filter(col("project_association_type").eq("user"))
            .filter(col("project_association_associated_id").eq(*collaborator_id))
            .execute()
            .await?;
    }

    if write_activity_log {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::Project,
            log_action: "remove-collaborator".to_string(),
            log_entity_id: *project_id,
            log_associated_id: None,
            log_meta: Some(to_value(user_ids)?),
            log_user_id: Actor::user(*user_id)?,
        }
        .insert(state)
        .await?;
    }

    Ok(())
}
