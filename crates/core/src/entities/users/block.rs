// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    actor::Actor,
    auth::revoke_user_sessions,
    database::query::{col, Select, Update},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

pub async fn set_user_blocked(
    state: &AppState,
    target_user_id: Uuid,
    actor: Actor,
    blocked: bool,
) -> Result<(), LateriteError> {
    ensure_permissions(actor.as_uuid(), &[], &["users:block"], state).await?;

    if actor.as_uuid() == target_user_id {
        return Err(LateriteError {
            message: "You cannot block or unblock your own account".to_string(),
            error: "cannot-block-self".to_string(),
        });
    }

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

    if blocked && user_status == "blocked" {
        return Err(LateriteError {
            message: "This user is already blocked".to_string(),
            error: "user-already-blocked".to_string(),
        });
    }

    if !blocked && user_status != "blocked" {
        return Err(LateriteError {
            message: "This user is not blocked".to_string(),
            error: "user-not-blocked".to_string(),
        });
    }

    let mut tx = state.db_pool.begin().await?;

    Update::new("users", state)
        .set(
            "user_status",
            if blocked { "blocked" } else { "active" }.to_string(),
        )
        .filter(col("user_id").eq(target_user_id))
        .execute_with(&mut *tx)
        .await?;

    if blocked {
        revoke_user_sessions(&mut *tx, state, target_user_id).await?;
    }

    CreateActivityLogData {
        log_entity: ActivityLogEntity::User,
        log_action: if blocked { "block" } else { "unblock" }.to_string(),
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
