// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;

mod associations;
mod collaborators;
mod create;
mod delete;
mod fields;
mod recalculate_order;
pub mod sections;
mod set_closed;
mod set_due;
mod set_order;
mod set_status;
mod update;
mod utils;

pub use associations::*;
pub use collaborators::*;
pub use create::{create_task, CreateTaskData};
pub use delete::{delete_tasks, trash_task, TrashTaskOptions};
pub use fields::{field_value_rows, get_task_field_values, set_task_field};
pub use recalculate_order::{recalculate_task_order_keys, RecalculatedOrderKeys};
pub use set_closed::set_task_closed;
pub use set_due::set_task_due;
pub use set_order::{set_task_order, SetTaskOrderData};
pub use set_status::set_task_status;
pub use update::update_task;
pub use utils::{
    can_access_task, ensure_section_access, ensure_task_access, get_subtask_ids,
    get_task_ancestor_ids, get_task_parents, get_task_permission_associated_ids,
    get_task_section_associated_id, is_task_collaborator, task_exists,
};
use uuid::Uuid;

use crate::database::query_v1::JsonRow;

pub const TASK_PERMISSIONS: &[&str] = &[
    "read",
    "create",
    "update",
    "delete",
    "set-status",
    "set-field",
    "comment",
];

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct Task {
    pub task_id: Option<Uuid>,
    pub task_name: Option<String>,
    pub task_description: Option<Value>,

    pub task_due_start: Option<DateTime<Utc>>,
    pub task_due_end: Option<DateTime<Utc>>,

    pub task_section: Option<i32>,
    pub section_name: Option<String>,

    pub task_association_order_key: Option<String>,
    pub task_association_created: Option<DateTime<Utc>>,
    pub task_association_associated_id: Option<Uuid>,
}

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct TaskAssociation {
    pub task_association_order_key: Option<String>,
    pub task_association_created: Option<DateTime<Utc>>,
    pub task_association_associated_id: Option<Uuid>,
    pub task_association_section_id: Option<Uuid>,
}

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct TaskSection {
    pub section_id: Option<Uuid>,
    pub section_name: Option<String>,
    pub section_color: Option<String>,
    pub section_order_key: Option<String>,

    #[sqlx(skip)]
    pub tasks: Option<Vec<JsonRow>>,

    #[sqlx(skip)]
    pub has_more_tasks: Option<bool>,
}

/// The window a task's due date falls in, relative to the day the request is
/// made. `None` holds the tasks without a due date.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum DueBucket {
    Overdue,
    Today,
    Tomorrow,
    ThisWeek,
    ThisMonth,
    Later,
    None,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TaskDueGroup {
    pub due: DueBucket,

    /// The window the bucket covers, inclusive of `due_from` and exclusive of
    /// `due_to`. Both are open ended for `Overdue`, `Later` and `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_from: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_to: Option<DateTime<Utc>>,

    pub tasks: Option<Vec<JsonRow>>,
    pub has_more_tasks: Option<bool>,
}

/// A group without a `user_id` holds the tasks that have no assignee.
#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct TaskAssigneeGroup {
    pub user_id: Option<Uuid>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,

    #[sqlx(skip)]
    pub tasks: Option<Vec<JsonRow>>,

    #[sqlx(skip)]
    pub has_more_tasks: Option<bool>,
}

/// A group of a select or tags field. One without an `option_id` holds the
/// tasks that have no value for the field.
#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct TaskFieldGroup {
    pub option_id: Option<Uuid>,
    pub option_name: Option<String>,
    pub option_color: Option<String>,
    pub option_icon: Option<String>,
    pub option_order_key: Option<String>,

    #[sqlx(skip)]
    pub tasks: Option<Vec<JsonRow>>,

    #[sqlx(skip)]
    pub has_more_tasks: Option<bool>,
}

/// A group without a `status_id` holds the tasks that have none.
#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct TaskStatusGroup {
    pub status_id: Option<Uuid>,
    pub status_name: Option<String>,
    pub status_color: Option<String>,
    pub status_icon: Option<String>,
    pub status_is_final: Option<bool>,

    #[sqlx(skip)]
    pub tasks: Option<Vec<JsonRow>>,

    #[sqlx(skip)]
    pub has_more_tasks: Option<bool>,
}
