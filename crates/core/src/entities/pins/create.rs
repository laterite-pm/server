// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    database::query::{col, Insert, Order, Select},
    entities::{
        pins::PinType,
        projects::{ensure_project_access, project_exists},
    },
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

pub async fn create_pin(
    state: &AppState,
    associated_id: Uuid,
    pin_type: PinType,
    user_id: Uuid,
) -> Result<i32, LateriteError> {
    match pin_type {
        PinType::Project => {
            ensure_project_access(state, associated_id, user_id).await?;
            project_exists(state, &associated_id).await?;
        }
    }

    let order_key = match Select::new("pins", state)
        .column("pin_order_key")
        .filter(col("pin_type").eq(pin_type.as_str()))
        .filter(col("pin_user_id").eq(user_id))
        .order_by(vec!["pin_order_key".to_string()])
        .collate("C".to_string())
        .order(Order::Desc)
        .fetch_one::<(Option<String>,)>()
        .await
    {
        Ok((key,)) => generate_key_between(key.as_deref(), None)?,
        Err(e) if e.error == "row-not-found" => generate_key_between(None, None)?,
        Err(e) => return Err(e),
    };

    let (pin_id,) = Insert::new("pins", state)
        .set("pin_associated_id", associated_id)
        .set("pin_type", pin_type.as_str())
        .set("pin_user_id", user_id)
        .set("pin_order_key", order_key)
        .returning("pin_id")
        .fetch_one::<(i32,)>()
        .await?;

    Ok(pin_id)
}
