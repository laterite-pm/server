// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    database::query::{col, Delete},
    utils::error::LateriteError,
    AppState,
};

/// Deletes the notifications whose `notification_associated_id` is one of
/// `associated_ids`.
pub async fn delete_notifications(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    associated_ids: &[Uuid],
) -> Result<(), LateriteError> {
    if associated_ids.is_empty() {
        return Ok(());
    }

    Delete::new("notifications", state)
        .filter(col("notification_associated_id").in_values(associated_ids))
        .execute_with(&mut **tx)
        .await?;

    Ok(())
}
