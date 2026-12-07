// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    database::query::Insert,
    entities::roles::permissions::{insert_permissions, validate_permissions},
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CreateRoleData {
    pub role_name: String,
    pub role_association_type: Option<String>,
    pub role_associated_id: Option<Uuid>,
    pub permissions: Vec<String>,
}

#[derive(FromRow)]
struct ReturningRole {
    role_id: Uuid,
}

pub async fn create_role(
    state: &AppState,
    data: &CreateRoleData,
    user_id: &Uuid,
) -> Result<Uuid, LateriteError> {
    ensure_permissions(
        *user_id,
        data.role_associated_id.as_slice(),
        &["roles:create"],
        state,
    )
    .await?;

    validate_permissions(&data.permissions)?;
    let mut tx = state.db_pool.begin().await?;

    let role = Insert::new("roles", state)
        .set("role_name", data.role_name.clone())
        .set("role_association_type", data.role_association_type.clone())
        .set("role_associated_id", data.role_associated_id)
        .returning("role_id")
        .fetch_one_with::<_, ReturningRole>(&mut *tx)
        .await
        .map_err(|e| match e.error.as_str() {
            "duplicate-association" => LateriteError {
                message: format!("A role named '{}' already exists", data.role_name),
                error: "role-already-exists".to_string(),
            },
            _ => e,
        })?;

    insert_permissions(state, &mut tx, &role.role_id, &data.permissions).await?;
    tx.commit().await?;

    Ok(role.role_id)
}
