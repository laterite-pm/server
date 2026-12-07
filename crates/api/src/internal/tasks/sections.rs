// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::web_auth::get_user_id;
use actix_web::{
    patch, post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};

use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::{
    entities::tasks::{self, sections, TaskSection},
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
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match sections::update_task_section(&state, &path.section_id, &user_id, &body).await {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}

#[post("create")]
pub async fn create_task_section(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<sections::CreateTaskSectionData>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match sections::create_task_section(&state, &body, true, &user_id).await {
        Ok(task_id) => HttpResponse::Ok().json(json!({"section_id": task_id})),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}

#[patch("set-order")]
pub async fn set_task_section_order(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<tasks::sections::SetTaskSectionOrderData>,
    path: web::Path<TaskSectionIdPath>,
) -> HttpResponse {
    match get_user_id(&state, &req) {
        Ok(_) => (),
        Err(e) => return e,
    };

    match tasks::sections::set_task_section_order(&state, &path.section_id, &body).await {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}
