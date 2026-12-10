// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::get_user_id};
use actix_web::{
    post,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use uuid::Uuid;

use laterite_core::database::tables::{Table, UserProfiles};
use laterite_core::{
    database::{ query::{and, col, Join, Select}, },
    request::params::Columns,
    entities::tasks,
    entities::users::UserRow,
    utils::error::LateriteError,
    AppState,
};

pub fn task_assignee_router() -> Scope {
    web::scope("assignee")
        .service(query_task_assignee)
        .service(create_task_assignee)
}

#[derive(Deserialize)]
struct QueryTaskCollaboratorsParams {
    task_id: Uuid,
}

#[derive(Deserialize)]
struct AssigneeQuery {
    columns: Columns,
}

#[post("query")]
pub async fn query_task_assignee(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<AssigneeQuery>,
    path: web::Path<QueryTaskCollaboratorsParams>,
) -> Result<HttpResponse, LateriteApiError> {
    // Maybe use later for user that only have permissions to see their own projects
    let _user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    let columns = body.columns.checked(UserProfiles::COLUMNS)?;

    Ok(match Select::new("users", &state)
        .columns(columns)
        .filter_group(and(&[
            col("task_association_task_id").eq(path.task_id),
            col("task_association_type").eq("assignee"),
        ]))
        .join(Some(Join::left(
            "task_associations",
            "user_id",
            "task_association_associated_id",
        )))
        .fetch_one::<UserRow>()
        .await
    {
        Ok(a) => HttpResponse::Ok().json(a),
        Err(e) => {
            if e.error == "row-not-found" {
                return Ok(HttpResponse::NotFound().json(LateriteError {
                    message: format!("No assignee found for task with id '{}'", path.task_id),
                    error: "assignee-not-found".to_string(),
                }));
            }

            HttpResponse::InternalServerError().json(e)
        }
    })
}

#[derive(Deserialize)]
struct SetTaskAssigneeParams {
    task_id: Uuid,
}

#[derive(Deserialize)]
struct SetTaskAssigneeBody {
    user_id: Uuid,
}

#[post("set")]
pub async fn create_task_assignee(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<SetTaskAssigneeBody>,
    path: web::Path<SetTaskAssigneeParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match tasks::set_task_assignee(&state, &path.task_id, &user_id, &body.user_id).await {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "task-not-found" {
                return HttpResponse::NotFound().json(e);
            }

            println!("{}", e);
            e.error_response()
        }
    }
}
