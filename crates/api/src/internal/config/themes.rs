// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::LateriteApiError, web_auth::get_user_id};
use actix_web::{
    get,
    web::{self, Data, Path},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;

use laterite_core::{entities::themes, AppState};

pub fn theme_router() -> Scope {
    web::scope("{theme_id}").service(get_theme)
}

pub fn themes_router() -> Scope {
    web::scope("themes")
        .service(get_themes)
        .service(theme_router())
}

#[get("")]
pub async fn get_themes(
    state: Data<AppState>,
    req: HttpRequest,
) -> Result<HttpResponse, LateriteApiError> {
    get_user_id(&state, &req)?;

    Ok(match themes::get_themes(&state).await {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
}

#[derive(Deserialize)]
struct ThemeIdPath {
    theme_id: String,
}

#[get("")]
pub async fn get_theme(
    state: Data<AppState>,
    req: HttpRequest,
    path: Path<ThemeIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    // The default theme should not be behind authentication
    if path.theme_id != "default" {
        get_user_id(&state, &req)?;
    }

    Ok(match themes::get_theme(&state, &path.theme_id).await {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
}
