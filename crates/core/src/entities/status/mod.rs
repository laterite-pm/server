// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;
use uuid::Uuid;

mod create;
mod delete;
mod update;
pub mod utils;

pub use create::{create_status, CreateStatusData};
pub use delete::delete_status;
pub use update::update_status;
pub use utils::status_exists;

#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(rename_all = "lowercase")]
pub enum StatusType {
    Project,
    Task,
}

impl StatusType {
    pub fn as_str(&self) -> &'static str {
        match self {
            StatusType::Project => "project",
            StatusType::Task => "task",
        }
    }
}

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct Status {
    pub status_id: Option<Uuid>,
    pub status_name: Option<String>,
    pub status_color: Option<String>,
    pub status_icon: Option<String>,
    pub status_type: Option<String>,
    pub status_is_final: Option<bool>,
    pub status_association_type: Option<String>,
    pub status_associated_id: Option<Uuid>,
}
