// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

mod create;
mod delete;
mod update;

pub use create::{create_comment, CreateCommentData};
pub use delete::{trash_comment, TrashCommentOptions};
pub use update::{update_comment, UpdateCommentData};

#[derive(Serialize, Deserialize, Clone, sqlx::Type, Debug)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "varchar", rename_all = "lowercase")]
pub enum CommentAssociationType {
    Task,
}

impl CommentAssociationType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Task => "task",
        }
    }
}

#[optional_fields]
#[derive(Serialize, Deserialize, Clone, FromRow, Debug)]
pub struct Comment {
    pub comment_id: Option<Uuid>,
    pub comment_associated_id: Option<Uuid>,
    pub comment_association_type: CommentAssociationType,
    pub comment_parent_id: Option<Uuid>,
    pub comment_user_id: Option<Uuid>,
    pub comment_body: Option<Value>,
    pub comment_created: Option<DateTime<Utc>>,
    pub comment_edited: Option<DateTime<Utc>>,
    pub comment_trashed: Option<DateTime<Utc>>,
}
