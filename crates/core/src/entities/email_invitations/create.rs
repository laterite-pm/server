// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use lettre::Address;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use super::shared::{expiry, generate_token, invitation_mail};
use crate::{
    actor::Actor,
    database::query::{col, Insert, Select},
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::invites::InviteMeta,
    entities::projects::project_exists,
    entities::users::ensure_permissions,
    mail::send_email,
    utils::error::LateriteError,
    AppState,
};

#[derive(Deserialize)]
pub struct CreateEmailInvitationData {
    pub email: String,
    pub association_type: Option<String>,
    pub associated_id: Option<Uuid>,
    #[serde(default)]
    pub role_ids: Vec<Uuid>,
}

#[derive(Serialize)]
pub struct CreatedEmailInvitation {
    pub email_invitation_id: Uuid,
    pub email_invitation_expires: DateTime<Utc>,
}

#[derive(FromRow)]
struct ReturningInvitation {
    email_invitation_id: Uuid,
}

pub async fn create_email_invitation(
    state: &AppState,
    data: &CreateEmailInvitationData,
    user_id: Uuid,
) -> Result<CreatedEmailInvitation, LateriteError> {
    ensure_permissions(user_id, &[], &["users:create"], state).await?;

    match (data.association_type.as_deref(), data.associated_id) {
        (None, None) => {}
        (Some("project"), Some(project_id)) => {
            ensure_permissions(
                user_id,
                &[project_id],
                &["projects:manage-collaborators"],
                state,
            )
            .await?;
            project_exists(state, &project_id).await?;
        }
        _ => {
            return Err(LateriteError {
                message: "Provide both association_type 'project' and associated_id, or neither"
                    .to_string(),
                error: "invalid-association".to_string(),
            })
        }
    }

    // Roles on an invitation are granted on accept, so this is the same permission required to assign roles directly
    if !data.role_ids.is_empty() {
        ensure_permissions(
            user_id,
            data.associated_id.as_slice(),
            &["users:grant-permissions"],
            state,
        )
        .await?;
    }

    let email = data.email.trim();
    if email.len() > 100 || email.parse::<Address>().is_err() {
        return Err(LateriteError {
            message: "Provide a valid email address of at most 100 characters".to_string(),
            error: "invalid-email".to_string(),
        });
    }

    let user_exists = Select::new("users", state)
        .column("user_id")
        .filter(col("email").eq(email.to_string()))
        .exists()
        .await?;

    if user_exists {
        return Err(LateriteError {
            message: format!("A user with email '{email}' already exists"),
            error: "user-already-exists".to_string(),
        });
    }

    // A role either matches the invitation's scope exactly or is reusable
    // across that association type (no bound ID)
    for role_id in &data.role_ids {
        let (role_type, role_scope) = Select::new("roles", state)
            .columns(["role_association_type", "role_associated_id"])
            .filter(col("role_id").eq(*role_id))
            .fetch_one::<(Option<String>, Option<Uuid>)>()
            .await
            .map_err(|e| match e.error.as_str() {
                "row-not-found" => LateriteError {
                    message: format!("Role with ID '{}' does not exist", role_id),
                    error: "role-not-found".to_string(),
                },
                _ => e,
            })?;

        let applicable = role_type == data.association_type
            && (role_scope.is_none() || role_scope == data.associated_id);

        if !applicable {
            return Err(LateriteError {
                message: format!(
                    "Role with ID '{}' does not match the invitation's association",
                    role_id
                ),
                error: "role-not-applicable".to_string(),
            });
        }
    }

    let meta = serde_json::to_value(InviteMeta {
        role_ids: data.role_ids.clone(),
    })?;

    let (token, token_hash) = generate_token();
    let expires = expiry();
    let mail = invitation_mail(state, &token).await?;

    // The row only commits once SMTP has accepted the email
    let mut tx = state.db_pool.begin().await?;

    let invitation = Insert::new("email_invitations", state)
        .set("email_invitation_email", email.to_string())
        .set("email_invitation_token_hash", token_hash)
        .set("email_invitation_invited_by", user_id)
        .set(
            "email_invitation_association_type",
            data.association_type.clone(),
        )
        .set("email_invitation_associated_id", data.associated_id)
        .set("email_invitation_expires", expires)
        .set("email_invitation_meta", meta)
        .returning("email_invitation_id")
        .fetch_one_with::<_, ReturningInvitation>(&mut *tx)
        .await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::EmailInvitation,
        log_action: "create".to_string(),
        log_entity_id: invitation.email_invitation_id,
        log_associated_id: data.associated_id,
        log_meta: Some(json!({ "email": email })),
        log_user_id: Actor::user(user_id)?,
    }
    .insert_with(&mut *tx, state)
    .await?;

    send_email(state, email, mail).await?;
    tx.commit().await?;

    Ok(CreatedEmailInvitation {
        email_invitation_id: invitation.email_invitation_id,
        email_invitation_expires: expires,
    })
}
