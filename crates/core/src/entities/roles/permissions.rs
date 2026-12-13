// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::{Postgres, Transaction};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    entities::users::ensure_permissions,
    permissions::ALL_PERMISSIONS,
    utils::error::LateriteError,
    AppState,
};

#[derive(FromRow)]
struct RoleScope {
    role_association_type: Option<String>,
    role_associated_id: Option<Uuid>,
}

pub async fn get_role_permissions(
    state: &AppState,
    role_id: &Uuid,
    associated_id: Option<Uuid>,
    user_id: &Uuid,
) -> Result<Vec<String>, LateriteError> {
    let role = match Select::new("roles", state)
        .columns(["role_association_type", "role_associated_id"])
        .filter(col("role_id").eq(*role_id))
        .fetch_one::<RoleScope>()
        .await
    {
        Ok(role) => Some(role),
        Err(e) if e.error == "row-not-found" => None,
        Err(e) => return Err(e),
    };

    // The permission is checked on the role's own scope, never on one the
    // caller picks: that would read any role by naming a project the caller
    // holds `roles:read` on.
    let scope = match role.as_ref() {
        Some(RoleScope { role_associated_id: Some(bound_to), .. }) => Some(*bound_to),
        // A role for every project of its type, which the role list shows under any of them.
        Some(RoleScope { role_association_type: Some(_), role_associated_id: None }) => {
            associated_id
        }
        // A global role, or an id that is no role at all.
        _ => None,
    };

    ensure_permissions(*user_id, scope.as_slice(), &["roles:read"], state).await?;

    if role.is_none() {
        return Err(role_not_found(role_id));
    }

    let permissions = Select::new("role_permissions", state)
        .column("permission")
        .filter(col("role_id").eq(*role_id))
        .order_by(vec!["permission".to_string()])
        .limit(100_000)
        .fetch_all::<(String,)>()
        .await?
        .into_iter()
        .map(|(permission,)| permission)
        .collect();

    Ok(permissions)
}

pub(super) fn role_not_found(role_id: &Uuid) -> LateriteError {
    LateriteError {
        message: format!("Role with ID '{}' does not exist", role_id),
        error: "role-not-found".to_string(),
    }
}

pub(super) fn validate_permissions(permissions: &[String]) -> Result<(), LateriteError> {
    let unknown: Vec<&str> = permissions
        .iter()
        .filter(|permission| !ALL_PERMISSIONS.contains(permission))
        .map(String::as_str)
        .collect();

    if unknown.is_empty() {
        return Ok(());
    }

    Err(LateriteError {
        message: format!("Unknown permission(s): {}", unknown.join(", ")),
        error: "unknown-permission".to_string(),
    })
}

pub(super) async fn insert_permissions(
    state: &AppState,
    tx: &mut Transaction<'_, Postgres>,
    role_id: &Uuid,
    permissions: &[String],
) -> Result<(), LateriteError> {
    let prefix = &state.config.database.table_prefix;
    let sql = format!(
        "INSERT INTO {prefix}_role_permissions (role_id, permission) \
         SELECT $1, unnest($2::text[]) ON CONFLICT (role_id, permission) DO NOTHING"
    );
    sqlx::query(&sql)
        .bind(role_id)
        .bind(permissions)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
