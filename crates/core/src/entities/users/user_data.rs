// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    {
        database::query::{col, Select},
        entities::settings::get_user_settings,
        entities::users::{display_name, get_user_permissions, ScopedPermission},
    },
    utils::error::LateriteError,
    AppState,
};

#[derive(Serialize, Deserialize)]
pub struct User {
    user_id: Uuid,
    email: String,
    first_name: String,
    last_name: String,
    permissions: Vec<ScopedPermission>,
    display_name: String,
    settings: Map<String, Value>,
}

// In this file specifically we need the user row to be more strict than the general one is
#[derive(FromRow, Debug)]
struct UserRow {
    user_id: Uuid,
    email: String,
    first_name: String,
    last_name: String,
}

/// Retrieves a user's profile data from the database and enriches it with
/// derived display information.
///
/// # Arguments
///
/// * `user_id` - The ID of the user to retrieve data for
/// * `state` - Shared application state used for database access and permission lookup
///
/// # Returns
///
/// * `Result<User, LateriteError>` - Returns the user's stored fields, a derived
///   `display_name`, and resolved permissions on success, or a `LateriteError` on failure
pub async fn user_data(user_id: Uuid, state: &AppState) -> Result<User, LateriteError> {
    let user = Select::new("users", state)
        .columns(["email", "first_name", "last_name", "user_id"])
        .filter(col("user_id").eq(user_id))
        .fetch_one::<UserRow>()
        .await?;

    let display_name = display_name(Some(&user.first_name), Some(&user.last_name))
        .unwrap_or_default();

    let permissions = get_user_permissions(user_id, None, state).await?;
    let settings = get_user_settings(state, &user_id).await?;

    Ok(User {
        user_id: user.user_id,
        email: user.email,
        first_name: user.first_name,
        last_name: user.last_name,
        display_name,
        permissions,
        settings,
    })
}
