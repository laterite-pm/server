// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::web_auth::get_user_id;
use laterite_core::{
    entities::settings,
    entities::users::{self},
    AppState,
};
use actix_web::{
    get, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

pub fn user_router() -> Scope {
    return web::scope("/me")
        .service(get_user_data)
        .service(get_permissions)
        .service(update_user)
        .service(update_user_settings);
}

#[derive(Deserialize)]
struct AssociatedQuery {
    associated_id: Option<Uuid>,
}

#[get("")]
pub async fn get_user_data(state: Data<AppState>, req: HttpRequest) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let user_data = match users::user_data(user_id, &state).await {
        Ok(v) => v,
        Err(e) => return HttpResponse::InternalServerError().json(e),
    };

    return HttpResponse::Ok().json(user_data);
}

#[get("permissions")]
pub async fn get_permissions(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<AssociatedQuery>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match users::get_user_permissions(user_id, query.associated_id, &state).await {
        Ok(permissions) => HttpResponse::Ok().json(json!({ "data": permissions })),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}

#[put("update")]
pub async fn update_user(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<users::User>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match users::update_user(&state, &user_id, &user_id, &body).await {
        Ok(_) => return HttpResponse::NoContent().finish(),
        Err(e) => return HttpResponse::InternalServerError().json(e),
    };
}

#[put("settings/update")]
pub async fn update_user_settings(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<Map<String, Value>>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match settings::update_user_settings(&state, &body, &user_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "unknown-setting" | "invalid-setting-value" => HttpResponse::BadRequest().json(e),
            _ => HttpResponse::InternalServerError().json(e),
        },
    }
}
