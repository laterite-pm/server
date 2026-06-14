// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    utils::error::LateriteError,
    AppState,
    {
        database::query::{col, Select, Update},
        storage::{add_storage_usage, process_image},
    },
};

use super::images::insert_media_variant;

/// Label for the kept original upload.
pub const ORIGINAL_VARIANT_LABEL: &str = "original";

/// Label for an original upload that the worker should delete after processing.
pub const PROCESSING_TEMP_VARIANT_LABEL: &str = "processing-temp";

#[derive(FromRow, Debug, Clone)]
struct SourceVariantRow {
    variant_id: Uuid,
    variant_label: String,
    variant_hash: String,
    variant_size: i64,
}

#[derive(FromRow, Debug)]
struct MediaStateRow {
    media_blurhash: Option<String>,
}

/// Idempotent: a populated `media_blurhash` is treated as "already done".
pub async fn process_uploaded_image_job(
    state: &AppState,
    file_id: Uuid,
    associated_id: Option<Uuid>,
) -> Result<(), LateriteError> {
    if media_already_processed(state, file_id).await? {
        return Ok(());
    }

    let source = fetch_source_variant(state, file_id).await?;
    let is_temp_source = source.variant_label == PROCESSING_TEMP_VARIANT_LABEL;

    let bytes = state
        .storage
        .read(&source.variant_hash)
        .await
        .map_err(|e| LateriteError {
            message: format!("Failed to read uploaded image: {e}"),
            error: "image-read-error".to_string(),
        })?;

    let processed = process_image(&bytes)?;

    let mut stored_variants = Vec::with_capacity(processed.variants.len());
    for variant in &processed.variants {
        let blob = state.storage.write_bytes(&variant.bytes).await?;
        stored_variants.push(StoredVariant {
            label: variant.label,
            hash: blob.hash,
            mime_type: variant.mime_type.clone(),
            width: variant.width,
            height: variant.height,
            size: blob.size as i64,
            quality: variant.quality,
        });
    }

    let variants_total: i64 = stored_variants.iter().map(|v| v.size).sum();
    let largest_variant: i64 = stored_variants.iter().map(|v| v.size).max().unwrap_or(0);
    // A kept original counts toward media_size; the temp is about to be deleted.
    let media_size = if is_temp_source {
        largest_variant
    } else {
        largest_variant.max(source.variant_size)
    };

    let mut tx = state.db_pool.begin().await?;

    for variant in &stored_variants {
        insert_media_variant(
            &mut tx,
            state,
            file_id,
            variant.label,
            &variant.hash,
            &variant.mime_type,
            variant.width,
            variant.height,
            variant.size,
            Some(variant.quality),
        )
        .await?;
    }

    Update::new("media", state)
        .set("media_blurhash", processed.blurhash)
        .set("media_size", media_size)
        .filter(col("media_file_id").eq(file_id))
        .execute_with(&mut *tx)
        .await?;

    if is_temp_source {
        let prefix = &state.config.database.table_prefix;
        let delete_sql = format!("DELETE FROM {prefix}_media_variants WHERE variant_id = $1");
        sqlx::query(&delete_sql)
            .bind(source.variant_id)
            .execute(&mut *tx)
            .await?;
    }

    // Subtract the temp's size when dropping it — the upload counted it.
    let storage_delta = if is_temp_source {
        variants_total - source.variant_size
    } else {
        variants_total
    };
    if let Some(associated_id) = associated_id {
        if storage_delta != 0 {
            add_storage_usage(&mut tx, state, associated_id, storage_delta).await?;
        }
    }

    tx.commit().await?;

    if is_temp_source {
        // Best-effort: DB is already consistent, a leaked blob just wastes disk.
        if let Err(e) = state.storage.delete(&source.variant_hash).await {
            log::warn!(
                "Failed to remove processing-temp blob {}: {}",
                source.variant_hash,
                e
            );
        }
    }

    Ok(())
}

struct StoredVariant {
    label: &'static str,
    hash: String,
    mime_type: String,
    width: i32,
    height: i32,
    size: i64,
    quality: i32,
}

async fn media_already_processed(state: &AppState, file_id: Uuid) -> Result<bool, LateriteError> {
    let row = Select::new("media", state)
        .columns(["media_blurhash"])
        .filter(col("media_file_id").eq(file_id))
        .limit(1u32)
        .fetch_one::<MediaStateRow>()
        .await?;

    Ok(row.media_blurhash.is_some())
}

async fn fetch_source_variant(
    state: &AppState,
    file_id: Uuid,
) -> Result<SourceVariantRow, LateriteError> {
    let variants = Select::new("media_variants", state)
        .columns([
            "variant_id",
            "variant_label",
            "variant_hash",
            "variant_size",
        ])
        .filter(col("variant_media_id").eq(file_id))
        .filter(col("variant_label").in_values(&[
            ORIGINAL_VARIANT_LABEL.to_string(),
            PROCESSING_TEMP_VARIANT_LABEL.to_string(),
        ]))
        .limit(2u32)
        .fetch_all::<SourceVariantRow>()
        .await?;

    variants
        .iter()
        .find(|v| v.variant_label == ORIGINAL_VARIANT_LABEL)
        .or_else(|| {
            variants
                .iter()
                .find(|v| v.variant_label == PROCESSING_TEMP_VARIANT_LABEL)
        })
        .cloned()
        .ok_or_else(|| LateriteError {
            message: format!("No source variant found for media {file_id}"),
            error: "missing-source-variant".to_string(),
        })
}
