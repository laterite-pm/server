// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{Duration, Utc};
use serde::Deserialize;
use serde_json::json;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::Insert,
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    entities::invites::InviteMeta,
    entities::notifications::{Notification, NotificationType},
    entities::users::{ensure_permissions, user_exists},
    utils::error::LateriteError,
    AppState,
};

const INVITE_EXPIRY_DAYS: i64 = 7;

#[derive(FromRow, Debug)]
struct ReturningInvite {
    invite_id: Uuid,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreateInviteData {
    pub invite_association_type: String,
    pub invite_associated_id: Uuid,
    pub invite_user_ids: Vec<Uuid>,
    #[serde(default)]
    pub invite_role_ids: Vec<Uuid>,
}

pub async fn create_invites(
    state: &AppState,
    data: &CreateInviteData,
    user_id: Uuid,
) -> Result<Vec<Uuid>, LateriteError> {
    let permissions: &[&str] = match data.invite_association_type.as_str() {
        "project" => &["projects:manage-collaborators"],
        _ => &[],
    };

    ensure_permissions(user_id, &[data.invite_associated_id], permissions, state).await?;

    // Roles on an invite are granted on accept, so this is the same permission
    // required to assign roles directly
    if !data.invite_role_ids.is_empty() {
        ensure_permissions(
            user_id,
            &[data.invite_associated_id],
            &["users:grant-permissions"],
            state,
        )
        .await?;
    }

    if data.invite_user_ids.is_empty() {
        return Ok(Vec::new());
    }

    for invite_user_id in &data.invite_user_ids {
        user_exists(state, invite_user_id).await?;
    }

    let expires = Utc::now() + Duration::days(INVITE_EXPIRY_DAYS);
    let invite_meta = serde_json::to_value(InviteMeta {
        role_ids: data.invite_role_ids.clone(),
    })?;

    let mut tx = state.db_pool.begin().await?;

    let mut invite_ids = Vec::with_capacity(data.invite_user_ids.len());

    for invite_user_id in &data.invite_user_ids {
        let invite = Insert::new("invites", state)
            .set(
                "invite_association_type",
                data.invite_association_type.clone(),
            )
            .set("invite_associated_id", data.invite_associated_id)
            .set("invite_user_id", *invite_user_id)
            .set("invite_invited_by", user_id)
            .set("invite_meta", invite_meta.clone())
            .set("invite_expires", expires)
            .returning("invite_id")
            .fetch_one_with::<_, ReturningInvite>(&mut *tx)
            .await?;

        invite_ids.push(invite.invite_id);
    }

    tx.commit().await?;

    // A single log entry covers the whole batch. It is written against the
    // invited entity; skip association types that don't map to a log entity
    let log_entity =
        serde_json::from_value::<ActivityLogEntity>(json!(data.invite_association_type));

    if let Ok(log_entity) = log_entity {
        CreateActivityLogData {
            log_entity,
            log_action: "invite-users".to_string(),
            log_entity_id: data.invite_associated_id,
            log_associated_id: None,
            log_meta: Some(json!({
                "invite_ids": invite_ids,
                "invite_user_ids": data.invite_user_ids,
                "invite_role_ids": data.invite_role_ids,
            })),
            log_user_id: Actor::user(user_id)?,
        }
        .insert(state)
        .await?;
    }

    if data.invite_association_type == "project" {
        let recipients = data
            .invite_user_ids
            .iter()
            .zip(&invite_ids)
            .filter(|(invite_user_id, _)| **invite_user_id != user_id);

        for (invite_user_id, invite_id) in recipients {
            Notification::new(NotificationType::ProjectInvite, Actor::user(user_id)?)
                .recipients([*invite_user_id])
                .association(*invite_id)
                .project(data.invite_associated_id)
                .create(state)
                .await?;
        }
    }

    Ok(invite_ids)
}
