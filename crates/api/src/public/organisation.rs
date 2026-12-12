// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{
    get,
    http::header,
    web::{self, Data},
    HttpResponse, Scope,
};
use serde::Deserialize;

use laterite_core::{
    entities::settings::{
        get_organisation_branding, get_organisation_image_variant, get_setting,
        OrganisationFavicon, OrganisationLogo, OrganisationLogoDark,
    },
    utils::error::LateriteError,
    AppState,
};

use crate::error::{ErrorResponse, LateriteApiError};

fn default_variant() -> String {
    "sm".to_string()
}

#[derive(Deserialize)]
struct ImageQuery {
    #[serde(default = "default_variant")]
    variant: String,
    format: Option<String>,
}

pub fn organisation_router() -> Scope {
    web::scope("organisation")
        .service(get_organisation)
        .service(serve_organisation_image)
}

/// The name, logos, favicon and sign-in photos, with an authenticated URL
/// per image variant, for the sign-in page.
#[get("")]
pub async fn get_organisation(
    state: Data<AppState>,
) -> Result<HttpResponse, LateriteApiError> {
    let branding = get_organisation_branding(&state).await?;

    Ok(HttpResponse::Ok().json(branding))
}

/// Serves the current `logo`, `logo-dark` or `favicon` in the requested variant
/// (`sm` by default). `format=png` transcodes the WebP variant to PNG for mail
/// clients, whose image proxies can render transparent WebP as black. 404 when
/// the image is not set.
#[get("{image}")]
pub async fn serve_organisation_image(
    state: Data<AppState>,
    path: web::Path<String>,
    query: web::Query<ImageQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let image = path.into_inner();

    let file_id = match image.as_str() {
        "logo" => get_setting::<OrganisationLogo>(&state).await,
        "logo-dark" => get_setting::<OrganisationLogoDark>(&state).await,
        "favicon" => get_setting::<OrganisationFavicon>(&state).await,
        _ => return Ok(HttpResponse::NotFound().finish()),
    };

    let variant = match file_id {
        Ok(Some(file_id)) => get_organisation_image_variant(&state, file_id, &query.variant).await,
        Ok(None) => return Ok(HttpResponse::NotFound().finish()),
        Err(e) => return Ok(e.error_response()),
    };

    let variant = match variant {
        Ok(Some(variant)) => variant,
        Ok(None) => return Ok(HttpResponse::NotFound().finish()),
        Err(e) => return Ok(e.error_response()),
    };

    let bytes = match state.storage.read(&variant.variant_hash).await {
        Ok(b) => b,
        Err(e) => {
            return Ok(HttpResponse::InternalServerError().json(LateriteError {
                message: format!("Failed to read organisation image: {e}"),
                error: "variant-read-error".to_string(),
            }))
        }
    };

    if query.format.as_deref() == Some("png") {
        let decoded = match image::load_from_memory(&bytes) {
            Ok(decoded) => decoded,
            Err(e) => {
                return Ok(HttpResponse::InternalServerError().json(LateriteError {
                    message: format!("Failed to decode organisation image: {e}"),
                    error: "variant-decode-error".to_string(),
                }))
            }
        };
        let mut png = Vec::new();
        if let Err(e) = decoded.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        {
            return Ok(HttpResponse::InternalServerError().json(LateriteError {
                message: format!("Failed to encode organisation image: {e}"),
                error: "variant-encode-error".to_string(),
            }));
        }
        return Ok(HttpResponse::Ok()
            .insert_header(("Cache-Control", "public, max-age=300"))
            .insert_header((header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
            .content_type("image/png")
            .body(png));
    }

    // Short max-age so a replaced image shows up without a hard refresh, while
    // email clients and browsers still avoid refetching on every open.
    Ok(HttpResponse::Ok()
        .insert_header(("Cache-Control", "public, max-age=300"))
        .insert_header((header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .content_type(variant.variant_mime_type)
        .body(bytes))
}
