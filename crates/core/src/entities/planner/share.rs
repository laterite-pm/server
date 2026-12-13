// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    database::query::{col, Delete, Insert, Select},
    database::query_v1::JsonRow,
    entities::users::user_exists,
    utils::error::LateriteError,
    AppState,
};

/// Lets `user_id` manage the planner of `owner_id`. Sharing again changes
/// nothing.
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

    let shared = Select::new("user_permissions", state)
        .filter(col("user_id").eq(user_id))
        .filter(col("permission").eq("planner:manage"))
        .filter(col("resource_id").eq(owner_id))
        .exists_with(&mut *tx)
        .await?;

    if !shared {
        Insert::new("user_permissions", state)
            .set("user_id", user_id)
            .set("permission", "planner:manage".to_string())
            .set("resource_id", owner_id)
            .execute_with(&mut *tx)
            .await?;
    }

    tx.commit().await?;

    Ok(())
}

/// Takes the planner of `owner_id` back from `user_id`. Only the grant itself
/// goes: access through a role is not theirs to take back.
pub async fn stop_sharing_planner(
    state: &AppState,
    owner_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    Delete::new("user_permissions", state)
        .filter(col("user_id").eq(user_id))
        .filter(col("permission").eq("planner:manage"))
        .filter(col("resource_id").eq(owner_id))
        .execute()
        .await
        .map(|_| ())
}

/// The users allowed to manage the planner of `owner_id`. Only grants on
/// `owner_id` count: a role allowing every planner is not tied to one.
pub async fn get_planner_managers(
    state: &AppState,
    owner_id: Uuid,
) -> Result<Vec<JsonRow>, LateriteError> {
    let user_ids: Vec<Uuid> = Select::new("user_permissions", state)
        .column("user_id")
        .filter(col("permission").eq("planner:manage"))
        .filter(col("resource_id").eq(owner_id))
        .fetch_all::<(Uuid,)>()
        .await?
        .into_iter()
        .map(|(user_id,)| user_id)
        .collect();

    users(state, &user_ids).await
}

/// The users whose planner `user_id` is allowed to manage. Only grants on a
/// user count: a role allowing every planner is not tied to one.
pub async fn get_managed_planners(
    state: &AppState,
    user_id: Uuid,
) -> Result<Vec<JsonRow>, LateriteError> {
    let owner_ids: Vec<Uuid> = Select::new("user_permissions", state)
        .column("resource_id")
        .filter(col("user_id").eq(user_id))
        .filter(col("permission").eq("planner:manage"))
        .filter(col("resource_id").is_not_null())
        .fetch_all::<(Uuid,)>()
        .await?
        .into_iter()
        .map(|(owner_id,)| owner_id)
        .collect();

    users(state, &owner_ids).await
}

async fn users(state: &AppState, user_ids: &[Uuid]) -> Result<Vec<JsonRow>, LateriteError> {
    if user_ids.is_empty() {
        return Ok(Vec::new());
    }

    Select::new("users", state)
        .columns(["user_id", "first_name", "last_name"])
        .filter(col("user_id").in_values(user_ids))
        .order_by(vec!["first_name".to_string(), "last_name".to_string()])
        .fetch_all::<JsonRow>()
        .await
}
