// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;
use uuid::{uuid, Uuid};

use crate::{
    database::query::{col, or, Join, Select},
    entities::tasks::get_task_permission_associated_ids,
    risk::{RiskEvent, RiskEventType},
    utils::error::LateriteError,
    AppState,
};

#[derive(FromRow, Serialize, Deserialize, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScopedPermission {
    pub permission: String,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_id: Option<Uuid>,

    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_id: Option<Uuid>,
}

pub async fn get_user_permissions(
    user_id: Uuid,
    associated_id: Option<Uuid>,
    state: &AppState,
) -> Result<Vec<ScopedPermission>, LateriteError> {
    let mut permissions = Select::new("user_permissions", state)
        .column("permission")
        .column("resource_id")
        .limit(100)
        .filter(col("user_id").eq(user_id));

    // Task permissions may be granted on the task itself or on any project or
    // user the task is associated with.
    let resource_ids = match associated_id {
        Some(associated_id) => {
            Some(get_task_permission_associated_ids(state, associated_id).await?)
        }
        None => None,
    };

    permissions = if let Some(resource_ids) = &resource_ids {
        permissions.filter_group(or(&[
            col("resource_id").in_values(resource_ids),
            col("resource_id").is_null(),
        ]))
    } else {
        permissions.filter(col("resource_id").is_null())
    };

    let permissions = permissions.fetch_all::<ScopedPermission>().await?;

    let mut role_permissions = Select::new("user_roles", state)
        .destinct(true)
        .column("role_id")
        .limit(100)
        .join(Some(
            Join::inner("role_permissions", "role_id", "role_id").columns(["permission"]),
        ))
        .expression("lt_user_roles.role_associated_id", "resource_id")
        .filter(col("role_user_id").eq(user_id))
        .join(Some(Join::inner("roles", "role_id", "role_id")))
        // A role bound to a specific association only counts when granted for that
        // same association
        .filter_group(or(&[
            col("role_associated_id").table("roles").is_null(),
            col("role_associated_id")
                .table("roles")
                .eq_col("lt_user_roles.role_associated_id"),
        ]))
        // A role held in a project only counts while the user is a collaborator
        // of that project
        .join(Some(Join::left(
            "projects",
            "role_associated_id",
            "project_id",
        )))
        .join(Some(
            Join::left(
                "project_associations",
                "role_associated_id",
                "project_association_project_id",
            )
            .filter(
                col("project_association_associated_id")
                    .table("project_associations")
                    .eq(user_id),
            )
            .filter(
                col("project_association_type")
                    .table("project_associations")
                    .eq("user"),
            ),
        ))
        .filter_group(or(&[
            col("project_id").table("projects").is_null(),
            col("project_association_id")
                .table("project_associations")
                .is_not_null(),
        ]));

    role_permissions = if let Some(resource_ids) = &resource_ids {
        role_permissions.filter_group(or(&[
            col("role_associated_id")
                .table("user_roles")
                .in_values(resource_ids),
            col("role_associated_id").table("user_roles").is_null(),
        ]))
    } else {
        role_permissions.filter(col("role_associated_id").table("user_roles").is_null())
    };

    let role_permissions = role_permissions.fetch_all::<ScopedPermission>().await?;

    let mut combined_permissions: Vec<ScopedPermission> =
        permissions.into_iter().chain(role_permissions).collect();

    combined_permissions.sort();
    combined_permissions.dedup();

    let global: Vec<String> = combined_permissions
        .iter()
        .filter(|p| p.resource_id.is_none())
        .map(|p| p.permission.clone())
        .collect();
    combined_permissions.retain(|p| p.resource_id.is_none() || !global.contains(&p.permission));

    Ok(combined_permissions)
}

