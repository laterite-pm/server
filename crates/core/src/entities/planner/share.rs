// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    database::query::{col, Delete, Insert, Join, Select},
    database::query_v1::JsonRow,
    entities::users::user_exists,
    utils::error::LateriteError,
    AppState,
};

/// What sharing a planner grants on it.
const SHARED_PERMISSIONS: [&str; 4] = ["planner:read", "planner:create", "planner:update", "planner:delete"];

/// Lets `user_id` do everything on the planner of `owner_id`. Sharing again
/// changes nothing.
pub async fn share_planner(
    state: &AppState,
    owner_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    user_exists(state, &user_id).await?;

    let mut tx = state.db_pool.begin().await?;

    // Lock the owner row so concurrent shares cannot insert duplicate grants
    // (`user_permissions` has no unique constraint).
    Select::new("users", state)
        .column("user_id")
        .filter(col("user_id").eq(owner_id))
        .for_update()
        .fetch_one_with::<_, (Uuid,)>(&mut *tx)
        .await?;

    for permission in SHARED_PERMISSIONS {
        let granted = Select::new("user_permissions", state)
            .filter(col("user_id").eq(user_id))
            .filter(col("permission").eq(permission))
            .filter(col("resource_id").eq(owner_id))
            .exists_with(&mut *tx)
            .await?;

        if !granted {
            Insert::new("user_permissions", state)
                .set("user_id", user_id)
                .set("permission", permission.to_string())
                .set("resource_id", owner_id)
                .execute_with(&mut *tx)
                .await?;
        }
    }

    tx.commit().await?;

    Ok(())
}

/// Takes the planner of `owner_id` back from `user_id`. Only the grants of the
/// sharing itself go: access through a role is not theirs to take back.
pub async fn stop_sharing_planner(
    state: &AppState,
    owner_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    Delete::new("user_permissions", state)
        .filter(col("user_id").eq(user_id))
        .filter(col("permission").in_values(&SHARED_PERMISSIONS))
        .filter(col("resource_id").eq(owner_id))
        .execute()
        .await
        .map(|_| ())
}

/// The users whose planner is shared with `user_id`. A planner is shared
/// while any of its permissions is held through a grant; `permission` keeps
/// only the planners where `planner:<permission>` is. Only grants on a user
/// count: a role allowing every planner is not tied to one.
pub async fn get_managed_planners(
    state: &AppState,
    user_id: Uuid,
    permission: Option<&str>,
) -> Result<Vec<JsonRow>, LateriteError> {
    let mut grants = Select::new("users", state)
        .columns(["user_id", "first_name", "last_name"])
        .destinct(true)
        .join(Some(Join::inner(
            "user_permissions",
            "user_id",
            "resource_id",
        )))
        .filter(col("user_id").table("user_permissions").eq(user_id))
        .order_by(vec!["first_name".to_string(), "last_name".to_string()])
        .limit(100_000);

    if let Some(permission) = permission {
        grants = grants.filter(
            col("permission")
                .table("user_permissions")
                .eq(format!("planner:{permission}")),
        );
    } else {
        grants = grants.filter(
            col("permission")
                .table("user_permissions")
                .in_values(&SHARED_PERMISSIONS),
        );
    }

    grants.fetch_all::<JsonRow>().await
}
