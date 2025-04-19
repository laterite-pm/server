// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::ErrorResponse;
use crate::web_auth::get_user_id;
use actix_web::{
    delete, get, post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::{
    database::{
        query::{col, Select},
        query_v1::JsonRow,
    },
    entities::status::{self, StatusType},
    entities::users::ensure_permissions,
    request::params::CommaSeparated,
    utils::error::LateriteError,
    AppState,
};

pub fn statuses_router() -> Scope {
    web::scope("/statuses")
        .service(get_statuses)
        .service(create_status)
        .service(status_router())
}

fn status_router() -> Scope {
    web::scope("{status_id}")
        .service(update_status)
        .service(delete_status)
}

#[derive(Deserialize)]
struct StatusParams {
    status_id: Uuid,
}

#[derive(Deserialize)]
struct StatusesQuery {
    status_type: StatusType,
    association_type: String,
    associated_id: Uuid,
    search: Option<String>,
    columns: CommaSeparated,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[derive(Deserialize)]
struct CreateStatusBody {
    status_type: StatusType,
    association_type: String,
    associated_id: Uuid,

    #[serde(flatten)]
    data: status::CreateStatusData,
}

#[get("")]
pub async fn get_statuses(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<StatusesQuery>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    if let Err(e) =
        ensure_permissions(user_id, &[query.associated_id], &["fields:read"], &state).await
    {
        return e.error_response();
    }

    let pattern = format!("%{}%", query.search.clone().unwrap_or_default());

    let select = Select::new("status", &state)
        .columns(query.columns.to_vec())
        .limit(query.limit)
        .offset(query.offset)
        .filter(col("status_type").eq(query.status_type.as_str()))
        .filter(col("status_name").ilike(pattern))
        .filter(col("status_association_type").eq(query.association_type.clone()))
        .filter(col("status_associated_id").eq(query.associated_id))
        .order_by(vec!["status_id".to_string()]);

    match select.fetch_all::<JsonRow>().await {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => e.error_response(),
    }
}

#[post("create")]
pub async fn create_status(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<CreateStatusBody>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match status::create_status(
        &state,
        body.status_type.clone(),
        &body.association_type,
        &body.associated_id,
        &body.data,
        true,
        &user_id,
    )
    .await
    {
        Ok(status_id) => HttpResponse::Ok().json(json!({"status_id": status_id})),
        Err(e) => e.error_response(),
    }
}

#[put("update")]
pub async fn update_status(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<status::Status>,
    path: web::Path<StatusParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match status::update_status(&state, &path.status_id, &user_id, &body).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "row-not-found" {
                return HttpResponse::NotFound().json(LateriteError {
                    message: format!("Status with ID '{}' does not exist", path.status_id),
                    error: "status-not-found".to_string(),
                });
            }

            e.error_response()
        }
    }
}

#[delete("")]
pub async fn delete_status(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<StatusParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match status::delete_status(&state, &path.status_id, &user_id, true).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "row-not-found" {
                return HttpResponse::NotFound().json(LateriteError {
                    message: format!("Status with ID '{}' does not exist", path.status_id),
                    error: "status-not-found".to_string(),
                });
            }

            e.error_response()
        }
    }
}
