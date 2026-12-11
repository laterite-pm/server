// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::Utc;
use ring::digest::{digest, SHA256};
use serde::Deserialize;
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Insert, Select, Update},
    entities::{invites::InviteMeta, settings::apply_default_theme, users::has_permissions},
    utils::{error::LateriteError, hash::hash_password},
    AppState,
};

#[derive(Deserialize)]
pub struct ValidateEmailInvitationData {
    pub token: String,
}

#[derive(Deserialize)]
pub struct AcceptEmailInvitationData {
    pub token: String,
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub password: String,
}

#[derive(FromRow)]
struct PendingInvitation {
    email_invitation_id: Uuid,
    email_invitation_email: String,
    email_invitation_invited_by: Uuid,
    email_invitation_association_type: Option<String>,
    email_invitation_associated_id: Option<Uuid>,
    email_invitation_meta: Option<serde_json::Value>,
}

fn token_hash(token: &str) -> Result<String, LateriteError> {
    if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(LateriteError {
            message: "This invitation is invalid or has expired".to_string(),
            error: "invalid-invitation".to_string(),
        });
    }

    Ok(digest(&SHA256, token.as_bytes())
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub async fn validate_email_invitation(
    state: &AppState,
    token: &str,
) -> Result<String, LateriteError> {
    let email = Select::new("email_invitations", state)
        .columns(["email_invitation_email"])
        .filter(col("email_invitation_token_hash").eq(token_hash(token)?))
        .filter(col("email_invitation_status").eq("pending"))
        .filter(col("email_invitation_expires").gt(Utc::now()))
        .fetch_one::<(String,)>()
        .await
        .map_err(|e| match e.error.as_str() {
            "row-not-found" => LateriteError {
                message: "This invitation is invalid or has expired".to_string(),
                error: "invalid-invitation".to_string(),
            },
            _ => e,
        })?;

    Ok(email.0)
}

pub async fn accept_email_invitation(
    state: &AppState,
    data: &AcceptEmailInvitationData,
) -> Result<Uuid, LateriteError> {
    let first_name = data.first_name.trim();
    let last_name = data.last_name.trim();

    for (name, value) in [("First name", first_name), ("Last name", last_name)] {
        if value.is_empty() || value.chars().count() > 50 {
            return Err(LateriteError {
                message: format!("{name} must contain between 1 and 50 characters"),
                error: "invalid-registration".to_string(),
            });
        }
    }

    if data.password.chars().count() < 12 || data.password.len() > 1024 {
        return Err(LateriteError {
            message: "Password must contain at least 12 characters and at most 1024 bytes"
                .to_string(),
            error: "invalid-registration".to_string(),
        });
    }

    // Checked before hashing so a bad token doesn't cost a password hash
    validate_email_invitation(state, &data.token).await?;
    let password = hash_password(data.password.clone()).await?;

    let mut tx = state.db_pool.begin().await?;

    // The row lock makes a second accept of the same token wait for this one,
    // and it then finds the invitation no longer pending
    let invitation = Select::new("email_invitations", state)
        .columns([
            "email_invitation_id",
            "email_invitation_email",
            "email_invitation_invited_by",
            "email_invitation_association_type",
            "email_invitation_associated_id",
            "email_invitation_meta",
        ])
        .filter(col("email_invitation_token_hash").eq(token_hash(&data.token)?))
        .filter(col("email_invitation_status").eq("pending"))
        .filter(col("email_invitation_expires").gt(Utc::now()))
        .for_update()
        .fetch_one_with::<_, PendingInvitation>(&mut *tx)
        .await
        .map_err(|e| match e.error.as_str() {
            "row-not-found" => LateriteError {
                message: "This invitation is invalid or has expired".to_string(),
                error: "invalid-invitation".to_string(),
            },
            _ => e,
        })?;

    if data.email != invitation.email_invitation_email {
        return Err(LateriteError {
            message: "Email must match the invitation".to_string(),
            error: "invalid-registration".to_string(),
        });
    }

    let associated_id = invitation.email_invitation_associated_id;
    let association_type = invitation.email_invitation_association_type;

    if association_type.as_deref() != associated_id.map(|_| "project") {
        return Err(LateriteError {
            message: "This invitation has an unsupported association".to_string(),
            error: "invalid-invitation".to_string(),
        });
    }

    let role_ids = match invitation.email_invitation_meta {
        Some(meta) => serde_json::from_value::<InviteMeta>(meta)?.role_ids,
        None => Vec::new(),
    };

    // What the sender needed to send the invitation, and may have lost since
    let mut sender_permissions = vec![("users:create", None)];
    if associated_id.is_some() {
        sender_permissions.push(("projects:manage-collaborators", associated_id));
    }
    if !role_ids.is_empty() {
        sender_permissions.push(("users:grant-permissions", associated_id));
    }

    for (permission, resource_id) in sender_permissions {
        // Use has_permissions instead of ensure_permissions to prevent recording risk events
        let allowed = has_permissions(
            invitation.email_invitation_invited_by,
            resource_id.as_slice(),
            &[permission],
            state,
        )
        .await?;

        if !allowed {
            return Err(LateriteError {
                message: "This invitation is invalid or has expired".to_string(),
                error: "invalid-invitation".to_string(),
            });
        }
    }

    let (user_id,) = Insert::new("users", state)
        .set("email", invitation.email_invitation_email)
        .set("first_name", first_name.to_string())
        .set("last_name", last_name.to_string())
        .set("password", password)
        .set("email_verified", Utc::now())
        .set("user_status", "active".to_string())
        .entity_column("user_id")
        .returning("user_id")
        .fetch_one_with::<_, (Uuid,)>(&mut *tx)
        .await
        .map_err(|e| match e.error.as_str() {
            "duplicate-association" => LateriteError {
                message: "This email address is already in use".to_string(),
                error: "registration-conflict".to_string(),
            },
            _ => e,
        })?;

    apply_default_theme(&mut *tx, state, user_id).await?;

    if let Some(project_id) = associated_id {
        Insert::new("project_associations", state)
            .set("project_association_associated_id", user_id)
            .set("project_association_project_id", project_id)
            .set("project_association_type", "user".to_string())
            .execute_with(&mut *tx)
            .await?;
    }

    // Roles deleted since the invitation was sent are skipped. The lock
    // keeps the others from being deleted before they are granted
    let roles = if role_ids.is_empty() {
        Vec::new()
    } else {
        Select::new("roles", state)
            .column("role_id")
            .filter(col("role_id").in_values(&role_ids))
            .limit(role_ids.len() as u32)
            .for_update()
            .fetch_all_with::<_, (Uuid,)>(&mut *tx)
            .await?
    };

    for (role_id,) in roles {
        Insert::new("user_roles", state)
            .set("role_user_id", user_id)
            .set("role_id", role_id)
            .set("role_associated_id", associated_id)
            .execute_with(&mut *tx)
            .await?;
    }

    Update::new("email_invitations", state)
        .set("email_invitation_status", "accepted".to_string())
        .set("email_invitation_accepted_by", user_id)
        .filter(col("email_invitation_id").eq(invitation.email_invitation_id))
        .execute_with(&mut *tx)
        .await?;

    tx.commit().await?;

    Ok(user_id)
}
