// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::path::{Path, PathBuf};

use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::utils::error::LateriteError;

/// A temporary upload file that deletes itself on drop.
///
/// This centralizes cleanup: any early return (via `?`) drops the guard and
/// removes the file, so no error path can leak a `.tmp-*` file.
pub struct TempFile {
    path: PathBuf,
    file: tokio::fs::File,
}

impl TempFile {
    pub async fn create(dir: &Path, file_id: Uuid) -> Result<Self, LateriteError> {
        let path = dir.join(format!(".tmp-{file_id}"));
        let file = tokio::fs::File::create(&path)
            .await
            .map_err(|e| LateriteError {
                message: format!("Failed to create upload file: {e}"),
                error: "upload-file-create-error".to_string(),
            })?;

        Ok(Self { path, file })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub async fn write_all(&mut self, data: &[u8]) -> Result<(), LateriteError> {
        self.file.write_all(data).await.map_err(|e| LateriteError {
            message: format!("Failed to write upload file: {e}"),
            error: "upload-file-write-error".to_string(),
        })
    }

    /// Must be called before the file is read back through [`path`](TempFile::path).
    pub async fn flush(&mut self) -> Result<(), LateriteError> {
        self.file.flush().await.map_err(|e| LateriteError {
            message: format!("Failed to flush upload file: {e}"),
            error: "upload-file-flush-error".to_string(),
        })
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        // Best-effort, synchronous cleanup of a single local file.
        std::fs::remove_file(&self.path).ok();
    }
}
