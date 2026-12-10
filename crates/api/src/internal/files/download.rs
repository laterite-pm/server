// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::LateriteApiError;
use actix_http::body::SizedStream;
use actix_web::{
    get,
    http::header::{ContentDisposition, DispositionParam, DispositionType},
    web::{self, Data},
    HttpResponse,
};
use serde::Deserialize;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use laterite_core::{
    database::{ query::{col, Join, Select}, token::decode_token, },
    storage::media_token_subject,
    utils::error::LateriteError,
    AppState,
};

#[derive(Deserialize)]
struct DownloadQuery {
    token: String,
    #[serde(default)]
    download: bool,
}

#[derive(FromRow)]
struct UploadBlob {
    file_name: String,
    upload_hash: String,
    upload_mime_type: String,
}

#[get("download")]
pub async fn serve_upload(
    state: Data<AppState>,
    path: web::Path<Uuid>,
    query: web::Query<DownloadQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let file_id = path.into_inner();

    let claims = match decode_token(&query.token, &state.auth_keys.decoding_key, true) {
        Ok(c) => c,
        Err(_) => {
            return Ok(HttpResponse::Unauthorized().json(LateriteError {
                message: "Invalid or expired file token".to_string(),
                error: "invalid-file-token".to_string(),
            }))
        }
    };

    if claims.sub != media_token_subject(file_id) {
        return Ok(HttpResponse::Unauthorized().json(LateriteError {
            message: "Invalid or expired file token".to_string(),
            error: "invalid-file-token".to_string(),
        }));
    }

    let upload = match Select::new("files", &state)
        .columns(["file_name"])
        .join(Some(
            Join::inner("file_uploads", "file_id", "upload_file_id")
                .columns(["upload_hash", "upload_mime_type"]),
        ))
        .filter(col("file_id").eq(file_id))
        .fetch_one::<UploadBlob>()
        .await
    {
        Ok(v) => v,
        Err(e) => {
            if e.error == "row-not-found" {
                return Ok(HttpResponse::NotFound().json(LateriteError {
                    message: format!("Uploaded file '{file_id}' does not exist"),
                    error: "file-not-found".to_string(),
                }));
            }
            return Ok(HttpResponse::InternalServerError().json(e));
        }
    };

    let blob = match state.storage.open(&upload.upload_hash).await {
        Ok(b) => b,
        Err(e) => {
            return Ok(HttpResponse::InternalServerError().json(LateriteError {
                message: format!("Failed to read uploaded file: {e}"),
                error: "file-read-error".to_string(),
            }))
        }
    };

    // Uploads are user content served from the API origin. Only types that
    // can't run script are displayed in the browser; the rest (HTML, SVG, ...)
    // is always sent as a download.
    let mime = upload.upload_mime_type.as_str();
    let inline = !query.download
        && (mime == "application/pdf"
            || mime == "text/plain"
            || mime.starts_with("video/")
            || mime.starts_with("audio/"));

    let mut response = HttpResponse::Ok();
    response
        .insert_header(("Cache-Control", "private, max-age=3600"))
        .insert_header(("X-Content-Type-Options", "nosniff"))
        .insert_header(ContentDisposition {
            disposition: if inline {
                DispositionType::Inline
            } else {
                DispositionType::Attachment
            },
            parameters: vec![DispositionParam::Filename(upload.file_name)],
        });

    if !inline {
        response.content_type("application/octet-stream");
    } else if mime == "text/plain" {
        response.content_type("text/plain; charset=utf-8");
    } else {
        response.content_type(upload.upload_mime_type);
    }

    Ok(response.body(SizedStream::new(blob.size, blob.stream)))
}
