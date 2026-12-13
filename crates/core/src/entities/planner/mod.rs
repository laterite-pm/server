// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;

mod access;
mod create;
mod delete;
mod share;
mod update;

pub use access::{ensure_can_change_event, ensure_planner_allows, planner_allows};
pub use create::{create_planner_events, CreatePlannerEventData};
pub use delete::delete_planner_event;
pub use share::{get_managed_planners, share_planner, stop_sharing_planner};
pub use update::update_planner_event;

/// Held on a user or a project, they are for their planner: reading it, and
/// creating, changing and deleting its events. Held everywhere, they are for
/// every planner.
pub const PLANNER_PERMISSIONS: &[&str] = &["read", "create", "update", "delete"];

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct PlannerEvent {
    pub event_name: Option<String>,
    pub event_description: Option<Value>,
    pub event_start: Option<DateTime<Utc>>,
    pub event_end: Option<DateTime<Utc>>,
    pub event_all_day: Option<bool>,
    pub event_disallow_overlap: Option<bool>,
    pub event_color: Option<String>,
}
