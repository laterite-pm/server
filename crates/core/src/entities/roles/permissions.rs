// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    entities::users::ensure_permissions, permissions::ALL_PERMISSIONS, utils::error::LateriteError,
    AppState,
};

pub async fn get_role_permissions(
    state: &AppState,
    role_id: &Uuid,
    associated_id: Option<Uuid>,
    user_id: &Uuid,
) -> Result<Vec<String>, LateriteError> {
    ensure_permissions(*user_id, associated_id.as_slice(), &["roles:read"], state).await?;

    let prefix = &state.config.database.table_prefix;
    let sql = format!(
        "SELECT ARRAY(SELECT permission FROM {prefix}_role_permissions \
         WHERE role_id = r.role_id ORDER BY permission) \
         FROM {prefix}_roles r WHERE r.role_id = $1"
    );
    sqlx::query_scalar::<_, Vec<String>>(&sql)
        .bind(role_id)
        .fetch_optional(&state.db_pool)
        .await?
        .ok_or_else(|| role_not_found(role_id))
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
