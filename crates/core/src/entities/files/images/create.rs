// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::json;
use sqlx::prelude::FromRow;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::Insert,
    entities::activity::{ActivityLogEntity, CreateActivityLogData},
    queue::{enqueue_with, EnqueueOptions, Job},
    storage::add_storage_usage,
    utils::LateriteError,
    AppState,
};

use super::super::process::{ORIGINAL_VARIANT_LABEL, PROCESSING_TEMP_VARIANT_LABEL};

#[derive(Debug, Clone)]
pub struct CreateUploadedImageData {
    pub file_name: String,
    pub original_hash: String,
    pub original_mime_type: String,
    pub original_size: i64,
    pub original_width: i32,
    pub original_height: i32,
    /// Only `None` for the `organisation` and `avatar` association types, which have no owning resource.
    pub associated_id: Option<Uuid>,
    pub association_type: String,
    pub parent_id: Option<Uuid>,
}

#[derive(FromRow, Debug)]
struct ReturningFile {
    file_id: Uuid,
}

#[allow(clippy::too_many_arguments)]
pub(in crate::entities::files) async fn insert_media_variant(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    media_id: Uuid,
    label: &str,
    hash: &str,
    mime_type: &str,
    width: i32,
    height: i32,
    size: i64,
    quality: Option<i32>,
) -> Result<(), LateriteError> {
    let mut insert = Insert::new("media_variants", state)
        .set("variant_media_id", media_id)
        .set("variant_label", label.to_string())
        .set("variant_hash", hash.to_string())
        .set("variant_mime_type", mime_type.to_string())
        .set("variant_width", width)
        .set("variant_height", height)
        .set("variant_size", size);

    insert = match quality {
        Some(q) => insert.set("variant_quality", q),
        None => insert.set_null::<i32>("variant_quality"),
    };

    insert.execute_with(&mut **tx).await
}

/// Persists the upload metadata and enqueues a `ProcessImage` job; the
/// resize/blurhash work runs asynchronously on the queue worker. The source
/// variant is labelled [`ORIGINAL_VARIANT_LABEL`] when the original is kept
/// long-term, otherwise [`PROCESSING_TEMP_VARIANT_LABEL`] so the worker knows
/// to delete it after processing.
pub async fn create_uploaded_image(
    state: &AppState,
    data: &CreateUploadedImageData,
    user_id: Uuid,
) -> Result<Uuid, LateriteError> {
    if data.associated_id.is_none()
        && !matches!(data.association_type.as_str(), "organisation" | "avatar")
    {
        return Err(LateriteError {
            message: format!(
                "An associated id is required for association type '{}'",
                data.association_type
            ),
            error: "missing-associated-id".to_string(),
        });
    }

    let source_label = if state.config.storage.store_original_images {
        ORIGINAL_VARIANT_LABEL
    } else {
        PROCESSING_TEMP_VARIANT_LABEL
    };

    let mut tx = state.db_pool.begin().await?;

    let file = Insert::new("files", state)
        .entity_column("file_id")
        .set("file_name", data.file_name.clone())
        .set("file_type", "media")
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

    Insert::new("media", state)
        .set("media_file_id", file.file_id)
        .set("media_type", "image")
        .set("media_size", data.original_size)
        .execute_with(&mut *tx)
        .await?;

    insert_media_variant(
        &mut tx,
        state,
        file.file_id,
        source_label,
        &data.original_hash,
        &data.original_mime_type,
        data.original_width,
        data.original_height,
        data.original_size,
        None,
    )
    .await?;

    if let Some(associated_id) = data.associated_id {
        add_storage_usage(&mut tx, state, associated_id, data.original_size).await?;
    }

    CreateActivityLogData {
        log_entity: ActivityLogEntity::File,
        log_action: "create".to_string(),
        log_entity_id: file.file_id,
        log_associated_id: data.associated_id,
        log_meta: Some(json!({
            "file_type": "upload"
        })),
        log_user_id: Actor::user(user_id)?,
    }
    .insert_with(&mut *tx, state)
    .await?;

    enqueue_with(
        state,
        &mut *tx,
        Job::ProcessImage {
            file_id: file.file_id,
            associated_id: data.associated_id,
        },
        EnqueueOptions::default(),
    )
    .await?;

    tx.commit().await?;

    Ok(file.file_id)
}
