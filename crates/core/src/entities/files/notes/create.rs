// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::Insert,
    editor::get_editor_text,
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        files::{file_permission_resource_ids, NoteAssociationType},
        users::ensure_permissions,
    },
    storage::{add_storage_usage, get_json_size_bytes},
    utils::LateriteError,
    AppState,
};

#[derive(Deserialize, Serialize)]
pub struct CreateNoteData {
    file_name: String,
    associated_id: Uuid,
    association_type: NoteAssociationType,

    #[serde(skip_serializing_if = "Option::is_none")]
    note_content: Option<Value>,
}

#[derive(FromRow, Debug)]
struct ReturningFile {
    file_id: Uuid,
}

pub async fn create_note(
    state: &AppState,
    data: &CreateNoteData,
    user_id: Uuid,
) -> Result<Uuid, LateriteError> {
    let resource_ids =
        file_permission_resource_ids(state, &data.association_type, data.associated_id).await?;

    ensure_permissions(user_id, &resource_ids, &["files:create"], state).await?;

    let mut tx = state.db_pool.begin().await?;

    let filesize = match &data.note_content {
        Some(v) => get_json_size_bytes(v)?,
        None => 0,
    };

    let preview = match &data.note_content {
        Some(content) => get_editor_text(content).chars().take(200).collect(),
        None => String::new(),
    };

    let file = Insert::new("files", state)
        .entity_column("file_id")
        .set("file_name", data.file_name.clone())
        .set("file_type", "note")
        .set("file_user_id", user_id)
        .returning("file_id")
        .fetch_one_with::<_, ReturningFile>(&mut *tx)
        .await?;

    Insert::new("file_associations", state)
        .set("file_association_file_id", file.file_id)
        .set("file_association_associated_id", data.associated_id)
        .set("file_association_type", data.association_type.as_str())
        .execute_with(&mut *tx)
        .await?;

    Insert::new("notes", state)
        .set("note_id", file.file_id)
        .set("note_content", data.note_content.clone())
        .set("note_preview", preview)
        .set("note_size", filesize)
        .execute_with(&mut *tx)
        .await?;

    add_storage_usage(&mut tx, state, data.associated_id, filesize).await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::File,
        log_action: "create".to_string(),
        log_entity_id: file.file_id,
        log_associated_id: Some(data.associated_id),
        log_meta: None,
        log_user_id: Actor::user(user_id)?,
    }
    .insert_with(&mut *tx, state)
    .await?;

    tx.commit().await?;

    Ok(file.file_id)
}
