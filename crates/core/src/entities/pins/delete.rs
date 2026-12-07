// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    database::query::{col, Delete},
    utils::error::LateriteError,
    AppState,
};

/// Deletes a pin. Scoped to `user_id` so a user can only remove their own pins.
pub async fn delete_pin(
    state: &AppState,
    pin_id: i32,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    let deleted = Delete::new("pins", state)
        .filter(col("pin_id").eq(pin_id))
        .filter(col("pin_user_id").eq(*user_id))
        .execute()
        .await?;

    if deleted == 0 {
        return Err(LateriteError {
            message: format!("Pin with ID '{pin_id}' does not exist"),
            error: "pin-not-found".to_string(),
        });
    }

    Ok(())
}
