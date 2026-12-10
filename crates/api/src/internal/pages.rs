// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::{ErrorResponse, LateriteApiError};
use crate::web_auth::get_user_id;
use actix_web::{
    delete, get, patch, post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::database::tables::{Pages, Table};
use laterite_core::{
    database::{
        query::{col, Select},
        query_v1::JsonRow,
    },
    entities::pages::{self, ensure_page_permission},
    entities::projects::is_project_collaborator,
    request::params::Columns,
    risk::{RiskEvent, RiskEventType},
    utils::error::LateriteError,
    AppState,
};

pub fn pages_router() -> Scope {
    web::scope("/pages")
        .service(get_pages)
        .service(create_page)
        .service(page_router())
}

fn page_router() -> Scope {
    web::scope("{page_id}")
        .service(update_page)
        .service(set_page_order)
        .service(delete_page)
}

#[derive(Deserialize)]
struct PageParams {
    page_id: Uuid,
}

#[derive(Deserialize)]
struct PagesQuery {
    association_type: String,
    associated_id: Uuid,
    search: Option<String>,
    columns: Columns,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[derive(Deserialize)]
struct CreatePageBody {
    association_type: String,
    associated_id: Uuid,

    #[serde(flatten)]
    data: pages::CreatePageData,
}

#[get("")]
pub async fn get_pages(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<PagesQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    let allowed = match query.association_type.as_str() {
        "project" => match is_project_collaborator(&state, query.associated_id, user_id).await {
            Ok(is_collaborator) => is_collaborator,
            Err(e) => return Ok(e.error_response()),
        },
        "user" => query.associated_id == user_id,
        _ => false,
    };

    if !allowed {
        RiskEvent {
            event_type: RiskEventType::AccessDenied,
            user_id: Some(user_id),
            ip: None,
            resource_id: Some(query.associated_id),
            meta: None,
        }
        .record(&state)
        .await;

        return Ok(LateriteError {
            message: "You do not have permission to access this resource".to_string(),
            error: "insufficient-permissions".to_string(),
        }
        .error_response());
    }

    let columns = query.columns.checked(Pages::COLUMNS)?;

    let pattern = format!("%{}%", query.search.clone().unwrap_or_default());

    Ok(match Select::new("pages", &state)
        .columns(columns)
        .limit(query.limit)
        .offset(query.offset)
        .filter(col("page_association_type").eq(query.association_type.clone()))
        .filter(col("page_associated_id").eq(query.associated_id))
        .filter(col("page_title").ilike(pattern))
        .order_by(vec!["page_order_key".to_string()])
        .collate("C".to_string())
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => e.error_response(),
    })
}

#[post("create")]
pub async fn create_page(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<CreatePageBody>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match pages::create_page(
        &state,
        &body.association_type,
        &body.associated_id,
        &body.data,
        &user_id,
    )
    .await
    {
        Ok(page_id) => HttpResponse::Ok().json(json!({"page_id": page_id})),
        Err(e) => e.error_response(),
    }
}

#[put("update")]
pub async fn update_page(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<pages::UpdatePageData>,
    path: web::Path<PageParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match pages::update_page(&state, &path.page_id, &user_id, &body).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "row-not-found" {
                return HttpResponse::NotFound().json(LateriteError {
                    message: format!("Page with ID '{}' does not exist", path.page_id),
                    error: "page-not-found".to_string(),
                });
            }

            e.error_response()
        }
    }
}

#[patch("set-order")]
pub async fn set_page_order(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<pages::SetPageOrderData>,
    path: web::Path<PageParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match pages::set_page_order(&state, &path.page_id, &user_id, &body).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "row-not-found" {
                return HttpResponse::NotFound().json(LateriteError {
                    message: format!("Page with ID '{}' does not exist", path.page_id),
                    error: "page-not-found".to_string(),
                });
            }

            e.error_response()
        }
    }
}

#[delete("")]
pub async fn delete_page(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<PageParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match pages::delete_page(&state, &path.page_id, &user_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "row-not-found" {
                return HttpResponse::NotFound().json(LateriteError {
                    message: format!("Page with ID '{}' does not exist", path.page_id),
                    error: "page-not-found".to_string(),
                });
            }

            e.error_response()
        }
    }
}
