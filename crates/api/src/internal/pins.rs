// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::get_user_id};
use actix_web::{
    delete, get, patch, post,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;

use laterite_core::database::tables::{Pins, Table};
use laterite_core::{
    database::{ query_v1::JsonRow, query::{col, Join, Select}, },
    entities::pins,
    request::params::Columns,
    utils::error::LateriteError,
    AppState,
};

pub fn pins_router() -> Scope {
    return web::scope("/pins")
        .service(get_pins)
        .service(create_pin)
        .service(set_pin_order)
        .service(delete_pin);
}

#[derive(Deserialize)]
struct PinsQuery {
    pin_type: String,
    columns: Columns,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[get("")]
pub async fn get_pins(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<PinsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    let columns = query.columns.checked(Pins::COLUMNS)?;

    Ok(match Select::new("pins", &state)
        .columns(columns)
        .limit(query.limit)
        .offset(query.offset)
        .filter(col("pin_type").eq(query.pin_type.clone()))
        .filter(col("pin_user_id").eq(user_id))
        .order_by(vec!["pin_order_key".to_string(), "pin_id".to_string()])
        .collate("C".to_string())
        .join(Some(
            Join::left("projects", "pin_associated_id", "project_id").columns([
                "project_name",
                "project_icon",
                "project_color",
            ]),
        ))
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
}

#[derive(Deserialize)]
struct AddPinBody {
    associated_id: String,
    pin_type: String,
}

#[post("create")]
pub async fn create_pin(
    app_data: Data<AppState>,
    req: HttpRequest,
    body: web::Json<AddPinBody>,
) -> HttpResponse {
    let user_id = match get_user_id(&app_data, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match pins::create_pin(
        &app_data,
        body.associated_id.clone(),
        body.pin_type.clone(),
        user_id.to_string(),
    )
    .await
    {
        Ok(v) => return HttpResponse::Ok().json(json!({"pin_id": v})),
        Err(e) => return HttpResponse::InternalServerError().json(e),
    };
}

#[patch("{pin_id}/set-order")]
pub async fn set_pin_order(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<pins::SetPinOrderData>,
    path: web::Path<i32>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let pin_id = path.into_inner();

    match pins::set_pin_order(&state, pin_id, &user_id, &body).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "row-not-found" {
                return HttpResponse::NotFound().json(LateriteError {
                    message: format!("Pin with ID '{pin_id}' does not exist"),
                    error: "pin-not-found".to_string(),
                });
            }

            e.error_response()
        }
    }
}

#[delete("{pin_id}")]
pub async fn delete_pin(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<i32>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match pins::delete_pin(&state, path.into_inner(), &user_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "pin-not-found" => HttpResponse::NotFound().json(e),
            _ => e.error_response(),
        },
    }
}
