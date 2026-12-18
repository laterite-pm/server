// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! The tables a request can name columns of, one struct per table with one
//! field per column. A route hands `COLUMNS` to `Columns::checked`, so a new
//! column only has to be added here. `crates/core/tests/tables.rs` fails when
//! a struct and its table in `db/` drift apart.

use chrono::{DateTime, Utc};
use laterite_macros::Table;
use serde_json::Value;
use uuid::Uuid;

pub trait Table {
    /// Without the prefix.
    const NAME: &'static str;
    /// The columns a request may select and order by.
    const COLUMNS: &'static [&'static str];
    /// Columns of the table that never leave the server.
    const HIDDEN: &'static [&'static str];
}

#[derive(Table)]
#[table("tasks")]
pub struct Tasks {
    pub task_closed: Option<DateTime<Utc>>,
    pub task_created: DateTime<Utc>,
    pub task_description: Option<Value>,
    pub task_due_end: Option<DateTime<Utc>>,
    pub task_due_start: Option<DateTime<Utc>>,
    pub task_id: Uuid,
    pub task_name: String,
    pub task_trashed: Option<DateTime<Utc>>,
    pub task_creator_id: Uuid,
}

#[derive(Table)]
#[table("projects")]
pub struct Projects {
    pub project_archived: Option<DateTime<Utc>>,
    pub project_client_id: Option<Uuid>,
    pub project_color: Option<String>,
    pub project_created: DateTime<Utc>,
    pub project_description: Option<Value>,
    pub project_description_title: Option<String>,
    pub project_due: Option<DateTime<Utc>>,
    pub project_icon: Option<String>,
    pub project_id: Uuid,
    pub project_name: String,
    pub project_status: Option<Uuid>,
    pub project_status_date: Option<DateTime<Utc>>,
    pub project_trashed: Option<DateTime<Utc>>,
    pub project_visibility: i32,
}

#[derive(Table)]
#[table("comments")]
pub struct Comments {
    pub comment_id: Uuid,
    pub comment_associated_id: Uuid,
    pub comment_association_type: String,
    pub comment_parent_id: Option<Uuid>,
    pub comment_user_id: Option<Uuid>,
    pub comment_body: Value,
    pub comment_created: DateTime<Utc>,
    pub comment_edited: Option<DateTime<Utc>>,
    pub comment_trashed: Option<DateTime<Utc>>,
}

#[derive(Table)]
#[table("activity_log")]
pub struct ActivityLog {
    pub log_id: i64,
    pub log_entity: String,
    pub log_action: String,
    pub log_entity_id: Uuid,
    pub log_associated_id: Option<Uuid>,
    pub log_meta: Option<Value>,
    pub log_date: DateTime<Utc>,
    pub log_user_id: Uuid,
}

#[derive(Table)]
#[table("pins")]
pub struct Pins {
    pub pin_associated_id: Uuid,
    pub pin_id: i32,
    pub pin_order_key: String,
    pub pin_type: String,
    pub pin_user_id: Uuid,
}

#[derive(Table)]
#[table("pages")]
pub struct Pages {
    pub page_id: Uuid,
    pub page_title: String,
    pub page_icon: Option<String>,
    pub page_visibility: i32,
    pub page_type: String,
    pub page_meta: Option<Value>,
    pub page_order_key: String,
    pub page_association_type: String,
    pub page_associated_id: Uuid,
    pub page_user_id: Option<Uuid>,
    pub page_created: DateTime<Utc>,
}

#[derive(Table)]
#[table("project_templates")]
pub struct ProjectTemplates {
    pub template_id: Uuid,
    pub template_name: String,
    pub template_description: Option<String>,
    pub template_icon: Option<String>,
    pub template_color: Option<String>,
    pub template_user_id: Option<Uuid>,
    pub template_created: DateTime<Utc>,
    // A whole project; `export_template` is the only way out.
    #[hidden]
    pub template_data: Value,
}

#[derive(Table)]
#[table("status")]
pub struct Statuses {
    pub status_color: String,
    pub status_icon: Option<String>,
    pub status_id: Uuid,
    pub status_name: String,
    pub status_type: String,
    pub status_association_type: Option<String>,
    pub status_associated_id: Option<Uuid>,
    pub status_is_final: bool,
}

#[derive(Table)]
#[table("users")]
pub struct Users {
    pub email: String,
    pub user_created: DateTime<Utc>,
    pub first_name: String,
    pub last_name: String,
    #[hidden]
    pub password: Option<String>,
    pub user_id: Uuid,
    pub user_status: String,
    pub user_last_login: Option<DateTime<Utc>>,
    pub email_verified: Option<DateTime<Utc>>,
    pub user_avatar_file_id: Option<Uuid>,
}

#[derive(Table)]
#[table("planner_events")]
pub struct PlannerEvents {
    pub event_id: Uuid,
    pub event_name: String,
    pub event_description: Option<Value>,
    pub event_start: DateTime<Utc>,
    pub event_end: DateTime<Utc>,
    pub event_all_day: bool,
    pub event_disallow_overlap: bool,
    pub event_created: DateTime<Utc>,
    pub event_resource_id: Option<Uuid>,
    pub event_resource_type: Option<String>,
    pub event_color: Option<String>,
}

#[derive(Table)]
#[table("files")]
pub struct Files {
    pub file_id: Uuid,
    pub file_name: String,
    pub file_type: String,
    pub file_user_id: Option<Uuid>,
    pub file_created: DateTime<Utc>,
    pub file_updated: Option<DateTime<Utc>>,
    pub file_trashed: Option<DateTime<Utc>>,
}

#[derive(Table)]
#[table("directories")]
pub struct Directories {
    pub directory_associated_id: Uuid,
    pub directory_created: DateTime<Utc>,
    pub directory_id: Uuid,
    pub directory_name: String,
    pub directory_parent_id: Option<Uuid>,
}

/// What any signed-in user may read of another user.
#[derive(Table)]
#[table("users")]
pub struct UserProfiles {
    pub user_id: Uuid,
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub user_created: DateTime<Utc>,
}
