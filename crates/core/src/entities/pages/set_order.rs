// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    database::query::{col, Select, Update},
    entities::pages::{ensure_page_permission, Page},
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct SetPageOrderData {
    previous_order_key: Option<String>,
    next_order_key: Option<String>,
}

/// Places a page between its new neighbours by giving it a fresh order key.
///
/// Requires the `update` page permission on the page's association.
pub async fn set_page_order(
    state: &AppState,
    page_id: &Uuid,
    user_id: &Uuid,
    data: &SetPageOrderData,
) -> Result<(), LateriteError> {
    let page = Select::new("pages", state)
        .columns(vec!["page_association_type", "page_associated_id"])
        .filter(col("page_id").eq(*page_id))
        .fetch_one::<Page>()
        .await?;

    let association_type = page.page_association_type.unwrap_or_default();
    let associated_id = page.page_associated_id.unwrap_or_default();

    ensure_page_permission(state, user_id, &association_type, &associated_id, "update").await?;

    if data.previous_order_key.is_none() && data.next_order_key.is_none() {
        return Ok(());
    }

    let order_key = generate_key_between(
        data.previous_order_key.as_deref(),
        data.next_order_key.as_deref(),
    )?;

    Update::new("pages", state)
        .filter(col("page_id").eq(*page_id))
        .set("page_order_key", order_key)
        .execute()
        .await?;

    Ok(())
}
