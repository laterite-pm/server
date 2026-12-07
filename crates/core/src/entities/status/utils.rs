// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only


use uuid::Uuid;

use crate::{
    {
        database::query::{col, Select},
        entities::status::StatusType,
    },
    utils::error::LateriteError,
    AppState,
};

pub async fn status_exists(
    state: &AppState,
    status_id: &Uuid,
    status_type: StatusType,
) -> Result<(), LateriteError> {
    let exists = Select::new("status", &state)
        .filter(col("status_id").eq(status_id.clone()))
        .filter(col("status_type").eq(status_type.as_str()))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("Status with ID '{}' does not exist", status_id),
            error: "status-not-found".to_string(),
        });
    }

    Ok(())
}
