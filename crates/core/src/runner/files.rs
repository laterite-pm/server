// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Deletion of stored blobs that no database row references anymore.

use std::{collections::HashSet, time::Duration};

use chrono::Utc;
use futures::StreamExt;
use sqlx::Row;

use crate::{storage::BlobEntry, utils::error::LateriteError, AppState};

/// A blob is written before the database row that references it is committed,
/// so anything younger than this is left alone.
const GRACE_PERIOD: Duration = Duration::from_secs(24 * 60 * 60);

/// Deleting a file only removes its database rows; the blob stays because
/// identical uploads share one. This sweeps up the ones nothing points at.
pub async fn purge(state: &AppState) -> Result<(), LateriteError> {
    let referenced = referenced_hashes(state).await?;
    let blobs = list_blobs(state).await?;

    let now = Utc::now();
    let mut orphans = Vec::new();
    let mut skipped_recent = 0usize;

    for blob in &blobs {
        let age = now.signed_duration_since(blob.last_modified);
        if age.to_std().unwrap_or_default() < GRACE_PERIOD {
            skipped_recent += 1;
        } else if !referenced.contains(&blob.hash) {
            orphans.push(blob.hash.as_str());
        }
    }

    let mut deleted = 0usize;
    let mut failed = 0usize;

    for hash in &orphans {
        match state.storage.delete(hash).await {
            Ok(()) => deleted += 1,
            Err(e) => {
                failed += 1;
                log::warn!("Failed to delete orphaned blob {hash}: {e}");
            }
        }
    }

    log::info!(
        "Blob purge: {} blobs, {} referenced, {} deleted, {} failed, {} left alone (younger than 24h)",
        blobs.len(),
        referenced.len(),
        deleted,
        failed,
        skipped_recent
    );

    Ok(())
}

async fn referenced_hashes(state: &AppState) -> Result<HashSet<String>, LateriteError> {
    let prefix = &state.config.database.table_prefix;
    let sql = format!(
        "SELECT upload_hash FROM {prefix}_file_uploads \
         UNION SELECT variant_hash FROM {prefix}_media_variants \
         UNION \
         SELECT user_provider_picture_hash FROM {prefix}_user_providers WHERE user_provider_picture_hash IS NOT NULL"
    );

    let rows = sqlx::query(&sql).fetch_all(&state.db_pool).await?;

    if rows.is_empty() {
        // An empty result means an empty or unrecovered database; deleting
        // every blob on that basis could wipe files that are still in use.
        return Err(LateriteError {
            message: format!(
                "Database {} references no stored files. Files will not be purged to prevent mid-recovery data loss.",
                state.config.database.database
            ),
            error: "blob-purge-refused".to_string(),
        });
    }

    let mut referenced = HashSet::new();

    for row in &rows {
        referenced.insert(row.try_get::<String, _>(0)?);
    }

    Ok(referenced)
}

async fn list_blobs(state: &AppState) -> Result<Vec<BlobEntry>, LateriteError> {
    let mut stream = state.storage.list_blobs();
    let mut blobs = Vec::new();

    while let Some(entry) = stream.next().await {
        blobs.push(entry.map_err(|e| LateriteError {
            message: format!("Failed to list stored blobs: {e}"),
            error: "storage-list-error".to_string(),
        })?);
    }

    Ok(blobs)
}
