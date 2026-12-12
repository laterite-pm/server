// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::{ErrorResponse, LateriteApiError}, upload::store_upload, web_auth::get_user_id};
use actix_multipart::Multipart;
use actix_web::{
    get, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use futures::StreamExt;
use serde_json::{Map, Value};
use uuid::Uuid;

use laterite_core::{
    entities::{
        files::{create_uploaded_image, CreateUploadedImageData},
        settings::{self, OrganisationImageChange, UpdateOrganisationData},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

const MAX_ORGANISATION_IMAGE_SIZE: usize = 10 * 1024 * 1024;
/// `PayloadConfig` does not apply to multipart requests, so text parts are
/// bounded here instead of being buffered without limit.
const MAX_TEXT_FIELD_SIZE: usize = 64 * 1024;

pub fn settings_router() -> Scope {
    web::scope("/settings")
        .service(get_settings)
        .service(update_settings)
        .service(get_organisation)
        .service(update_organisation)
}

#[get("")]
pub async fn get_settings(
    state: Data<AppState>,
    req: HttpRequest,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match settings::get_settings(&state, &user_id).await {
        Ok(settings) => HttpResponse::Ok().json(settings),
        Err(e) => e.error_response(),
    })
}

#[put("update")]
pub async fn update_settings(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<Map<String, Value>>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match settings::update_settings(&state, &body, &user_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "unknown-setting" | "invalid-setting-value" => HttpResponse::BadRequest().json(e),
            _ => e.error_response(),
        },
    })
}

#[get("organisation")]
pub async fn get_organisation(
    state: Data<AppState>,
    req: HttpRequest,
) -> Result<HttpResponse, LateriteApiError> {
    get_user_id(&state, &req)?;

    Ok(match settings::get_organisation_settings(&state).await {
        Ok(organisation) => HttpResponse::Ok().json(organisation),
        Err(e) => e.error_response(),
    })
}

/// Multipart fields: `name` and `default_theme` (text), `logo`, `logo_dark` and
/// `favicon` (image files) replace the current value, sending `remove_<image field>`
/// unsets it. Every `auth_photo` (image file) is added to the auth photos, every
/// `remove_auth_photo` (file id) removes one.
#[put("organisation/update")]
pub async fn update_organisation(
    state: Data<AppState>,
    req: HttpRequest,
    mut payload: Multipart,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    if let Err(e) = ensure_permissions(user_id, &[], &["settings:update-organisation"], &state).await {
        return Ok(e.error_response());
    }

    let mut data = UpdateOrganisationData {
        name: None,
        logo: OrganisationImageChange::Keep,
        logo_dark: OrganisationImageChange::Keep,
        favicon: OrganisationImageChange::Keep,
        default_theme: None,
        added_auth_photos: Vec::new(),
        removed_auth_photos: Vec::new(),
    };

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

        let field_name = field
            .content_disposition()
            .and_then(|content_disposition| content_disposition.get_name())
            .unwrap_or_default()
            .to_string();

        let original_filename = field
            .content_disposition()
            .and_then(|content_disposition| content_disposition.get_filename())
            .map(str::to_string);

        let Some(original_filename) = original_filename else {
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
                        message: format!("Text field '{field_name}' is too large"),
                        error: "field-too-large".to_string(),
                    }))
                }
            };

            match field_name.as_str() {
                "name" => data.name = Some(String::from_utf8_lossy(&buf).to_string()),
                "remove_logo" => data.logo = OrganisationImageChange::Remove,
                "remove_logo_dark" => data.logo_dark = OrganisationImageChange::Remove,
                "remove_favicon" => data.favicon = OrganisationImageChange::Remove,
                "default_theme" => data.default_theme = Some(String::from_utf8_lossy(&buf).to_string()),
                "remove_auth_photo" => match Uuid::parse_str(&String::from_utf8_lossy(&buf)) {
                    Ok(file_id) => data.removed_auth_photos.push(file_id),
                    Err(_) => {
                        return Ok(HttpResponse::BadRequest().json(LateriteError {
                            message: "Field 'remove_auth_photo' must be a file id".to_string(),
                            error: "invalid-file-id".to_string(),
                        }));
                    }
                },
                _ => {}
            }

            continue;
        };

        if !matches!(field_name.as_str(), "logo" | "logo_dark" | "favicon" | "auth_photo") {
            return Ok(HttpResponse::BadRequest().json(LateriteError {
                message: format!(
                    "Unexpected file field '{field_name}'; expected 'logo', 'logo_dark', 'favicon' or 'auth_photo'"
                ),
                error: "unexpected-file-field".to_string(),
            }));
        }

        let written_file = match store_upload(&mut field, &state.storage, MAX_ORGANISATION_IMAGE_SIZE).await {
            Ok(written_file) => written_file,
            Err(e) => {
                return Ok(match e.error.as_str() {
                    "invalid-multipart-payload" => HttpResponse::BadRequest().json(e),
                    "file-too-large" => HttpResponse::PayloadTooLarge().json(e),
                    _ => HttpResponse::InternalServerError().json(e),
                });
            }
        };

        let Some((width, height)) = written_file.image_dimensions else {
            return Ok(HttpResponse::UnprocessableEntity().json(LateriteError {
                message: format!("The {field_name} must be an image"),
                error: "invalid-image".to_string(),
            }));
        };

        let file_id = match create_uploaded_image(
            &state,
            &CreateUploadedImageData {
                file_name: original_filename,
                original_hash: written_file.hash.clone(),
                original_mime_type: written_file.mime_type.clone(),
                original_size: written_file.size as i64,
                original_width: width as i32,
                original_height: height as i32,
                associated_id: None,
                association_type: "organisation".to_string(),
                parent_id: None,
            },
            user_id,
        )
        .await
        {
            Ok(file_id) => file_id,
            Err(e) => {
                return Ok(match e.error.as_str() {
                    "image-decode-error" => HttpResponse::UnprocessableEntity().json(e),
                    _ => HttpResponse::InternalServerError().json(e),
                });
            }
        };

        match field_name.as_str() {
            "logo" => data.logo = OrganisationImageChange::Replace(file_id),
            "logo_dark" => data.logo_dark = OrganisationImageChange::Replace(file_id),
            "favicon" => data.favicon = OrganisationImageChange::Replace(file_id),
            _ => data.added_auth_photos.push(file_id),
        }
    }

    if let Err(e) = settings::update_organisation_settings(&state, &data, &user_id).await {
        return Ok(match e.error.as_str() {
            "invalid-setting-value" => HttpResponse::BadRequest().json(e),
            _ => e.error_response(),
        });
    }

    Ok(match settings::get_organisation_settings(&state).await {
        Ok(organisation) => HttpResponse::Ok().json(organisation),
        Err(e) => e.error_response(),
    })
}
