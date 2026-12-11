// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::{ErrorResponse, LateriteApiError};
use crate::web_auth::get_user_id;
use actix_web::{
    delete, get, post,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::database::tables::{Table, UserProfiles};
use laterite_core::{
    database::{
        query::{and, col, Select},
        query_v1::JsonRow,
    },
    request::params::Columns,
    entities::tasks::{self, ensure_task_access},
    utils::error::LateriteError,
    AppState,
};

pub fn task_collaborators_router() -> Scope {
    web::scope("collaborators")
        .service(get_task_collaborators)
        .service(create_task_collaborators)
        .service(delete_task_collaborators)
}

#[derive(Deserialize)]
struct TaskCollaboratorsParams {
    task_id: Uuid,
}

#[derive(Deserialize)]
struct TaskCollaboratorsQuery {
    columns: Columns,
}

#[get("")]
pub async fn get_task_collaborators(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<TaskCollaboratorsQuery>,
    path: web::Path<TaskCollaboratorsParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    if let Err(e) = ensure_task_access(&state, Some(path.task_id), user_id).await {
        return Ok(e.error_response());
    }

    let columns = query.columns.checked(UserProfiles::COLUMNS)?;

    let collaborators = match Select::new("task_associations", &state)
        .columns(vec!["task_association_associated_id"])
        .filter_group(and(&[
            col("task_association_task_id").eq(path.task_id),
            col("task_association_type").eq("user"),
        ]))
        .fetch_all::<tasks::Task>()
        .await
    {
        Ok(a) => {
            let mut columns: Vec<Uuid> = Vec::new();
            for association in a {
                if let Some(associated_id) = association.task_association_associated_id {
                    columns.push(associated_id);
                }
            }

            columns
        }
        Err(e) => {
            if e.error == "row-not-found" {
                return Ok(HttpResponse::NotFound().json(LateriteError {
                    message: format!("No collaborators found for task with id '{}'", path.task_id),
                    error: "project-not-found".to_string(),
                }));
            }

            return Ok(HttpResponse::InternalServerError().json(e));
        }
    };

    if collaborators.is_empty() {
        return Ok(HttpResponse::Ok().json(json!([])));
    }

    Ok(match Select::new("users", &state)
        .columns(columns)
        .filter(col("user_id").in_values(&collaborators))
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => {
            if e.error == "row-not-found" {
                return Ok(HttpResponse::NotFound().json(LateriteError {
                    message: format!("No collaborators found for task with id '{}'", path.task_id),
                    error: "project-not-found".to_string(),
                }));
            }

            HttpResponse::InternalServerError().json(e)
        }
    })
}

#[derive(Deserialize)]
struct CreateTaskCollaboratorsParams {
    task_id: Uuid,
}

#[derive(Deserialize)]
struct CreateTaskCollaboratorsData {
    user_ids: Vec<Uuid>,
}

#[post("create")]
pub async fn create_task_collaborators(
    app_data: Data<AppState>,
    req: HttpRequest,
    body: web::Json<CreateTaskCollaboratorsData>,
    path: web::Path<CreateTaskCollaboratorsParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&app_data, &req)?;

    Ok(match tasks::TaskCollaborators::new(path.task_id, user_id, body.user_ids.clone())
        .activity_log()
        .ensure_permission()
        .create(&app_data)
        .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "task-not-found" {
                return Ok(HttpResponse::NotFound().json(e));
            }

            e.error_response()
        }
    })
}

#[derive(Deserialize)]
struct DeleteTaskCollaboratorsParams {
    task_id: Uuid,
}

#[derive(Deserialize)]
struct DeleteTaskCollaboratorsData {
    user_ids: Vec<Uuid>,
}

#[delete("")]
pub async fn delete_task_collaborators(
    app_data: Data<AppState>,
    req: HttpRequest,
    body: web::Json<DeleteTaskCollaboratorsData>,
    path: web::Path<DeleteTaskCollaboratorsParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&app_data, &req)?;

    Ok(match tasks::delete_task_collaborators(&app_data, &path.task_id, &user_id, &body.user_ids).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "task-not-found" {
                return Ok(HttpResponse::NotFound().json(e));
            }

            if e.error == "collaborator-is-assignee" {
                return Ok(HttpResponse::Conflict().json(e));
            }

            e.error_response()
        }
    })
}
