// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::to_value;
use uuid::Uuid;

use crate::{
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    actor::Actor,
    database::query::Insert,
    entities::users::{ensure_permissions, user_exists},
    utils::error::{Get, LateriteError},
    AppState,
};

pub async fn create_project_collaborators(
    state: &AppState,
    project_id: &Uuid,
    user_id: &Uuid,
    user_ids: &Vec<Uuid>,
    write_activity_log: bool,
    ensure_permission: bool,
) -> Result<(), LateriteError> {
    if ensure_permission {
        ensure_permissions(
            *user_id,
            &[*project_id],
            &["projects:manage-collaborators"],
            state,
        )
        .await?;
    }

    for user_id in user_ids.clone() {
        user_exists(state, &user_id).await?;
    }

    for user_id in user_ids.clone() {
        match Insert::new("project_associations", state)
            .set("project_association_associated_id", user_id)
            .set("project_association_project_id", *project_id)
            .set("project_association_type", Some(String::from("user")))
            .execute()
            .await
        {
            Ok(_) => (),
            Err(e) => {
                // If the user is already associated to the project the error can be suppressed
                // because there should be only one association per type
                if e.error() != "duplicate-association" {
                    return Err(e);
                }
            }
        };
    }

    if write_activity_log {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::Project,
            log_action: "add-collaborator".to_string(),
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
