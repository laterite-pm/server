// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::permissions::{insert_permissions, role_not_found, validate_permissions};
use crate::{
    database::{
        query::{col, Delete, Select, Update},
    },
    entities::users::ensure_permissions,
    utils::error::LateriteError,
    AppState,
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct UpdateRoleData {
    pub role_name: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_nullable",
        skip_serializing_if = "Option::is_none"
    )]
    pub role_association_type: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "deserialize_nullable",
        skip_serializing_if = "Option::is_none"
    )]
    pub role_associated_id: Option<Option<Uuid>>,
    pub permissions: Option<Vec<String>>,
}

fn deserialize_nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Supplied permissions replace the role's entire permission set; omitted fields are unchanged.
/// A null association type or associated id clears that value.
pub async fn update_role(
    state: &AppState,
    role_id: &Uuid,
    data: &UpdateRoleData,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    ensure_permissions(*user_id, &[], &["roles:update"], state).await?;
    if let Some(permissions) = &data.permissions {
        validate_permissions(permissions)?;
    }

    let mut tx = state.db_pool.begin().await?;
    Select::new("roles", state)
        .column("role_id")
        .filter(col("role_id").eq(*role_id))
        .for_update()
        .fetch_one_with::<_, (Uuid,)>(&mut *tx)
        .await
        .map_err(|e| match e.error.as_str() {
            "row-not-found" => role_not_found(role_id),
            _ => e,
        })?;

    let mut update_query = Update::new("roles", state).filter(col("role_id").eq(*role_id));

    if let Some(role_name) = &data.role_name {
        update_query = update_query.set("role_name", role_name.to_string());
    }

    if let Some(role_association_type) = &data.role_association_type {
        update_query = update_query.set("role_association_type", role_association_type.clone());
    }

    if let Some(role_associated_id) = &data.role_associated_id {
        update_query = update_query.set("role_associated_id", *role_associated_id);
    }

    if data.role_name.is_some()
        || data.role_association_type.is_some()
        || data.role_associated_id.is_some()
    {
        update_query.execute_with(&mut *tx).await?;
    }

    if let Some(permissions) = &data.permissions {
        Delete::new("role_permissions", state)
            .filter(col("role_id").eq(*role_id))
            .execute_with(&mut *tx)
            .await?;
        insert_permissions(state, &mut tx, role_id, permissions).await?;
    }

    tx.commit().await?;

    Ok(())
}
