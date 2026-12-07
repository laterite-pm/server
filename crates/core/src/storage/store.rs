// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use bytes::Bytes;
use chrono::{DateTime, Utc};
use futures::{stream, stream::BoxStream, StreamExt};
use object_store::{
    aws::AmazonS3Builder, buffered::BufWriter, gcp::GoogleCloudStorageBuilder,
    local::LocalFileSystem, path::Path as ObjectPath, ObjectStore, ObjectStoreExt, PutPayload,
};
use std::io;
use tokio::io::AsyncWriteExt;

use crate::{
    config::{ConfigStorage, StorageBackend},
    utils::error::LateriteError,
};

#[derive(Debug)]
pub struct WrittenBlob {
    pub size: usize,
    pub hash: String,
}

#[derive(Debug)]
pub struct BlobEntry {
    pub hash: String,
    pub last_modified: DateTime<Utc>,
}

pub struct BlobStream {
    pub size: u64,
    pub stream: BoxStream<'static, Result<Bytes, io::Error>>,
}

#[derive(Clone)]
pub struct Storage {
    store: Arc<dyn ObjectStore>,
    temp_dir: PathBuf,
}

impl Storage {
    pub fn from_config(config: &ConfigStorage) -> Result<Self, LateriteError> {
        match config.backend {
            StorageBackend::Disk => {
                std::fs::create_dir_all(&config.location).map_err(|e| LateriteError {
                    message: format!("Failed to prepare storage directory: {e}"),
                    error: "storage-directory-error".to_string(),
                })?;

                let store = LocalFileSystem::new_with_prefix(&config.location).map_err(|e| {
                    LateriteError {
                        message: format!("Failed to open storage directory: {e}"),
                        error: "storage-directory-error".to_string(),
                    }
                })?;

                Ok(Self {
                    store: Arc::new(store),
                    temp_dir: config.location.clone(),
                })
            }
            StorageBackend::S3 => {
                let Some(s3) = &config.s3 else {
                    return Err(LateriteError {
                        message: "The s3 storage backend requires a [storage.s3] section"
                            .to_string(),
                        error: "storage-config-error".to_string(),
                    });
                };

                // Anything not set in the config falls back to the AWS_* environment variables.
                let mut builder = AmazonS3Builder::from_env()
                    .with_bucket_name(&s3.bucket)
                    .with_virtual_hosted_style_request(!s3.path_style);

                if let Some(region) = &s3.region {
                    builder = builder.with_region(region);
                }
                if let Some(endpoint) = &s3.endpoint {
                    builder = builder
                        .with_endpoint(endpoint)
                        .with_allow_http(endpoint.starts_with("http://"));
                }
                if let Some(access_key_id) = &s3.access_key_id {
                    builder = builder.with_access_key_id(access_key_id);
                }
                if let Some(secret_access_key) = &s3.secret_access_key {
                    builder = builder.with_secret_access_key(secret_access_key);
                }

                let store = builder.build().map_err(|e| LateriteError {
                    message: format!("Failed to configure s3 storage: {e}"),
                    error: "storage-config-error".to_string(),
                })?;

                Ok(Self {
                    store: Arc::new(store),
                    temp_dir: std::env::temp_dir(),
                })
            }
            StorageBackend::Gcs => {
                let Some(gcs) = &config.gcs else {
                    return Err(LateriteError {
                        message: "The gcs storage backend requires a [storage.gcs] section"
                            .to_string(),
                        error: "storage-config-error".to_string(),
                    });
                };

                let mut builder =
                    GoogleCloudStorageBuilder::from_env().with_bucket_name(&gcs.bucket);

                if let Some(service_account_path) = &gcs.service_account_path {
                    builder = builder.with_service_account_path(service_account_path);
                }

                let store = builder.build().map_err(|e| LateriteError {
                    message: format!("Failed to configure gcs storage: {e}"),
                    error: "storage-config-error".to_string(),
                })?;

                Ok(Self {
                    store: Arc::new(store),
                    temp_dir: std::env::temp_dir(),
                })
            }
        }
    }

    /// Local directory for files that are still being received.
    pub fn temp_dir(&self) -> &Path {
        &self.temp_dir
    }

    /// Loads the whole blob into memory. For small files
    pub async fn read(&self, hash: &str) -> Result<Bytes, object_store::Error> {
        self.store.get(&blob_path(hash)).await?.bytes().await
    }

    /// Streams a blob without buffering it. The first chunk is awaited here so
    /// that a missing blob is still an error the caller can turn into a response.
    pub async fn open(&self, hash: &str) -> Result<BlobStream, io::Error> {
        let result = self
            .store
            .get(&blob_path(hash))
            .await
            .map_err(|e| io::Error::other(e))?;

        let size = result.meta.size;
        let mut stream = result
            .into_stream()
            .map(|chunk| chunk.map_err(io::Error::other));

        let first = match stream.next().await {
            Some(Ok(bytes)) => Some(bytes),
            Some(Err(e)) => return Err(e),
            None => None,
        };

        let rest = stream.boxed();
        let stream = match first {
            Some(first) => stream::once(async move { Ok(first) }).chain(rest).boxed(),
            None => rest,
        };

        Ok(BlobStream { size, stream })
    }

    pub fn list_blobs(&self) -> BoxStream<'static, Result<BlobEntry, object_store::Error>> {
        self.store
            .list(None)
            .map(|entry| {
                entry.map(|meta| {
                    let hash = meta.location.to_string();
                    let hash = hash.rsplit('/').next().unwrap_or(&hash).to_string();

                    BlobEntry {
                        hash,
                        last_modified: meta.last_modified,
                    }
                })
            })
            .boxed()
    }

    pub async fn delete(&self, hash: &str) -> Result<(), object_store::Error> {
        self.store.delete(&blob_path(hash)).await
    }

    pub async fn write_bytes(&self, bytes: &[u8]) -> Result<WrittenBlob, LateriteError> {
        let hash = blake3::hash(bytes).to_hex().to_string();

        if !self.exists(&hash).await {
            self.store
                .put(&blob_path(&hash), PutPayload::from(bytes.to_vec()))
                .await
                .map_err(|e| LateriteError {
                    message: format!("Failed to write to storage: {e}"),
                    error: "storage-write-error".to_string(),
                })?;
        }

        Ok(WrittenBlob {
            size: bytes.len(),
            hash,
        })
    }

    pub async fn write_file(&self, hash: &str, source: &Path) -> Result<(), LateriteError> {
        if self.exists(hash).await {
            return Ok(());
        }

        let mut file = tokio::fs::File::open(source)
            .await
            .map_err(|e| LateriteError {
                message: format!("Failed to open upload file: {e}"),
                error: "upload-file-read-error".to_string(),
            })?;

        let mut writer = BufWriter::new(self.store.clone(), blob_path(hash));

        if let Err(e) = tokio::io::copy(&mut file, &mut writer).await {
            let _ = writer.abort().await;
            return Err(LateriteError {
                message: format!("Failed to write to storage: {e}"),
                error: "storage-write-error".to_string(),
            });
        }

        writer.shutdown().await.map_err(|e| LateriteError {
            message: format!("Failed to write to storage: {e}"),
            error: "storage-write-error".to_string(),
        })
    }

    async fn exists(&self, hash: &str) -> bool {
        self.store.head(&blob_path(hash)).await.is_ok()
    }
}

fn blob_path(hash: &str) -> ObjectPath {
    ObjectPath::from(format!("{}/{}/{hash}", &hash[0..2], &hash[2..4]))
}
