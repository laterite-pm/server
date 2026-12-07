// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::json;
use uuid::Uuid;

use crate::{
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    actor::Actor,
    database::{
        query::{col, Delete, Select},
    },
    entities::pages::{ensure_page_permission, Page},
    utils::error::LateriteError,
    AppState,
};

pub async fn delete_page(
    state: &AppState,
    page_id: &Uuid,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    let page = Select::new("pages", state)
        .columns(vec![
            "page_title",
            "page_association_type",
            "page_associated_id",
        ])
        .filter(col("page_id").eq(*page_id))
        .fetch_one::<Page>()
        .await?;

    let association_type = page.page_association_type.unwrap_or_default();
    let associated_id = page.page_associated_id.unwrap_or_default();

    ensure_page_permission(state, user_id, &association_type, &associated_id, "delete").await?;

    Delete::new("pages", state)
        .filter(col("page_id").eq(*page_id))
        .execute()
        .await?;

    let log_entity: ActivityLogEntity = serde_json::from_value(json!(association_type))?;

    CreateActivityLogData {
        log_entity,
        log_action: "delete-page".to_string(),
        log_entity_id: associated_id,
        log_associated_id: None,
        log_meta: Some(json!({
            "page_id": page_id,
            "page_title": page.page_title,
        })),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}
