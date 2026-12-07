// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::json;
use sqlx::FromRow;
use uuid::Uuid;

use super::{
    create::CreatedEmailInvitation,
    shared::{expiry, generate_token, invitation_mail},
};
use crate::{
    actor::Actor,
    database::query::{col, Select},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        users::ensure_permissions,
    },
    mail::send_email,
    utils::error::LateriteError,
    AppState,
};

#[derive(FromRow)]
struct ManagedInvitation {
    email_invitation_email: String,
    email_invitation_association_type: Option<String>,
    email_invitation_associated_id: Option<Uuid>,
}

/// Requires the permissions that were needed to create the invitation.
async fn authorize_pending_invitation(
    state: &AppState,
    invitation_id: Uuid,
    user_id: Uuid,
) -> Result<ManagedInvitation, LateriteError> {
    ensure_permissions(user_id, &[], &["users:create"], state).await?;

    let invitation = Select::new("email_invitations", state)
        .columns([
            "email_invitation_email",
            "email_invitation_association_type",
            "email_invitation_associated_id",
        ])
        .filter(col("email_invitation_id").eq(invitation_id))
        .filter(col("email_invitation_status").eq("pending"))
        .fetch_one::<ManagedInvitation>()
        .await
        .map_err(|e| match e.error.as_str() {
            "row-not-found" => LateriteError {
                message: format!("Pending invitation with ID '{invitation_id}' does not exist"),
                error: "invitation-not-found".to_string(),
            },
            _ => e,
        })?;

    if let (Some("project"), Some(project_id)) = (
        invitation.email_invitation_association_type.as_deref(),
        invitation.email_invitation_associated_id,
    ) {
        ensure_permissions(
            user_id,
            &[project_id],
            &["projects:manage-collaborators"],
            state,
        )
        .await?;
    }

    Ok(invitation)
}

/// Replaces the invitation's token and resets its expiry. The previous link stops working.
pub async fn resend_email_invitation(
    state: &AppState,
    invitation_id: Uuid,
    user_id: Uuid,
) -> Result<CreatedEmailInvitation, LateriteError> {
    let invitation = authorize_pending_invitation(state, invitation_id, user_id).await?;

    let (token, token_hash) = generate_token();
    let expires = expiry();
    let mail = invitation_mail(state, &token).await?;

    // The row only commits once SMTP has accepted the email
    let mut tx = state.db_pool.begin().await?;

    let table = format!("{}_email_invitations", state.config.database.table_prefix);
    let updated = sqlx::query(&format!(
        "UPDATE {table} SET email_invitation_token_hash = $1, email_invitation_expires = $2 \
         WHERE email_invitation_id = $3 AND email_invitation_status = 'pending'"
    ))
    .bind(token_hash)
    .bind(expires)
    .bind(invitation_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    if updated == 0 {
        return Err(LateriteError {
            message: format!("Pending invitation with ID '{invitation_id}' does not exist"),
            error: "invitation-not-found".to_string(),
        });
    }

    CreateActivityLogData {
        log_entity: ActivityLogEntity::EmailInvitation,
        log_action: "resend".to_string(),
        log_entity_id: invitation_id,
        log_associated_id: invitation.email_invitation_associated_id,
        log_meta: Some(json!({ "email": invitation.email_invitation_email })),
        log_user_id: Actor::user(user_id)?,
    }
    .insert_with(&mut *tx, state)
    .await?;

    send_email(state, invitation.email_invitation_email.as_str(), mail).await?;
    tx.commit().await?;

    Ok(CreatedEmailInvitation {
        email_invitation_id: invitation_id,
        email_invitation_expires: expires,
    })
}

/// Deletes the invitation row. The activity log keeps the invited email.
pub async fn cancel_email_invitation(
    state: &AppState,
    invitation_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    let invitation = authorize_pending_invitation(state, invitation_id, user_id).await?;

    let mut tx = state.db_pool.begin().await?;

    let table = format!("{}_email_invitations", state.config.database.table_prefix);
    let deleted = sqlx::query(&format!(
        "DELETE FROM {table} \
         WHERE email_invitation_id = $1 AND email_invitation_status = 'pending'"
    ))
    .bind(invitation_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    if deleted == 0 {
        return Err(LateriteError {
            message: format!("Pending invitation with ID '{invitation_id}' does not exist"),
            error: "invitation-not-found".to_string(),
        });
    }

    CreateActivityLogData {
        log_entity: ActivityLogEntity::EmailInvitation,
        log_action: "cancel".to_string(),
        log_entity_id: invitation_id,
        log_associated_id: invitation.email_invitation_associated_id,
        log_meta: Some(json!({ "email": invitation.email_invitation_email })),
        log_user_id: Actor::user(user_id)?,
    }
    .insert_with(&mut *tx, state)
    .await?;

    tx.commit().await?;

    Ok(())
}
