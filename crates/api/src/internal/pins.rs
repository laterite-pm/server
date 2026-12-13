// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::UserId};
use actix_web::{
    delete, get, patch, post,
    web::{self, Data},
    HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::database::tables::{Pins, Table};
use laterite_core::{
    database::{
        query::{col, or, Join, Select},
        query_v1::JsonRow,
    },
    entities::{
        pins::{self, PinType},
        users::has_permissions,
    },
    request::params::Columns,
    utils::error::LateriteError,
    AppState,
};

pub fn pins_router() -> Scope {
    web::scope("/pins")
        .service(get_pins)
        .service(create_pin)
        .service(set_pin_order)
        .service(delete_pin)
}

#[derive(Deserialize)]
struct PinsQuery {
    pin_type: PinType,
    columns: Columns,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[get("")]
pub async fn get_pins(
    state: Data<AppState>,
    user_id: UserId,
    query: web::Query<PinsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let columns = query.columns.checked(Pins::COLUMNS)?;

    let mut select = Select::new("pins", &state)
        .columns(columns)
        .limit(query.limit)
        .offset(query.offset)
        .filter(col("pin_type").eq(query.pin_type.as_str()))
        .filter(col("pin_user_id").eq(*user_id))
        .order_by(vec!["pin_order_key".to_string(), "pin_id".to_string()])
        .collate("C".to_string());

    match query.pin_type {
        PinType::Project => {
            select = select.join(Some(
                Join::inner("projects", "pin_associated_id", "project_id").columns([
                    "project_name",
                    "project_icon",
                    "project_color",
                ]),
            ));

            // Keep only projects the caller may still open so revoked projects
            // do not leak their metadata through an old pin.
            if !has_permissions(*user_id, &[], &["projects:read"], &state).await? {
                select = select
                    .join(Some(
                        Join::left(
                            "project_associations",
                            "pin_associated_id",
                            "project_association_project_id",
                        )
                        .columns(Vec::<&str>::new())
                        .filter(
                            col("project_association_type")
                                .table("project_associations")
                                .eq("user"),
                        )
                        .filter(
                            col("project_association_associated_id")
                                .table("project_associations")
                                .eq(*user_id),
                        ),
                    ))
                    .join(Some(
                        Join::left_lateral(
                            "user_permissions",
                            "pin_associated_id",
                            "resource_id",
                        )
                        .columns(Vec::<&str>::new())
                        .filter(col("user_id").table("user_permissions").eq(*user_id))
                        .filter(
                            col("permission")
                                .table("user_permissions")
                                .eq("projects:read"),
                        )
                        .limit(1),
                    ))
                    .filter_group(or(&[
                        col("project_association_id")
                            .table("project_associations")
                            .is_not_null(),
                        col("permission_id")
                            .table("user_permissions")
                            .is_not_null(),
                    ]));
            }
        }
    }

    let pins = select.fetch_all::<JsonRow>().await?;

    Ok(HttpResponse::Ok().json(pins))
}

#[derive(Deserialize)]
struct AddPinBody {
    associated_id: Uuid,
    pin_type: PinType,
}

#[post("create")]
pub async fn create_pin(
    app_data: Data<AppState>,
    user_id: UserId,
    body: web::Json<AddPinBody>,
) -> Result<HttpResponse, LateriteApiError> {
    match pins::create_pin(&app_data, body.associated_id, body.pin_type, *user_id).await {
        Ok(pin_id) => Ok(HttpResponse::Ok().json(json!({"pin_id": pin_id}))),
        Err(e) if e.error == "project-not-found" => Ok(HttpResponse::NotFound().json(e)),
        Err(e) => Err(e.into()),
    }
}

#[patch("{pin_id}/set-order")]
pub async fn set_pin_order(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<pins::SetPinOrderData>,
    path: web::Path<i32>,
) -> Result<HttpResponse, LateriteApiError> {
    let pin_id = path.into_inner();

    Ok(match pins::set_pin_order(&state, pin_id, &user_id, &body).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "row-not-found" {
                return Ok(HttpResponse::NotFound().json(LateriteError {
                    message: format!("Pin with ID '{pin_id}' does not exist"),
                    error: "pin-not-found".to_string(),
                }));
            }

            e.error_response()
        }
    })
}

#[delete("{pin_id}")]
pub async fn delete_pin(
    state: Data<AppState>,
    user_id: UserId,
    path: web::Path<i32>,
) -> Result<HttpResponse, LateriteApiError> {
    Ok(match pins::delete_pin(&state, path.into_inner(), &user_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "pin-not-found" => HttpResponse::NotFound().json(e),
            _ => e.error_response(),
        },
    })
}
