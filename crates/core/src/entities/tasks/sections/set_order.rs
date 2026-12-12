// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
    {
        database::query::{col, Update},
        entities::tasks::{ensure_section_access, get_task_section_associated_id},
    },
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct SetTaskSectionOrderData {
    previous_order_key: Option<String>,
    next_order_key: Option<String>,
}

/// Updates the order of a task section in the database.
///
/// # Arguments
///
/// * `state` - Application state
/// * `section_id` - The UUID of the task section to update
/// * `user_id` - The UUID of the user updating the order
/// * `data` - Order data containing previous and next order keys
///
/// # Returns
///
/// * `Result<(), LateriteError>` - Returns `Ok(())` on success or a `LateriteError` on failure.
pub async fn set_task_section_order(
    state: &AppState,
    section_id: &Uuid,
    user_id: &Uuid,
    data: &SetTaskSectionOrderData,
) -> Result<(), LateriteError> {
    let section_associated_id = get_task_section_associated_id(state, *section_id).await?;
    ensure_section_access(state, section_associated_id, *user_id).await?;

    // Determine if the order actually has to be updated
    if data.previous_order_key.is_none() && data.next_order_key.is_none() {
        return Ok(());
    }

    let order_key = generate_key_between(
        data.previous_order_key.as_deref(),
        data.next_order_key.as_deref(),
    )?;

    Update::new("task_sections", state)
        .filter(col("section_id").eq(*section_id))
        .set("section_order_key", order_key)
        .execute()
        .await?;

    Ok(())
}
