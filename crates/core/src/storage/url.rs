// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashMap;

use chrono::{Duration, Utc};
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::utils::error::LateriteError;

const IMAGE_URL_TTL_SECONDS: i64 = 15 * 60;

#[derive(Serialize, Deserialize)]
pub struct MediaClaims {
    pub sub: String,
    pub exp: i64,
}

pub fn media_token_subject(file_id: Uuid) -> String {
    format!("media:{file_id}")
}

/// Per-variant URL paths for one media file, all sharing one short-lived token
pub fn create_authenticated_image_urls(
    encoding_key: &EncodingKey,
    file_id: Uuid,
    variants: &[(String, Uuid)],
) -> Result<HashMap<String, String>, LateriteError> {
    let claims = MediaClaims {
        sub: media_token_subject(file_id),
        exp: (Utc::now() + Duration::seconds(IMAGE_URL_TTL_SECONDS)).timestamp(),
    };

    let token = encode(&Header::new(Algorithm::EdDSA), &claims, encoding_key)?;

    Ok(variants
        .iter()
        .map(|(label, variant_id)| {
            (
                label.clone(),
                format!("/api/internal/files/variants/{variant_id}?token={token}"),
            )
        })
        .collect())
}

/// URL path for the stored bytes of one uploaded file
pub fn create_authenticated_upload_url(
    encoding_key: &EncodingKey,
    file_id: Uuid,
) -> Result<String, LateriteError> {
    let claims = MediaClaims {
        sub: media_token_subject(file_id),
        exp: (Utc::now() + Duration::seconds(IMAGE_URL_TTL_SECONDS)).timestamp(),
    };

    let token = encode(&Header::new(Algorithm::EdDSA), &claims, encoding_key)?;

    Ok(format!(
        "/api/internal/files/{file_id}/download?token={token}"
    ))
}
