// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Insert, Join, Select, Update},
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::invites::InviteMeta,
    entities::notifications::NotificationType,
    entities::users::has_permissions,
    utils::error::LateriteError,
    AppState,
};

#[derive(FromRow, Debug, Serialize)]
pub struct PendingInvite {
    invite_association_type: String,
    invite_associated_id: Uuid,
    invite_status: String,
    invite_expires: DateTime<Utc>,
    invite_meta: Option<serde_json::Value>,
    #[serde(skip_serializing)]
    invite_invited_by: Uuid,
}

#[derive(FromRow, Debug)]
struct RoleIdRow {
    role_id: Uuid,
}

pub async fn accept_invite(
    state: &AppState,
    invite_id: &Uuid,
    user_id: &Uuid,
) -> Result<PendingInvite, LateriteError> {
    let invite = Select::new("invites", state)
        .columns([
            "invite_association_type",
            "invite_associated_id",
            "invite_status",
            "invite_expires",
            "invite_meta",
            "invite_invited_by",
        ])
        .filter(col("invite_id").eq(*invite_id))
        .filter(col("invite_user_id").eq(*user_id))
        .fetch_one::<PendingInvite>()
        .await
        .map_err(|e| {
            if e.error == "row-not-found" {
                LateriteError {
                    message: format!(
                        "Invite with ID '{}' does not exist for this user",
                        invite_id
                    ),
                    error: "invite-not-found".to_string(),
                }
            } else {
                e
            }
        })?;

    if invite.invite_status != "pending" {
        return Err(LateriteError {
            message: format!(
                "Invite with ID '{}' has already been {}",
                invite_id, invite.invite_status
            ),
            error: "invite-not-pending".to_string(),
        });
    }

    if invite.invite_expires < Utc::now() {
        return Err(LateriteError {
            message: format!("Invite with ID '{}' has expired", invite_id),
            error: "invite-expired".to_string(),
        });
    }

    if invite.invite_association_type != "project" {
        return Err(LateriteError {
            message: format!(
                "Invites of type '{}' can not be accepted",
                invite.invite_association_type
            ),
            error: "unsupported-invite-type".to_string(),
        });
    }

    let project_id = invite.invite_associated_id;

    let invite_meta = match &invite.invite_meta {
        Some(meta) => serde_json::from_value::<InviteMeta>(meta.clone())?,
        None => InviteMeta::default(),
    };

    // The sender may have lost these since the invite was sent. Not checked
    // with ensure_permissions: that records a refusal against the sender, who
    // is not the one asking
    let mut sender_allowed = has_permissions(
        invite.invite_invited_by,
        &[project_id],
        &["projects:manage-collaborators"],
        state,
    )
    .await?;

    if sender_allowed && !invite_meta.role_ids.is_empty() {
        sender_allowed = has_permissions(
            invite.invite_invited_by,
            &[project_id],
            &["users:grant-permissions"],
            state,
        )
        .await?;
    }

    if !sender_allowed {
        return Err(LateriteError {
            message: format!(
                "Invite with ID '{}' is no longer valid, its sender may no longer send it",
                invite_id
            ),
            error: "invite-revoked".to_string(),
        });
    }

    // Roles deleted since the invite was sent are skipped
    let roles = if invite_meta.role_ids.is_empty() {
        Vec::new()
    } else {
        Select::new("roles", state)
            .columns(["role_id"])
            .filter(col("role_id").in_values(&invite_meta.role_ids))
            .limit(invite_meta.role_ids.len() as u32)
            .fetch_all::<RoleIdRow>()
            .await?
    };

    // Roles the user already holds in this project would violate the unique
    // index on user_roles, so they are skipped
    let existing_roles = Select::new("user_roles", state)
        .columns(["role_id"])
        .filter(col("role_user_id").eq(*user_id))
        .filter(col("role_associated_id").eq(project_id))
        .fetch_all::<RoleIdRow>()
        .await?;

    let mut tx = state.db_pool.begin().await?;

    Update::new("invites", state)
        .set("invite_status", "accepted".to_string())
        .set_raw("invite_responded", "NOW()")
        .filter(col("invite_id").eq(*invite_id))
        .execute_with(&mut *tx)
        .await?;

    Insert::new("project_associations", state)
        .set("project_association_associated_id", *user_id)
        .set("project_association_project_id", project_id)
        .set("project_association_type", Some(String::from("user")))
        .execute_with(&mut *tx)
        .await?;

    for role in &roles {
        if existing_roles
            .iter()
            .any(|existing| existing.role_id == role.role_id)
        {
            continue;
        }

        Insert::new("user_roles", state)
            .set("role_user_id", *user_id)
            .set("role_id", role.role_id)
            .set("role_associated_id", project_id)
            .execute_with(&mut *tx)
            .await?;
    }

    Update::new("notification_deliveries", state)
        .join(Join::inner(
            "notifications",
            "delivery_notification_id",
            "notification_id",
        ))
        .filter(col("delivery_user_id").eq(*user_id))
        .filter(col("delivery_read_at").is_null())
        .filter(
            col("notification_association_type")
                .table("notifications")
                .eq(NotificationType::ProjectInvite.as_str()),
        )
        .filter(
            col("notification_associated_id")
                .table("notifications")
                .eq(*invite_id),
        )
        .set_raw("delivery_read_at", "NOW()")
        .execute_with(&mut *tx)
        .await?;

    tx.commit().await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Project,
        log_action: "accept-invite".to_string(),
        log_entity_id: project_id,
        log_associated_id: None,
        log_meta: None,
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(invite)
}
