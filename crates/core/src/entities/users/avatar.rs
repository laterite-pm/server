// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::time::Duration;

use image::ImageReader;
use uuid::Uuid;

use crate::{
    database::query::{col, Select, Update},
    entities::{
        files::{
            create_uploaded_image, CreateUploadedImageData, ORIGINAL_VARIANT_LABEL,
            PROCESSING_TEMP_VARIANT_LABEL,
        },
        resources::delete_resources,
    },
    utils::error::LateriteError,
    AppState,
};

const MAX_PROVIDER_PICTURE_SIZE: usize = 5 * 1024 * 1024;

pub struct UserAvatar {
    pub hash: String,
    pub mime_type: String,
    /// False while the image is still being processed, in which case this is
    /// the source image instead of the requested variant.
    pub processed: bool,
}

/// The copy of the user's picture at the provider they sign in with. `None`
/// when they have none.
pub async fn get_user_avatar(
    state: &AppState,
    user_id: Uuid,
    variant: &str,
) -> Result<Option<UserAvatar>, LateriteError> {
    let file_id = Select::new("user_providers", state)
        .columns(["user_provider_picture_file_id"])
        .filter(col("user_provider_user_id").eq(user_id))
        .filter(col("user_provider_picture_file_id").is_not_null())
        .limit(1)
        .fetch_all::<(Option<Uuid>,)>()
        .await?
        .into_iter()
        .find_map(|(file_id,)| file_id);

    let Some(file_id) = file_id else {
        return Ok(None);
    };

    let variants = Select::new("media_variants", state)
        .columns(["variant_label", "variant_hash", "variant_mime_type"])
        .filter(col("variant_media_id").eq(file_id))
        .fetch_all::<(String, String, String)>()
        .await?;

    let found = variants
        .iter()
        .find(|(label, _, _)| label == variant)
        .or_else(|| {
            variants.iter().find(|(label, _, _)| {
                label == ORIGINAL_VARIANT_LABEL || label == PROCESSING_TEMP_VARIANT_LABEL
            })
        });

    Ok(found.map(|(label, hash, mime_type)| UserAvatar {
        hash: hash.clone(),
        mime_type: mime_type.clone(),
        processed: label == variant,
    }))
}

/// Copies the picture at `url`, as reported by the provider on a sign-in, into
/// storage. Does nothing when the image is the same as the stored copy, and
/// removes the copy when the provider reported no picture.
pub async fn fetch_provider_picture_job(
    state: &AppState,
    user_id: Uuid,
    provider: &str,
    url: Option<&str>,
) -> Result<(), LateriteError> {
    let link = Select::new("user_providers", state)
        .columns(["user_provider_picture_hash", "user_provider_picture_file_id"])
        .filter(col("user_provider_user_id").eq(user_id))
        .filter(col("user_provider_name").eq(provider.to_string()))
        .limit(1)
        .fetch_all::<(Option<String>, Option<Uuid>)>()
        .await?
        .into_iter()
        .next();

    // The link is gone, and its picture with it.
    let Some((stored_hash, previous_file_id)) = link else {
        return Ok(());
    };

    let picture = match url {
        Some(url) => {
            let bytes = reqwest::Client::new()
                .get(url)
                .timeout(Duration::from_secs(10))
                .send()
                .await
                .and_then(|response| response.error_for_status())
                .map_err(|e| LateriteError {
                    message: format!("Failed to download the {provider} picture: {e}"),
                    error: "provider-picture-download-failed".to_string(),
                })?
                .bytes()
                .await
                .map_err(|e| LateriteError {
                    message: format!("Failed to download the {provider} picture: {e}"),
                    error: "provider-picture-download-failed".to_string(),
                })?;

            if bytes.len() > MAX_PROVIDER_PICTURE_SIZE {
                return Err(LateriteError {
                    message: format!("The {provider} picture is larger than 5 MB"),
                    error: "file-too-large".to_string(),
                });
            }

            Some(bytes)
        }
        None => None,
    };

    let hash = picture
        .as_ref()
        .map(|bytes| blake3::hash(bytes).to_hex().to_string());

    if hash == stored_hash {
        return Ok(());
    }

    let file_id = match &picture {
        Some(bytes) => {
            let dimensions = ImageReader::new(std::io::Cursor::new(bytes))
                .with_guessed_format()
                .ok()
                .and_then(|reader| reader.into_dimensions().ok());

            let Some((width, height)) = dimensions else {
                return Err(LateriteError {
                    message: format!("The {provider} picture is not an image"),
                    error: "invalid-image".to_string(),
                });
            };

            let blob = state.storage.write_bytes(bytes).await?;

            let file_id = create_uploaded_image(
                state,
                &CreateUploadedImageData {
                    file_name: format!("{provider}-picture"),
                    original_hash: blob.hash,
                    original_mime_type: infer::get(bytes)
                        .map_or("application/octet-stream", |kind| kind.mime_type())
                        .to_string(),
                    original_size: blob.size as i64,
                    original_width: width as i32,
                    original_height: height as i32,
                    associated_id: None,
                    association_type: "avatar".to_string(),
                    parent_id: None,
                },
                user_id,
            )
            .await?;

            Some(file_id)
        }
        None => None,
    };

    let mut tx = state.db_pool.begin().await?;

    Update::new("user_providers", state)
        .set("user_provider_picture_file_id", file_id)
        .set("user_provider_picture_hash", hash)
        .filter(col("user_provider_user_id").eq(user_id))
        .filter(col("user_provider_name").eq(provider.to_string()))
        .execute_with(&mut *tx)
        .await?;

    if let Some(previous_file_id) = previous_file_id {
        delete_resources(&mut tx, state, &[previous_file_id]).await?;
    }

    tx.commit().await?;

    Ok(())
}
