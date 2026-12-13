// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

mod access;
mod create;
mod share;
mod update;

pub use access::{can_manage_planner, ensure_can_manage_planner};
pub use create::{create_planner_events, CreatePlannerEventData};
pub use share::{get_managed_planners, get_planner_managers, share_planner, stop_sharing_planner};
pub use update::update_planner_event;

/// Held on a user, `manage` is for their planner. Held everywhere, it is for
/// every planner.
pub const PLANNER_PERMISSIONS: &[&str] = &["manage"];

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct PlannerEvent {
    pub event_id: Option<Uuid>,
    pub event_name: Option<String>,
    pub event_description: Option<Value>,
    pub event_start: Option<DateTime<Utc>>,
    pub event_end: Option<DateTime<Utc>>,
    pub event_all_day: Option<bool>,
    pub event_disallow_overlap: Option<bool>,
    pub event_resource_id: Option<Uuid>,
    pub event_resource_type: Option<String>,
}
