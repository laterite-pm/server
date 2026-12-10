// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::LateriteApiError;
use actix_http::body::SizedStream;
use actix_web::{
    get,
    web::{self, Data},
    HttpResponse,
};
use serde::Deserialize;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use laterite_core::{
    database::{ query::{col, Select}, token::decode_token, },
    storage::media_token_subject,
    utils::error::LateriteError,
    AppState,
};

#[derive(Deserialize)]
struct VariantQuery {
    token: String,
    #[serde(default)]
    download: bool,
}

#[derive(FromRow)]
struct VariantBlob {
    variant_media_id: Uuid,
    variant_hash: String,
    variant_mime_type: String,
}

#[get("variants/{variant_id}")]
pub async fn serve_media_variant(
    state: Data<AppState>,
    path: web::Path<Uuid>,
    query: web::Query<VariantQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let variant_id = path.into_inner();

    let invalid_token = || {
        HttpResponse::Unauthorized().json(LateriteError {
            message: "Invalid or expired image token".to_string(),
            error: "invalid-image-token".to_string(),
        })
    };

    let claims = match decode_token(&query.token, &state.auth_keys.decoding_key, true) {
        Ok(c) => c,
        Err(_) => return Ok(invalid_token()),
    };

    let variant = match Select::new("media_variants", &state)
        .columns(["variant_media_id", "variant_hash", "variant_mime_type"])
        .filter(col("variant_id").eq(variant_id))
        .fetch_one::<VariantBlob>()
        .await
    {
        Ok(v) => v,
        Err(e) => {
            if e.error == "row-not-found" {
                return Ok(HttpResponse::NotFound().json(LateriteError {
                    message: format!("Media variant '{variant_id}' does not exist"),
                    error: "variant-not-found".to_string(),
                }));
            }
            return Ok(HttpResponse::InternalServerError().json(e));
        }
    };

    if claims.sub != media_token_subject(variant.variant_media_id) {
        return Ok(invalid_token());
    }

    let blob = match state.storage.open(&variant.variant_hash).await {
        Ok(b) => b,
        Err(e) => {
            return Ok(HttpResponse::InternalServerError().json(LateriteError {
                message: format!("Failed to read media variant: {e}"),
                error: "variant-read-error".to_string(),
            }))
        }
    };

    let mut response = HttpResponse::Ok();
    response
        .insert_header(("Cache-Control", "private, max-age=3600"))
        .insert_header(("X-Content-Type-Options", "nosniff"));

    if query.download {
        response
            .content_type("application/octet-stream")
            .insert_header((
                "Content-Disposition",
                format!("attachment; filename=\"{variant_id}\""),
            ));
    } else {
        response.content_type(variant.variant_mime_type);
    }

    Ok(response.body(SizedStream::new(blob.size, blob.stream)))
}
