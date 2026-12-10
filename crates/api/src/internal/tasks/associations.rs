// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::get_user_id};
use actix_web::{
    get, post,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use uuid::Uuid;

use laterite_core::{
    database::{query::{col, Select}, query_v1::JsonRow},
    entities::tasks, AppState,
};

pub fn task_associations_router() -> Scope {
    return web::scope("associations")
        .service(create_task_association)
        .service(get_task_project_associations);
}

#[derive(Deserialize)]
struct CreateTaskAssociationParams {
    task_id: Uuid,
}

#[get("projects")]
pub async fn get_task_project_associations(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<CreateTaskAssociationParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    if let Err(e) = tasks::ensure_task_access(&state, Some(path.task_id), user_id).await {
        return Ok(e.error_response());
    }

    Ok(match Select::new("task_associations", &state)
        .columns(["task_association_associated_id"])
        .filter(col("task_association_task_id").eq(path.task_id))
        .filter(col("task_association_type").eq("project"))
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(associations) => HttpResponse::Ok().json(associations),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
}

#[derive(Deserialize)]
struct CreateTaskAssociationBody {
    pub task_association_associated_id: Uuid,
    pub task_association_order_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_association_section_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_association_type: Option<String>,
}

#[post("create")]
pub async fn create_task_association(
    app_data: Data<AppState>,
    req: HttpRequest,
    body: web::Json<CreateTaskAssociationBody>,
    path: web::Path<CreateTaskAssociationParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&app_data, &req)?;

    match tasks::link_task(
        &app_data,
        &user_id,
        &tasks::CreateTaskAssociationData {
            task_association_associated_id: body.task_association_associated_id.clone(),
            task_association_task_id: path.task_id.clone(),
            task_association_order_key: body.task_association_order_key.clone(),
            task_association_section_id: body.task_association_section_id,
            task_association_type: body.task_association_type.clone(),
        },
    )
    .await
    {
        Ok(()) => return Ok(HttpResponse::NoContent().finish()),
        Err(e) => match e.error.as_str() {
            "task-not-found" | "project-not-found" => return Ok(HttpResponse::NotFound().json(e)),
            "task-cycle" | "duplicate-association" => return Ok(HttpResponse::Conflict().json(e)),
            "invalid-order" | "invalid-association-type" => {
                return Ok(HttpResponse::BadRequest().json(e))
            }
            _ => return Ok(e.error_response()),
        },
    };
}
