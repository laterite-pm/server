// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Select, Update},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

/// Activates a user that is pending after a first Google sign-in.
pub async fn approve_user(
    state: &AppState,
    target_user_id: Uuid,
    actor: Actor,
) -> Result<(), LateriteError> {
    ensure_permissions(actor.as_uuid(), &[], &["users:create"], state).await?;

    let user_status = match Select::new("users", state)
        .column("user_status")
        .filter(col("user_id").eq(target_user_id))
        .fetch_one::<(String,)>()
        .await
    {
        Ok((user_status,)) => user_status,
        Err(e) => {
            if e.error == "row-not-found" {
                return Err(LateriteError {
                    message: format!("User with ID '{}' does not exist", target_user_id),
                    error: "user-not-found".to_string(),
                });
            }

            return Err(e);
        }
    };

    if user_status != "pending" {
        return Err(LateriteError {
            message: "This user is not waiting for approval".to_string(),
            error: "user-not-pending".to_string(),
        });
    }

    let mut tx = state.db_pool.begin().await?;

    Update::new("users", state)
        .set("user_status", "active".to_string())
        .filter(col("user_id").eq(target_user_id))
        .execute_with(&mut *tx)
        .await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::User,
        log_action: "approve".to_string(),
        log_entity_id: target_user_id,
        log_associated_id: None,
        log_meta: None,
        log_user_id: actor,
    }
    .insert_with(&mut *tx, state)
    .await?;

    tx.commit().await?;

    Ok(())
}
