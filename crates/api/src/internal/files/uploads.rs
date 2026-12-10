// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    entities::{
        files::{ create_uploaded_file, create_uploaded_image, file_permission_resource_ids, CreateUploadedFileData, CreateUploadedImageData, NoteAssociationType, },
        users::ensure_permissions,
    },
    risk::{self, RiskEvent, RiskEventType, RiskSubject},
    utils::error::LateriteError,
    AppState,
};
use crate::{
    error::{ErrorResponse, LateriteApiError},
    upload::store_upload,
    web_auth::get_user_id,
};
use actix_multipart::Multipart;
use actix_web::{web, HttpRequest, HttpResponse, Resource};
use futures::StreamExt;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

const MAX_FILE_SIZE: usize = 50 * 1024 * 1024;
/// `PayloadConfig` does not apply to multipart requests, so text parts are
/// bounded here instead of being buffered without limit.
const MAX_TEXT_FIELD_SIZE: usize = 64 * 1024;

#[derive(Deserialize, sqlx::Type, Clone)]
#[serde(rename_all = "lowercase")]
pub enum FileAssociationType {
    Project,
    Task,
}

impl FileAssociationType {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Task => "task",
        }
    }
}

#[derive(Deserialize)]
struct UploadMeta {
    associated_id: Uuid,
    association_type: FileAssociationType,
    parent_id: Option<Uuid>,
}

pub fn upload_file_resource() -> Resource {
    web::resource("upload")
        .app_data(web::PayloadConfig::new(MAX_FILE_SIZE))
        .route(web::post().to(upload_files))
}

async fn upload_files(
    state: web::Data<AppState>,
    req: HttpRequest,
    mut payload: Multipart,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    if let Err(e) = risk::ensure_allowed(&state, RiskSubject::User(user_id)).await {
        return Ok(e.error_response());
    }

    let mut metadata: Option<UploadMeta> = None;
    let mut files: Vec<Uuid> = Vec::new();

    while let Some(field) = payload.next().await {
        let mut field = match field {
            Ok(field) => field,
            Err(e) => {
                return Ok(HttpResponse::BadRequest().json(LateriteError {
                    message: format!("Invalid multipart payload: {e}"),
                    error: "invalid-multipart-payload".to_string(),
                }));
            }
        };

        let original_filename = field
            .content_disposition()
            .and_then(|content_disposition| content_disposition.get_filename())
            .map(str::to_string);

        if original_filename.is_none() {
            let field_name = field
                .content_disposition()
                .and_then(|content_disposition| content_disposition.get_name())
                .map(str::to_string);

            let buf = match field.bytes(MAX_TEXT_FIELD_SIZE).await {
                Ok(Ok(buf)) => buf,
                Ok(Err(e)) => {
                    return Ok(HttpResponse::BadRequest().json(LateriteError {
                        message: format!("Invalid multipart payload: {e}"),
                        error: "invalid-multipart-payload".to_string(),
                    }))
                }
                Err(_) => {
                    return Ok(HttpResponse::PayloadTooLarge().json(LateriteError {
                        message: format!("Text field '{field_name:?}' is too large"),
                        error: "field-too-large".to_string(),
                    }))
                }
            };

            if field_name.as_deref() == Some("meta") {
                let meta: UploadMeta = match serde_json::from_slice(&buf) {
                    Ok(meta) => meta,
                    Err(e) => {
                        return Ok(HttpResponse::BadRequest().json(LateriteError {
                            message: format!("Invalid meta JSON: {e}"),
                            error: "invalid-metadata".to_string(),
                        }));
                    }
                };

                let association_type = match meta.association_type {
                    FileAssociationType::Project => NoteAssociationType::Project,
                    FileAssociationType::Task => NoteAssociationType::Task,
                };

                let resource_ids = match file_permission_resource_ids(
                    &state,
                    &association_type,
                    meta.associated_id,
                )
                .await
                {
                    Ok(ids) => ids,
                    Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
                };

                if let Err(e) =
                    ensure_permissions(user_id, &resource_ids, &["files:create"], &state).await
                {
                    return Ok(e.error_response());
                }

                metadata = Some(meta);
            }

            continue;
        }

        let Some(meta) = &metadata else {
            return Ok(HttpResponse::BadRequest().json(LateriteError {
                message: "The meta field must be sent before any file parts".to_string(),
                error: "missing-metadata".to_string(),
            }));
        };

        let written_file = match store_upload(&mut field, &state.storage, MAX_FILE_SIZE).await {
            Ok(written_file) => written_file,
            Err(e) => {
                if e.error == "file-too-large" {
                    RiskEvent {
                        event_type: RiskEventType::UploadRejected,
                        user_id: Some(user_id),
                        ip: None,
                        resource_id: None,
                        meta: None,
                    }
                    .record(&state)
                    .await;
                }

                return Ok(match e.error.as_str() {
                    "invalid-multipart-payload" => HttpResponse::BadRequest().json(e),
                    "file-too-large" => HttpResponse::PayloadTooLarge().json(e),
                    _ => HttpResponse::InternalServerError().json(e),
                });
            }
        };

        // Fall back to the content hash when the part carries no filename.
        let file_name = original_filename
            .clone()
            .unwrap_or_else(|| written_file.hash.clone());

        let dimensions = if written_file.mime_type.starts_with("image/") {
            written_file.image_dimensions
        } else {
            None
        };

        // Images are transcoded into resized WebP variants; everything else,
        // including images the decoder can't read (e.g. SVG), is stored as a
        // plain upload.
        let result = if let Some((width, height)) = dimensions {
            create_uploaded_image(
                &state,
                &CreateUploadedImageData {
                    file_name,
                    original_hash: written_file.hash.clone(),
                    original_mime_type: written_file.mime_type.clone(),
                    original_size: written_file.size as i64,
                    original_width: width as i32,
                    original_height: height as i32,
                    associated_id: Some(meta.associated_id),
                    association_type: meta.association_type.as_str().to_string(),
                    parent_id: meta.parent_id,
                },
                user_id,
            )
            .await
        } else {
            create_uploaded_file(
                &state,
                &CreateUploadedFileData {
                    file_name,
                    hash: written_file.hash.clone(),
                    mime_type: written_file.mime_type.clone(),
                    size: written_file.size as i64,
                    associated_id: meta.associated_id,
                    association_type: meta.association_type.as_str().to_string(),
                    parent_id: meta.parent_id,
                },
                user_id,
            )
            .await
        };

        let file_id = match result {
            Ok(file_id) => file_id,
            Err(e) => {
                return Ok(match e.error.as_str() {
                    "foreign-key-violation" => HttpResponse::UnprocessableEntity().json(e),
                    "image-decode-error" => HttpResponse::UnprocessableEntity().json(e),
                    _ => HttpResponse::InternalServerError().json(e),
                });
            }
        };

        RiskEvent {
            event_type: RiskEventType::Upload,
            user_id: Some(user_id),
            ip: None,
            resource_id: Some(file_id),
            meta: None,
        }
        .record(&state)
        .await;

        files.push(file_id);
    }

    if files.is_empty() {
        return Ok(HttpResponse::BadRequest().json(LateriteError {
            message: "No file parts were included in the multipart payload".to_string(),
            error: "no-files-uploaded".to_string(),
        }));
    }

    Ok(HttpResponse::Ok().json(json!({"file_ids": files})))
}
