// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::json;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::Insert,
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    storage::add_storage_usage,
    utils::LateriteError,
    AppState,
};

#[derive(Debug, Clone)]
pub struct CreateUploadedFileData {
    pub file_name: String,
    pub hash: String,
    pub mime_type: String,
    pub size: i64,
    pub associated_id: Uuid,
    pub association_type: String,
    pub parent_id: Option<Uuid>,
}

#[derive(FromRow, Debug)]
struct ReturningFile {
    file_id: Uuid,
}

pub async fn create_uploaded_file(
    state: &AppState,
    data: &CreateUploadedFileData,
    user_id: Uuid,
) -> Result<Uuid, LateriteError> {
    let mut tx = state.db_pool.begin().await?;

    let file = Insert::new("files", state)
        .entity_column("file_id")
        .set("file_name", data.file_name.clone())
        .set("file_type", "upload")
        .set("file_user_id", user_id)
        .returning("file_id")
        .fetch_one_with::<_, ReturningFile>(&mut *tx)
        .await?;

    Insert::new("file_associations", state)
        .set("file_association_file_id", file.file_id)
        .set("file_association_associated_id", data.associated_id)
        .set("file_association_type", data.association_type.clone())
        .set("file_association_parent_id", data.parent_id)
        .execute_with(&mut *tx)
        .await?;

    Insert::new("file_uploads", state)
        .set("upload_file_id", file.file_id)
        .set("upload_hash", data.hash.clone())
        .set("upload_mime_type", data.mime_type.clone())
        .set("upload_size", data.size)
        .execute_with(&mut *tx)
        .await?;

    add_storage_usage(&mut tx, state, data.associated_id, data.size).await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::File,
        log_action: "create".to_string(),
        log_entity_id: file.file_id,
        log_associated_id: Some(data.associated_id),
        log_meta: Some(json!({
            "file_type": "upload"
        })),
        log_user_id: Actor::user(user_id)?,
    }
    .insert_with(&mut *tx, state)
    .await?;

    tx.commit().await?;

    Ok(file.file_id)
}
