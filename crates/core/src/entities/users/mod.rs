// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod approve;
mod avatar;
mod block;
mod grant;
mod name;
mod permissions;
mod roles;
mod shared;
mod update;
mod user_data;
mod utils;

use laterite_macros::optional_fields;
use serde::Serialize;
use sqlx::prelude::FromRow;
use uuid::Uuid;

pub use approve::approve_user;
pub use avatar::{fetch_provider_picture_job, get_user_avatar, UserAvatar};
pub use block::set_user_blocked;
pub use grant::{grant_permissions, revoke_permissions, UserPermission};
pub use name::{display_name, initials};
pub use permissions::{
    ensure_own_resource, ensure_permissions, get_user_permissions, has_permissions,
    ScopedPermission,
};
pub use roles::{get_user_roles, set_user_roles, UserRole, UserRoleRow};
pub use shared::{get_shared_with_user, SharedWithUser};
pub use update::update_user;
pub use user_data::{user_data, User};
pub use utils::{user_exists, user_id_by_email};

pub const USER_PERMISSIONS: &[&str] = &[
    "create",
    "read",
    "update",
    "grant-permissions",
    "revoke-permissions",
    "read-permissions",
    "read-risk",
    "block",
];

#[optional_fields]
#[derive(FromRow, Serialize, Debug)]
pub struct UserRow {
    user_id: Option<Uuid>,
    email: Option<String>,
    first_name: Option<String>,
    last_name: Option<String>,
}
