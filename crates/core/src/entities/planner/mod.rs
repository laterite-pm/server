// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

mod associations;
mod create;
mod update;

pub use associations::{create_planner_event_association, CreatePlannerEventAssociationData};
pub use create::{create_planner_event, CreatePlannerEventData};
pub use update::update_planner_event;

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
