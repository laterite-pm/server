// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StorageBackend {
    Disk,
    S3,
    Gcs,
}

#[derive(Debug, Deserialize, Clone)]
pub struct ConfigStorageS3 {
    pub bucket: String,
    pub region: Option<String>,
    /// Only needed for S3-compatible services; AWS derives it from the region.
    pub endpoint: Option<String>,
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
    /// Address the bucket as `<endpoint>/<bucket>` instead of `<bucket>.<endpoint>`.
    #[serde(default)]
    pub path_style: bool,
}

#[derive(Debug, Deserialize, Clone)]
pub struct ConfigStorageGcs {
    pub bucket: String,
    /// Service account JSON key. Without it the Google application default
    /// credentials are used.
    pub service_account_path: Option<String>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct ConfigStorage {
    pub backend: StorageBackend,
    /// Only used by the disk backend.
    pub location: PathBuf,
    pub s3: Option<ConfigStorageS3>,
    pub gcs: Option<ConfigStorageGcs>,
    /// Nightly deletion of blobs no database row references anymore.
    pub purge_orphaned_blobs: bool,
    pub store_original_videos: bool,
    pub store_original_images: bool,
}

impl Default for ConfigStorage {
    fn default() -> Self {
        Self {
            backend: StorageBackend::Disk,
            location: PathBuf::from("/var/lib/laterite/storage"),
            s3: None,
            gcs: None,
            purge_orphaned_blobs: true,
            store_original_videos: false,
            store_original_images: false,
        }
    }
}
