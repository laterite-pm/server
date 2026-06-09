// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::Utc;
use uuid::Uuid;

use crate::{
    database::query::{col, Select, Update},
    utils::error::LateriteError,
    AppState,
};

pub enum TrashCommentOptions {
    Trash,
    Restore,
}

pub async fn trash_comment(
    state: &AppState,
    comment_id: &Uuid,
    user_id: &Uuid,
    options: TrashCommentOptions,
) -> Result<(), LateriteError> {
    let exists = Select::new("comments", state)
        .filter(col("comment_id").eq(*comment_id))
        .filter(col("comment_user_id").eq(*user_id))
        .exists()
        .await?;

    if !exists {
        return Err(LateriteError {
            message: format!("Comment with ID '{}' does not exist", comment_id),
            error: "comment-not-found".to_string(),
            ..Default::default()
        });
    }

    let mut update = Update::new("comments", state)
        .filter(col("comment_id").eq(*comment_id))
        .filter(col("comment_user_id").eq(*user_id));

    match options {
        TrashCommentOptions::Trash => update = update.set("comment_trashed", Utc::now()),
        TrashCommentOptions::Restore => {
            update = update.set_null::<chrono::DateTime<chrono::Utc>>("comment_trashed")
        }
    }

    update.execute().await?;

    Ok(())
}
