// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::Utc;
use serde::Deserialize;
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Select, Update},
    editor::get_editor_text,
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        files::ensure_file_permission,
    },
    storage::{add_storage_usage, get_json_size_bytes},
    utils::LateriteError,
    AppState,
};

#[derive(Deserialize)]
pub struct UpdateNoteData {
    file_name: Option<String>,
    note_content: Option<Value>,
}

#[derive(FromRow)]
struct NoteSize {
    note_size: i64,
}

#[derive(FromRow)]
struct FileAssociation {
    file_association_associated_id: Uuid,
}

pub async fn update_note(
    state: &AppState,
    file_id: Uuid,
    data: &UpdateNoteData,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    if data.file_name.is_none() && data.note_content.is_none() {
        return Err(LateriteError {
            message: "The request was made without any data to update".to_string(),
            error: "no-data-to-update".to_string(),
        });
    }

    ensure_file_permission(state, user_id, file_id, "update").await?;

    let mut tx = state.db_pool.begin().await?;

    let old = Select::new("notes", state)
        .columns(["note_size"])
        .filter(col("note_id").eq(file_id))
        .fetch_one_with::<_, NoteSize>(&mut *tx)
        .await?;

    let mut file_update = Update::new("files", state)
        .set("file_updated", Utc::now())
        .filter(col("file_id").eq(file_id));

    if let Some(file_name) = &data.file_name {
        file_update = file_update.set("file_name", file_name.clone());
    }

    file_update.execute_with(&mut *tx).await?;

    if let Some(content) = &data.note_content {
        let filesize = get_json_size_bytes(content)?;
        let preview: String = get_editor_text(content).chars().take(200).collect();

        Update::new("notes", state)
            .set("note_content", content.clone())
            .set("note_preview", preview)
            .set("note_size", filesize)
            .filter(col("note_id").eq(file_id))
            .execute_with(&mut *tx)
            .await?;

        let associations = Select::new("file_associations", state)
            .columns(["file_association_associated_id"])
            .filter(col("file_association_file_id").eq(file_id))
            .fetch_all::<FileAssociation>()
            .await?;

        for association in associations {
            add_storage_usage(
                &mut tx,
                state,
                association.file_association_associated_id,
                filesize - old.note_size,
            )
            .await?;
        }
    }

    CreateActivityLogData {
        log_entity: ActivityLogEntity::File,
        log_action: "update".to_string(),
        log_entity_id: file_id,
        log_associated_id: None,
        log_meta: None,
        log_user_id: Actor::user(user_id)?,
    }
    .insert_with(&mut *tx, state)
    .await?;

    tx.commit().await?;

    Ok(())
}
