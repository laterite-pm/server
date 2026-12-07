// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Multipart upload streaming.
//!
//! The storage primitives (the blob store, the self-cleaning temp file, mime
//! sniffing) live in `laterite_core::storage`. This module adapts actix's
//! multipart `Field` onto them.

use actix_multipart::Field;
use futures::StreamExt;
use image::ImageReader;
use uuid::Uuid;

use laterite_core::storage::{resolve_mime_type, Storage, TempFile};
use laterite_core::utils::error::LateriteError;

/// Maximum number of leading bytes `infer` needs to detect a file type.
const SNIFF_LEN: usize = 262;

#[derive(Debug)]
pub struct WrittenFile {
    pub size: usize,
    pub hash: String,
    pub mime_type: String,
    /// `None` when the content can't be decoded as an image.
    pub image_dimensions: Option<(u32, u32)>,
}

struct StreamedContent {
    size: usize,
    hash: String,
    sniff_buf: Vec<u8>,
}

/// Stream the field into `tmp`, hashing the bytes and buffering the first
/// [`SNIFF_LEN`] of them for mime-type detection along the way.
async fn stream_field_to_file(
    field: &mut Field,
    tmp: &mut TempFile,
    max_file_size: usize,
) -> Result<StreamedContent, LateriteError> {
    let mut size = 0;
    let mut hasher = blake3::Hasher::new();
    let mut sniff_buf: Vec<u8> = Vec::with_capacity(SNIFF_LEN);

    while let Some(chunk) = field.next().await {
        let data = chunk.map_err(|e| LateriteError {
            message: format!("Invalid multipart payload: {e}"),
            error: "invalid-multipart-payload".to_string(),
        })?;

        if sniff_buf.len() < SNIFF_LEN {
            let take = (SNIFF_LEN - sniff_buf.len()).min(data.len());
            sniff_buf.extend_from_slice(&data[..take]);
        }

        hasher.update(&data);
        size += data.len();
        if size > max_file_size {
            return Err(LateriteError {
                message: format!("Uploaded file exceeds the {max_file_size} byte limit"),
                error: "file-too-large".to_string(),
            });
        }

        tmp.write_all(&data).await?;
    }

    Ok(StreamedContent {
        size,
        hash: hasher.finalize().to_hex().to_string(),
        sniff_buf,
    })
}

/// The blob's key is its content hash, which is only known once the whole
/// field has been received, so the upload is spooled to a local temp file first.
pub async fn store_upload(
    field: &mut Field,
    storage: &Storage,
    max_file_size: usize,
) -> Result<WrittenFile, LateriteError> {
    // Captured before the field is consumed; used as a mime-type fallback.
    let declared_mime = field.content_type().map(|m| m.essence_str().to_string());

    let mut tmp = TempFile::create(storage.temp_dir(), Uuid::new_v4()).await?;

    let content = stream_field_to_file(field, &mut tmp, max_file_size).await?;
    tmp.flush().await?;

    let mime_type = resolve_mime_type(&content.sniff_buf, declared_mime);

    let image_dimensions = ImageReader::open(tmp.path())
        .and_then(|reader| reader.with_guessed_format())
        .ok()
        .and_then(|reader| reader.into_dimensions().ok());

    storage.write_file(&content.hash, tmp.path()).await?;

    Ok(WrittenFile {
        size: content.size,
        hash: content.hash,
        mime_type,
        image_dimensions,
    })
}
