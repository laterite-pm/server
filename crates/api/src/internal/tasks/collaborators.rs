// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashSet;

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
        query::{col, Select},
        query_v1::JsonRow,
    },
    request::params::Columns,
    entities::tasks::{self, ensure_task_access},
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

    ensure_task_access(&state, Some(path.task_id), user_id).await?;

    let columns = query.columns.checked(UserProfiles::COLUMNS)?;
    let include_user_id = columns.iter().any(|c| c == "user_id");
    let mut select_columns = columns;
    if !include_user_id {
        select_columns.push("user_id".to_string());
    }

    let mut task_ids = tasks::get_task_ancestor_ids(&state, path.task_id).await?;
    task_ids.push(path.task_id);

    let associations = Select::new("task_associations", &state)
        .columns(["task_association_task_id", "task_association_associated_id"])
        .filter(col("task_association_task_id").in_values(&task_ids))
        .filter(col("task_association_type").eq("user"))
        .limit(100_000)
        .fetch_all::<(Uuid, Uuid)>()
        .await?;

    if associations.is_empty() {
        return Ok(HttpResponse::Ok().json(json!([])));
    }

    let mut direct_ids = HashSet::new();
    let mut all_ids = Vec::new();
    let mut seen = HashSet::new();

    for (assoc_task_id, assoc_user_id) in associations {
        if assoc_task_id == path.task_id {
            direct_ids.insert(assoc_user_id);
        }
        if seen.insert(assoc_user_id) {
            all_ids.push(assoc_user_id);
        }
    }

    let mut rows = Select::new("users", &state)
        .columns(select_columns)
        .filter(col("user_id").in_values(&all_ids))
        .limit(100_000)
        .fetch_all::<JsonRow>()
        .await?;

    for row in &mut rows {
        if let Some(obj) = row.0.as_object_mut() {
            let inherited = obj
                .get("user_id")
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok())
                .is_some_and(|id| !direct_ids.contains(&id));

            obj.insert("inherited".to_string(), json!(inherited));

            if !include_user_id {
                obj.remove("user_id");
            }
        }
    }

    Ok(HttpResponse::Ok().json(rows))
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
