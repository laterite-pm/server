// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::LateriteApiError, web_auth::get_user_id};
use actix_web::{
    patch, post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};

use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::{
    entities::tasks::{ensure_section_access, sections, TaskSection},
    AppState,
};

pub fn task_section_router() -> Scope {
    web::scope("{section_id}")
        .service(update_task_section)
        .service(set_task_section_order)
}

pub fn task_sections_router() -> Scope {
    web::scope("sections")
        .service(create_task_section)
        .service(task_section_router())
}

#[derive(Deserialize)]
struct TaskSectionIdPath {
    section_id: Uuid,
}

#[put("update")]
pub async fn update_task_section(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<TaskSection>,
    path: web::Path<TaskSectionIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    match sections::update_task_section(&state, &path.section_id, &user_id, &body).await {
        Ok(_) => Ok(HttpResponse::NoContent().finish()),
        Err(e) if e.error == "task-section-not-found" => Ok(HttpResponse::NotFound().json(e)),
        Err(e) if matches!(e.error.as_str(), "empty-body" | "invalid-json-body") => {
            Ok(HttpResponse::BadRequest().json(e))
        }
        Err(e) => Err(e.into()),
    }
}

#[post("create")]
pub async fn create_task_section(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<sections::CreateTaskSectionData>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    ensure_section_access(&state, body.section_associated_id, user_id).await?;

    let section_id = sections::create_task_section(&state, &body, true, &user_id).await?;

    Ok(HttpResponse::Ok().json(json!({"section_id": section_id})))
}

#[patch("set-order")]
pub async fn set_task_section_order(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<sections::SetTaskSectionOrderData>,
    path: web::Path<TaskSectionIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    match sections::set_task_section_order(&state, &path.section_id, &user_id, &body).await {
        Ok(_) => Ok(HttpResponse::NoContent().finish()),
        Err(e) if e.error == "task-section-not-found" => Ok(HttpResponse::NotFound().json(e)),
        Err(e) => Err(e.into()),
    }
}