/// Returns whether the user holds any of the required permissions, directly or
/// through a role. Direct grants are checked first so the role join only runs
/// when needed.
pub async fn has_permissions(
    user_id: Uuid,
    resource_id: &[Uuid],
    required_permissions: &[&str],
    state: &AppState,
) -> Result<bool, LateriteError> {
    // System users have all permissions
    if user_id == uuid!("00000000-0000-0000-0000-000000000001")
        || user_id == uuid!("00000000-0000-0000-0000-000000000002")
    {
        return Ok(true);
    }

    if required_permissions.is_empty() {
        return Ok(true);
    }

    let required: Vec<String> = required_permissions.iter().map(|p| p.to_string()).collect();

    let mut direct = Select::new("user_permissions", state)
        .filter(col("user_id").eq(user_id))
        .filter(col("permission").in_values(&required));

    direct = if resource_id.is_empty() {
        direct.filter(col("resource_id").is_null())
    } else {
        direct.filter_group(or(&[
            col("resource_id").in_values(resource_id),
            col("resource_id").is_null(),
        ]))
    };

    if direct.exists().await? {
        return Ok(true);
    }

    let mut through_roles = Select::new("user_roles", state)
        .join(Some(Join::inner("role_permissions", "role_id", "role_id")))
        .join(Some(Join::inner("roles", "role_id", "role_id")))
        .filter(col("role_user_id").eq(user_id))
        .filter(
            col("permission")
                .table("role_permissions")
                .in_values(&required),
        )
        .filter_group(or(&[
            col("role_associated_id").table("roles").is_null(),
            col("role_associated_id")
                .table("roles")
                .eq_col("lt_user_roles.role_associated_id"),
        ]))
        // A role held in a project only counts while the user is a collaborator
        // of that project
        .join(Some(Join::left(
            "projects",
            "role_associated_id",
            "project_id",
        )))
        .join(Some(
            Join::left(
                "project_associations",
                "role_associated_id",
                "project_association_project_id",
            )
            .filter(
                col("project_association_associated_id")
                    .table("project_associations")
                    .eq(user_id),
            )
            .filter(
                col("project_association_type")
                    .table("project_associations")
                    .eq("user"),
            ),
        ))
        .filter_group(or(&[
            col("project_id").table("projects").is_null(),
            col("project_association_id")
                .table("project_associations")
                .is_not_null(),
        ]));

    through_roles = if resource_id.is_empty() {
        through_roles.filter(col("role_associated_id").table("user_roles").is_null())
    } else {
        through_roles.filter_group(or(&[
            col("role_associated_id")
                .table("user_roles")
                .in_values(resource_id),
            col("role_associated_id").table("user_roles").is_null(),
        ]))
    };

    through_roles.exists().await
}

/// Refuses access to a resource that belongs to one user only, such as their
/// own task list, when `user_id` is not that user.
pub async fn ensure_own_resource(
    state: &AppState,
    owner_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    if owner_id == user_id {
        return Ok(());
    }

    RiskEvent {
        event_type: RiskEventType::AccessDenied,
        user_id: Some(user_id),
        ip: None,
        resource_id: Some(owner_id),
        meta: None,
    }
    .record(state)
    .await;

    Err(LateriteError {
        message: "You do not have permission to access this resource".to_string(),
        error: "insufficient-permissions".to_string(),
    })
}

/// Loads a user's permissions and returns an error when none of the required
/// permissions are present.
///
/// Returns `Ok(())` when the user has at least one of the required permissions.
/// Returns `LateriteError` with the `"insufficient-permissions"` error code when
/// the user lacks every required permission.
pub async fn ensure_permissions(
    user_id: Uuid,
    resource_id: &[Uuid],
    required_permissions: &[&str],
    state: &AppState,
) -> Result<(), LateriteError> {
    match has_permissions(user_id, resource_id, required_permissions, state).await? {
        true => Ok(()),
        false => {
            RiskEvent {
                event_type: RiskEventType::AccessDenied,
                user_id: Some(user_id),
                ip: None,
                resource_id: resource_id.first().copied(),
                meta: None,
            }
            .record(state)
            .await;

            Err(LateriteError {
                message: "You do not have permission to perform this action".to_string(),
                error: "insufficient-permissions".to_string(),
            })
        }
    }
}
