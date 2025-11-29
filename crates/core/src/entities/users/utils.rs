// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    utils::error::LateriteError,
    AppState,
};

pub async fn user_exists(state: &AppState, user_id: &Uuid) -> Result<(), LateriteError> {
    let exists = Select::new("users", &state)
        .filter(col("user_id").eq(user_id.clone()))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("User with ID '{}' does not exist", user_id),
            error: "user-not-found".to_string(),
        });
    }

    Ok(())
}

pub async fn user_id_by_email(state: &AppState, email: &str) -> Result<Uuid, LateriteError> {
    let user_id = Select::new("users", state)
        .column("user_id")
        .filter(col("email").eq(email.to_string()))
        .fetch_one::<(Uuid,)>()
        .await?;

    Ok(user_id.0)
}
