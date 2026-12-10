// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{
    get,
    http::header,
    web::{self, Data},
    HttpResponse, Scope,
};
use serde::Deserialize;
use uuid::Uuid;

use laterite_core::{
    entities::users::get_user_avatar,
    utils::error::LateriteError,
    AppState,
};

use crate::error::{ErrorResponse, LateriteApiError};

fn default_variant() -> String {
    "thumb".to_string()
}

#[derive(Deserialize)]
struct AvatarQuery {
    #[serde(default = "default_variant")]
    variant: String,
}

pub fn users_router() -> Scope {
    web::scope("users").service(serve_user_avatar)
}

/// Serves the copy of the user's picture at their sign-in provider, in the
/// requested variant (`thumb` by default). 404 when the user has none.
#[get("{user_id}/avatar")]
pub async fn serve_user_avatar(
    state: Data<AppState>,
    path: web::Path<Uuid>,
    query: web::Query<AvatarQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let avatar = match get_user_avatar(&state, path.into_inner(), &query.variant).await {
        Ok(avatar) => avatar,
        Err(e) => return Ok(e.error_response()),
    };

    // Cached briefly so a page full of avatars doesn't ask again for each one.
    let Some(avatar) = avatar else {
        return Ok(HttpResponse::NotFound()
            .insert_header((header::CACHE_CONTROL, "public, max-age=60"))
            .finish());
    };

    let bytes = match state.storage.read(&avatar.hash).await {
        Ok(b) => b,
        Err(e) => {
            return Ok(HttpResponse::InternalServerError().json(LateriteError {
                message: format!("Failed to read user avatar: {e}"),
                error: "variant-read-error".to_string(),
            }))
        }
    };

    // The source image is only served until its variants exist, so it must not stick.
    let cache_control = if avatar.processed {
        "public, max-age=300"
    } else {
        "no-store"
    };

    Ok(HttpResponse::Ok()
        .insert_header((header::CACHE_CONTROL, cache_control))
        .insert_header((header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .content_type(avatar.mime_type)
        .body(bytes))
}
