// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    actor::Actor,
    database::query::{col, Insert, Order, Select},
    entities::pages::{ensure_page_permission, Page},
    entities::planner::ensure_planner_allows,
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

#[derive(Debug, Deserialize, Serialize, Clone, Copy, sqlx::Type)]
#[serde(rename_all = "kebab-case")]
#[sqlx(type_name = "varchar", rename_all = "kebab-case")]
pub enum PageType {
    TaskBoard,
    TaskList,
    Files,
    ProjectOverview,
    Planner,
    Notepad,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CreatePageData {
    pub page_title: String,
    pub page_type: PageType,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_icon: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_visibility: Option<i32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_meta: Option<Value>,
}

#[derive(FromRow)]
struct ReturningPage {
    page_id: Uuid,
}

pub async fn create_page(
    state: &AppState,
    association_type: &str,
    associated_id: &Uuid,
    data: &CreatePageData,
    user_id: &Uuid,
) -> Result<Uuid, LateriteError> {
    ensure_page_permission(state, user_id, association_type, associated_id, "create").await?;

    // A planner page shows the planner, so it takes reading it
    if matches!(data.page_type, PageType::Planner) {
        ensure_planner_allows(state, association_type, *associated_id, *user_id, "read").await?;
    }

    let order_key = match Select::new("pages", state)
        .column("page_order_key")
        .filter(col("page_association_type").eq(association_type.to_string()))
        .filter(col("page_associated_id").eq(*associated_id))
        .order_by(vec!["page_order_key".to_string()])
        .collate("C".to_string())
        .order(Order::Desc)
        .fetch_one::<Page>()
        .await
    {
        Ok(p) => generate_key_between(p.page_order_key.as_deref(), None)?,
        Err(e) if e.error == "row-not-found" => generate_key_between(None, None)?,
        Err(e) => return Err(e),
    };

    let page = Insert::new("pages", state)
        .set("page_title", data.page_title.clone())
        .set("page_type", data.page_type)
        .set("page_icon", data.page_icon.clone())
        .set("page_visibility", data.page_visibility.unwrap_or(1))
        .set("page_meta", data.page_meta.clone())
        .set("page_order_key", order_key)
        .set("page_association_type", association_type.to_string())
        .set("page_associated_id", *associated_id)
        .set("page_user_id", *user_id)
        .returning("page_id")
        .fetch_one::<ReturningPage>()
        .await?;

    let log_entity: ActivityLogEntity =
        serde_json::from_value(serde_json::json!(association_type))?;

    CreateActivityLogData {
        log_entity,
        log_action: "create-page".to_string(),
        log_entity_id: *associated_id,
        log_associated_id: None,
        log_meta: Some(serde_json::json!({
            "page_id": page.page_id,
            "page_title": data.page_title,
        })),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(page.page_id)
}
