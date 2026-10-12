// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

mod create;
mod delete;
mod set_order;
mod update;
pub mod utils;

pub use create::{create_page, CreatePageData};
pub use delete::delete_page;
pub use set_order::{set_page_order, SetPageOrderData};
pub use update::{update_page, UpdatePageData};
pub use utils::ensure_page_permission;

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct Page {
    pub page_id: Option<Uuid>,
    pub page_title: Option<String>,
    pub page_icon: Option<String>,
    pub page_visibility: Option<i32>,
    pub page_type: Option<String>,
    pub page_meta: Option<Value>,
    pub page_order_key: Option<String>,
    pub page_association_type: Option<String>,
    pub page_associated_id: Option<Uuid>,
    pub page_user_id: Option<Uuid>,
    pub page_created: Option<DateTime<Utc>>,
}
