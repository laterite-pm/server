// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::{
        query::{col, Delete, Insert, Join, Select},
    },
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::users::{ensure_permissions, user_exists},
    utils::error::LateriteError,
    AppState,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserRole {
    pub role_id: Uuid,
    pub role_associated_id: Option<Uuid>,
}

#[derive(FromRow, Serialize, Debug)]
pub struct UserRoleRow {
    pub role_id: Uuid,
    pub role_name: String,
    pub role_associated_id: Option<Uuid>,
}

pub async fn get_user_roles(
    state: &AppState,
    user_id: &Uuid,
    acting_user_id: &Uuid,
    associated_id: Option<Uuid>,
    global_only: bool,
) -> Result<Vec<UserRoleRow>, LateriteError> {
    ensure_permissions(
        *acting_user_id,
        associated_id.as_slice(),
        &["roles:read"],
        state,
    )
    .await?;

    let mut select = Select::new("user_roles", state)
        .columns(["role_id", "role_associated_id"])
        .join(Some(
            Join::inner("roles", "role_id", "role_id").columns(["role_name"]),
        ))
        .filter(col("role_user_id").eq(*user_id));

    if let Some(associated_id) = associated_id {
        select = select.filter(
            col("role_associated_id")
                .table("user_roles")
                .eq(associated_id),
        );
    }

    if global_only {
        select = select.filter(col("role_associated_id").table("user_roles").is_null());
    }

    select.fetch_all::<UserRoleRow>().await
}

/// Replaces the user's roles with the supplied roles. With `associated_id` only the
/// roles held within that association are replaced; with `global_only` only the roles
/// without an association are replaced; without either the entire set is.
pub async fn set_user_roles(
    state: &AppState,
    user_id: &Uuid,
    roles: &[UserRole],
    acting_user: Actor,
    associated_id: Option<Uuid>,
    global_only: bool,
) -> Result<(), LateriteError> {
    ensure_permissions(
        acting_user.as_uuid(),
        associated_id.as_slice(),
        // This effectively grants permissions so should be under the same permission
        &["users:grant-permissions"],
        state,
    )
    .await?;
    user_exists(state, user_id).await?;

    if global_only && roles.iter().any(|role| role.role_associated_id.is_some()) {
        return Err(LateriteError {
            message: "Only global roles can be set when `global` is requested".to_string(),
            error: "role-not-applicable".to_string(),
        });
    }

    // The permission was only checked within `associated_id`
    if let Some(associated_id) = associated_id {
        if roles.iter().any(|role| role.role_associated_id != Some(associated_id)) {
            return Err(LateriteError {
                message: "Only roles within the association in `associated_id` can be set"
                    .to_string(),
                error: "role-not-applicable".to_string(),
            });
        }
    }

    for role in roles {
        let (role_scope,) = Select::new("roles", state)
            .columns(["role_associated_id"])
            .filter(col("role_id").eq(role.role_id))
            .fetch_one::<(Option<Uuid>,)>()
            .await
            .map_err(|e| match e.error.as_str() {
                "row-not-found" => LateriteError {
                    message: format!("Role with ID '{}' does not exist", role.role_id),
                    error: "role-not-found".to_string(),
                },
                _ => e,
            })?;

        if role_scope.is_some_and(|scope| Some(scope) != role.role_associated_id) {
            return Err(LateriteError {
                message: format!(
                    "Role with ID '{}' is bound to a different association and can not be granted here",
                    role.role_id
                ),
                error: "role-not-applicable".to_string(),
            });
        }
    }

    let mut tx = state.db_pool.begin().await?;

    let mut delete = Delete::new("user_roles", state).filter(col("role_user_id").eq(*user_id));

    if let Some(associated_id) = associated_id {
        delete = delete.filter(col("role_associated_id").eq(associated_id));
    }

    if global_only {
        delete = delete.filter(col("role_associated_id").is_null());
    }

    delete.execute_with(&mut *tx).await?;

    for role in roles {
        Insert::new("user_roles", state)
            .set("role_user_id", *user_id)
            .set("role_id", role.role_id)
            .set("role_associated_id", role.role_associated_id)
            .execute_with(&mut *tx)
            .await?;
    }

    tx.commit().await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::User,
        log_action: "set-roles".to_string(),
        log_entity_id: *user_id,
        log_associated_id: None,
        log_meta: Some(json!(roles)),
        log_user_id: acting_user,
    }
    .insert(state)
    .await?;

    Ok(())
}
