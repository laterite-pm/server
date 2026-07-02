// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;
use uuid::Uuid;

mod accept;
mod create;

pub use accept::accept_invite;
pub use create::{create_invites, CreateInviteData};

/// Stored in the `invite_meta` JSONB column. Fields default so older rows
/// and future additions deserialize without migration.
#[derive(Serialize, Deserialize, Default, Debug, Clone)]
pub struct InviteMeta {
    #[serde(default)]
    pub role_ids: Vec<Uuid>,
}

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct Invite {
    pub invite_id: Option<i32>,
    pub invite_association_type: Option<String>,
    pub invite_associated_id: Option<Uuid>,
    pub invite_user_id: Option<Uuid>,
    pub invite_invited_by: Option<Uuid>,
    pub invite_meta: Option<serde_json::Value>,
    pub invite_token: Option<Uuid>,
    pub invite_status: Option<String>,
    pub invite_created: Option<DateTime<Utc>>,
    pub invite_responded: Option<DateTime<Utc>>,
    pub invite_expires: Option<DateTime<Utc>>,
}
