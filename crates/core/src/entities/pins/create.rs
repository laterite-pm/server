// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::{
    database::{
        query::{col, Order, Select},
        query_v1::Insert,
    },
    entities::pins::Pin,
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CreatePinData {
    pin_associated_id: String,
    pin_type: String,
    pin_user_id: String,
    pin_order_key: String,
}

pub async fn create_pin(
    state: &AppState,
    associated_id: String,
    pin_type: String,
    user_id: String, // TODO use for activity log
) -> Result<Option<String>, LateriteError> {
    let order_key = match Select::new("pins", state)
        .column("pin_order_key")
        .filter(col("pin_type").eq(pin_type.clone()))
        .filter(col("pin_user_id").eq(user_id.clone()))
        .order_by(vec!["pin_order_key".to_string()])
        .collate("C".to_string())
        .order(Order::Desc)
        .fetch_one::<Pin>()
        .await
    {
        Ok(p) => generate_key_between(p.pin_order_key.as_deref(), None)?,
        Err(e) if e.error == "row-not-found" => generate_key_between(None, None)?,
        Err(e) => return Err(e),
    };

    Insert::new(
        "pins",
        &state,
        CreatePinData {
            pin_associated_id: associated_id,
            pin_type,
            pin_user_id: user_id,
            pin_order_key: order_key,
        },
    )
    .return_column("pin_id")
    .insert()
    .await
}
