// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    database::query::Insert,
    entities::settings::apply_default_theme,
    utils::{error::LateriteError, hash::hash_password},
    AppState,
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct RegisterData {
    pub email: String,
    pub password: String,
    pub first_name: String,
    pub last_name: String,
}

#[derive(FromRow)]
struct ReturningUser {
    user_id: Uuid,
}

/// Registers a new user, hashing the password before it is stored.
///
/// # Arguments
///
/// * `state` - Application state
/// * `data` - The new user's credentials and profile.
///
/// # Returns
///
/// * `Result<Uuid, LateriteError>` - The generated user ID on success or a LateriteError on failure.
pub async fn register(state: &AppState, data: &RegisterData) -> Result<Uuid, LateriteError> {
    let password = hash_password(data.password.clone()).await?;

    let mut tx = state.db_pool.begin().await?;

    let user = Insert::new("users", state)
        .set("email", data.email.clone())
        .set("password", password)
        .set("first_name", data.first_name.clone())
        .set("last_name", data.last_name.clone())
        .entity_column("user_id")
        .returning("user_id")
        .fetch_one_with::<_, ReturningUser>(&mut *tx)
        .await?;

    apply_default_theme(&mut *tx, state, user.user_id).await?;

    tx.commit().await?;

    Ok(user.user_id)
}
