// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::Utc;
use ring::digest::{digest, SHA256};
use serde::Deserialize;
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Insert, Select, Update},
    entities::{invites::InviteMeta, settings::apply_default_theme, users::ensure_permissions},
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
    Ok(digest(&SHA256, token.as_bytes()).as_ref().iter()
        .map(|byte| format!("{byte:02x}")).collect())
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
    for (name, value) in [
        ("First name", data.first_name.trim()),
        ("Last name", data.last_name.trim()),
    ] {
        if value.is_empty() || value.chars().count() > 50 {
            return Err(LateriteError {
                message: format!("{name} must contain between 1 and 50 characters"),
                error: "invalid-registration".to_string(),
            });
        }
    }
    if data.password.chars().count() < 12 || data.password.len() > 1024 {
        return Err(LateriteError {
            message: "Password must contain at least 12 characters and at most 1024 bytes".to_string(),
            error: "invalid-registration".to_string(),
        });
    }

    validate_email_invitation(state, &data.token).await?;
    let password = hash_password(data.password.clone()).await?;
    let mut tx = state.db_pool.begin().await?;
    let table = format!("{}_email_invitations", state.config.database.table_prefix);
    // Claiming inside the transaction serializes redemption; any later failure restores pending status.
    let invitation = sqlx::query_as::<_, PendingInvitation>(&format!(
        "UPDATE {table} SET email_invitation_status = 'accepted' \
         WHERE email_invitation_token_hash = $1 AND email_invitation_status = 'pending' \
         AND email_invitation_expires > NOW() RETURNING *"
    ))
        .bind(token_hash(&data.token)?)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| LateriteError {
            message: "This invitation is invalid or has expired".to_string(),
            error: "invalid-invitation".to_string(),
        })?;

    if data.email != invitation.email_invitation_email {
        return Err(LateriteError {
            message: "Email must match the invitation".to_string(),
            error: "invalid-registration".to_string(),
        });
    }
    ensure_permissions(invitation.email_invitation_invited_by, &[], &["users:create"], state).await?;
    match (invitation.email_invitation_association_type.as_deref(), invitation.email_invitation_associated_id) {
        (None, None) => {},
        (Some("project"), Some(project_id)) => {
            ensure_permissions(invitation.email_invitation_invited_by, &[project_id], &["projects:manage-collaborators"], state).await?;
        },
        _ => return Err(LateriteError {
            message: "This invitation has an unsupported association".to_string(),
            error: "invalid-invitation".to_string(),
        }),
    }

    let meta: InviteMeta = invitation.email_invitation_meta
        .map(serde_json::from_value).transpose()?.unwrap_or_default();
    if !meta.role_ids.is_empty() {
        ensure_permissions(invitation.email_invitation_invited_by,
            invitation.email_invitation_associated_id.as_slice(), &["users:grant-permissions"], state).await?;
    }

    let (user_id,) = Insert::new("users", state)
        .set("email", invitation.email_invitation_email)
        .set("first_name", data.first_name.trim().to_string())
        .set("last_name", data.last_name.trim().to_string())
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

    if let Some(project_id) = invitation.email_invitation_associated_id {
        Insert::new("project_associations", state)
            .set("project_association_associated_id", user_id)
            .set("project_association_project_id", project_id)
            .set("project_association_type", "user".to_string())
            .execute_with(&mut *tx).await?;
    }
    for role_id in meta.role_ids {
        let roles_table = format!("{}_roles", state.config.database.table_prefix);
        let role = sqlx::query_as::<_, (Option<String>, Option<Uuid>)>(&format!(
            "SELECT role_association_type, role_associated_id FROM {roles_table} WHERE role_id = $1 FOR SHARE"
        )).bind(role_id).fetch_optional(&mut *tx).await?;
        let Some((role_type, role_scope)) = role else { continue };
        if role_type != invitation.email_invitation_association_type
            || role_scope.is_some_and(|scope| Some(scope) != invitation.email_invitation_associated_id)
        {
            return Err(LateriteError {
                message: "An invited role no longer matches the invitation's association".to_string(),
                error: "invalid-invitation".to_string(),
            });
        }
        Insert::new("user_roles", state)
            .set("role_user_id", user_id)
            .set("role_id", role_id)
            .set("role_associated_id", invitation.email_invitation_associated_id)
            .execute_with(&mut *tx).await?;
    }
    Update::new("email_invitations", state)
        .set("email_invitation_accepted_by", user_id)
        .filter(col("email_invitation_id").eq(invitation.email_invitation_id))
        .execute_with(&mut *tx).await?;
    tx.commit().await?;
    Ok(user_id)
}
