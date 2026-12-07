// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    database::query::{col, Select, Update},
    entities::pins::Pin,
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct SetPinOrderData {
    previous_order_key: Option<String>,
    next_order_key: Option<String>,
}

/// Places a pin between its new neighbours by giving it a fresh order key.
/// Scoped to `user_id` so a user can only reorder their own pins.
pub async fn set_pin_order(
    state: &AppState,
    pin_id: i32,
    user_id: &Uuid,
    data: &SetPinOrderData,
) -> Result<(), LateriteError> {
    Select::new("pins", state)
        .column("pin_id")
        .filter(col("pin_id").eq(pin_id))
        .filter(col("pin_user_id").eq(*user_id))
        .fetch_one::<Pin>()
        .await?;

    if data.previous_order_key.is_none() && data.next_order_key.is_none() {
        return Ok(());
    }

    let order_key = generate_key_between(
        data.previous_order_key.as_deref(),
        data.next_order_key.as_deref(),
    )?;

    Update::new("pins", state)
        .filter(col("pin_id").eq(pin_id))
        .filter(col("pin_user_id").eq(*user_id))
        .set("pin_order_key", order_key)
        .execute()
        .await?;

    Ok(())
}
