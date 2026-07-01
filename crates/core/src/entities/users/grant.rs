// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::{
    actor::Actor,
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::users::{ensure_permissions, user_exists},
    permissions::ALL_PERMISSIONS,
    utils::error::LateriteError,
    AppState,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserPermission {
    pub permission: String,
}

/// Grants the supplied permissions to a user, skipping any that are already
/// assigned.
pub async fn grant_permissions(
    state: &AppState,
    user_id: &Uuid,
    permissions: &[UserPermission],
    acting_user_id: Actor,
    associated_id: Option<Uuid>,
) -> Result<(), LateriteError> {
    if permissions.is_empty() {
        return Ok(());
    }

    ensure_permissions(
        acting_user_id.as_uuid(),
        associated_id.as_slice(),
        &["users:grant-permissions"],
        state,
    )
    .await?;
    validate_permissions(permissions)?;
    user_exists(state, user_id).await?;

    let prefix = &state.config.database.table_prefix;
    let table = format!("{prefix}_user_permissions");

    let mut tx = state.db_pool.begin().await?;

    let mut granted: Vec<serde_json::Value> = Vec::new();

    // Select builder, at the time of writing, does not have the option (WHERE NOT EXSITS).
    // Maybe replacing with the builder later could be a good idea
    for entry in permissions {
        let sql = format!(
            "INSERT INTO {table} (user_id, permission, resource_id) \
             SELECT $1, $2, $3 \
             WHERE NOT EXISTS ( \
                 SELECT 1 FROM {table} \
                 WHERE user_id = $1 AND permission = $2 \
                   AND resource_id IS NOT DISTINCT FROM $3 \
             )"
        );

        let result = sqlx::query(&sql)
            .bind(user_id)
            .bind(&entry.permission)
            .bind(associated_id)
            .execute(&mut *tx)
            .await?;

        if result.rows_affected() > 0 {
            granted.push(json!({
                "permission": entry.permission,
                "resource_id": associated_id,
            }));
        }
    }

    tx.commit().await?;

    if !granted.is_empty() {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::User,
            log_action: "grant-permissions".to_string(),
            log_entity_id: *user_id,
            log_associated_id: None,
            log_meta: Some(serde_json::Value::Array(granted)),
            log_user_id: acting_user_id,
        }
        .insert(state)
        .await?;
    }

    Ok(())
}

/// Revokes the supplied permissions from a user.
pub async fn revoke_permissions(
    state: &AppState,
    user_id: &Uuid,
    permissions: &[UserPermission],
    acting_user_id: &Uuid,
    associated_id: Option<Uuid>,
) -> Result<(), LateriteError> {
    if permissions.is_empty() {
        return Ok(());
    }

    ensure_permissions(
        *acting_user_id,
        associated_id.as_slice(),
        &["users:revoke-permissions"],
        state,
    )
    .await?;
    validate_permissions(permissions)?;
    user_exists(state, user_id).await?;

    let prefix = &state.config.database.table_prefix;
    let table = format!("{prefix}_user_permissions");

    let mut tx = state.db_pool.begin().await?;

    let mut revoked: Vec<serde_json::Value> = Vec::new();

    for entry in permissions {
        let sql = format!(
            "DELETE FROM {table} \
             WHERE user_id = $1 AND permission = $2 \
               AND resource_id IS NOT DISTINCT FROM $3 \
             RETURNING permission_id"
        );

        let row = sqlx::query(&sql)
            .bind(user_id)
            .bind(&entry.permission)
            .bind(associated_id)
            .fetch_optional(&mut *tx)
            .await?;

        if row.is_some() {
            revoked.push(json!({
                "permission": entry.permission,
                "resource_id": associated_id,
            }));
        }
    }

    tx.commit().await?;

    if !revoked.is_empty() {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::User,
            log_action: "revoke-permissions".to_string(),
            log_entity_id: *user_id,
            log_associated_id: None,
            log_meta: Some(serde_json::Value::Array(revoked)),
            log_user_id: Actor::user(*acting_user_id)?,
        }
        .insert(state)
        .await?;
    }

    Ok(())
}

/// Returns an error listing any permissions that are not part of
/// [`ALL_PERMISSIONS`]. The error message enumerates the unknown permissions
/// so the caller knows exactly which entries to correct.
fn validate_permissions(permissions: &[UserPermission]) -> Result<(), LateriteError> {
    let unknown: Vec<&str> = permissions
        .iter()
        .filter(|p| !ALL_PERMISSIONS.iter().any(|known| known == &p.permission))
        .map(|p| p.permission.as_str())
        .collect();

    if unknown.is_empty() {
        return Ok(());
    }

    Err(LateriteError {
        message: format!("Unknown permission(s): {}", unknown.join(", ")),
        error: "unknown-permission".to_string(),
    })
}
