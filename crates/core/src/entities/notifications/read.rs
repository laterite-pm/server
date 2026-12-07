// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    database::{
        query::{col, Select, Update},
        query_v1::JsonRow,
    },
    entities::notifications::select::{delivery_association_type, delivery_detail_select},
    utils::error::LateriteError,
    AppState,
};

/// The delivery with its notification plus the association-specific rest,
/// in the same row shape `dispatch_notification` streams.
/// Fails with `notification-not-found` when the delivery is not the user's.
pub async fn get_delivery(
    state: &AppState,
    user_id: Uuid,
    delivery_id: Uuid,
) -> Result<Vec<JsonRow>, LateriteError> {
    let association_type = delivery_association_type(state, user_id, delivery_id)
        .await
        .map_err(|e| {
            if e.error == "row-not-found" {
                LateriteError {
                    message: format!("Notification with ID '{delivery_id}' does not exist"),
                    error: "notification-not-found".to_string(),
                }
            } else {
                e
            }
        })?;

    let rows = delivery_detail_select(state, association_type)
        .filter(col("delivery_id").eq(delivery_id))
        .filter(col("delivery_user_id").eq(user_id))
        .fetch_all::<JsonRow>()
        .await?;

    if rows.is_empty() {
        return Err(LateriteError {
            message: format!("Notification with ID '{delivery_id}' does not exist"),
            error: "notification-not-found".to_string(),
        });
    }

    Ok(rows)
}

/// Idempotent: a delivery that is already read keeps its original read time.
/// Fails with `notification-not-found` when the delivery is not the user's.
pub async fn mark_delivery_read(
    state: &AppState,
    user_id: Uuid,
    delivery_id: Uuid,
) -> Result<(), LateriteError> {
    let exists = Select::new("notification_deliveries", state)
        .filter(col("delivery_id").eq(delivery_id))
        .filter(col("delivery_user_id").eq(user_id))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("Notification with ID '{delivery_id}' does not exist"),
            error: "notification-not-found".to_string(),
        });
    }

    Update::new("notification_deliveries", state)
        .set_raw("delivery_read_at", "NOW()")
        .filter(col("delivery_id").eq(delivery_id))
        .filter(col("delivery_user_id").eq(user_id))
        .filter(col("delivery_read_at").is_null())
        .execute()
        .await
}
