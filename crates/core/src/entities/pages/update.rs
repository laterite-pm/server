// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    actor::Actor,
    database::query::{col, Select, Update},
    entities::pages::{ensure_page_permission, Page},
    entities::planner::ensure_planner_allows,
    utils::error::LateriteError,
    AppState,
};

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct UpdatePageData {
    pub page_title: Option<String>,
    pub page_icon: Option<String>,
    pub page_visibility: Option<i32>,
    pub page_type: Option<String>,
    pub page_meta: Option<Value>,
    pub page_order_key: Option<String>,
}

pub async fn update_page(
    state: &AppState,
    page_id: &Uuid,
    user_id: &Uuid,
    data: &UpdatePageData,
) -> Result<(), LateriteError> {
    let old = Select::new("pages", state)
        .columns([
            "page_title",
            "page_icon",
            "page_visibility",
            "page_type",
            "page_meta",
            "page_order_key",
            "page_association_type",
            "page_associated_id",
        ])
        .filter(col("page_id").eq(*page_id))
        .fetch_one::<Page>()
        .await?;

    let association_type = old.page_association_type.unwrap_or_default();
    let associated_id = old.page_associated_id.unwrap_or_default();

    ensure_page_permission(state, user_id, &association_type, &associated_id, "update").await?;

    // Making a planner page is adding one
    if data.page_type.as_deref() == Some("planner") {
        ensure_planner_allows(state, &association_type, associated_id, *user_id, "read").await?;
    }

    let mut update = Update::new("pages", state).filter(col("page_id").eq(*page_id));
    let mut changes = serde_json::Map::new();

    if let Some(v) = &data.page_title {
        update = update.set("page_title", v.clone());
        changes.insert(
            "page_title".to_string(),
            json!({"from": old.page_title, "to": v}),
        );
    }
    if let Some(v) = &data.page_icon {
        update = update.set("page_icon", v.clone());
        changes.insert(
            "page_icon".to_string(),
            json!({"from": old.page_icon, "to": v}),
        );
    }
    if let Some(v) = data.page_visibility {
        update = update.set("page_visibility", v);
        changes.insert(
            "page_visibility".to_string(),
            json!({"from": old.page_visibility, "to": v}),
        );
    }
    if let Some(v) = &data.page_type {
        update = update.set("page_type", v.clone());
        changes.insert(
            "page_type".to_string(),
            json!({"from": old.page_type, "to": v}),
        );
    }
    if let Some(v) = &data.page_meta {
        update = update.set("page_meta", v.clone());
        changes.insert(
            "page_meta".to_string(),
            json!({"from": old.page_meta, "to": v}),
        );
    }
    if let Some(v) = &data.page_order_key {
        update = update.set("page_order_key", v.clone());
        changes.insert(
            "page_order_key".to_string(),
            json!({"from": old.page_order_key, "to": v}),
        );
    }

    update.execute().await?;

    let log_entity: ActivityLogEntity = serde_json::from_value(json!(association_type))?;

    CreateActivityLogData {
        log_entity,
        log_action: "update-page".to_string(),
        log_entity_id: associated_id,
        log_associated_id: None,
        log_meta: Some(json!({
            "page_id": page_id,
            "changes": changes,
        })),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}
