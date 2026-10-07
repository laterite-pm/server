// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;
use uuid::Uuid;

mod create;
mod permissions;
mod update;

pub use create::{create_role, CreateRoleData};
pub use permissions::get_role_permissions;
pub use update::{update_role, UpdateRoleData};

pub const ROLE_PERMISSIONS: &[&str] = &["create", "read", "update", "delete"];

#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct Role {
    pub role_id: Uuid,
    pub role_name: String,
    pub role_association_type: Option<String>,
    pub role_associated_id: Option<Uuid>,
    /// Set when the role is tied to a project.
    pub project_name: Option<String>,
    pub project_icon: Option<String>,
    pub project_color: Option<String>,
}
