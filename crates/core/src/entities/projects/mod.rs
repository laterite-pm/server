// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod archive;
mod collaborators;
mod create;
mod delete;
mod update;
mod utils;

pub use archive::{archive_project, ArchiveProjectOptions};
pub use collaborators::*;
pub use create::{create_project, CreateProjectData};
pub use delete::{delete_project, trash_project, TrashProjectOptions};
pub use update::update_project;
pub use utils::{
    ensure_project_access, ensure_visibility_allowed, is_project_collaborator, project_exists,
};

use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

pub const PROJECT_PERMISSIONS: &[&str] = &[
    "read",
    "create",
    "update",
    "delete",
    "set-status",
    "view-collaborators",
    "manage-collaborators",
    "create-pages",
    "update-pages",
    "delete-pages",
];

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct Project {
    pub project_id: Option<Uuid>,
    pub project_status: Option<Uuid>,
    pub project_name: Option<String>,
    pub project_description: Option<Value>,
    pub project_description_title: Option<String>,
    pub project_color: Option<String>,
    pub project_icon: Option<String>,
    pub project_visibility: Option<i32>,
}
