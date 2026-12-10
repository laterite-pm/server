// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::get_user_id};
use actix_web::{
    get,
    web::{self, Data},
    HttpRequest, HttpResponse,
};
use serde::Deserialize;
use uuid::Uuid;

use laterite_core::{actor::Actor, export, AppState};

#[derive(Deserialize)]
struct TaskParams {
    task_id: Uuid,
}

#[derive(Deserialize)]
struct TaskQuery {
    associated_id: Uuid,
}

#[get("tasks/{task_id}")]
pub async fn export_task(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<TaskParams>,
    query: web::Query<TaskQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    let actor = match Actor::user(user_id) {
        Ok(v) => v,
        Err(e) => return Ok(e.error_response()),
    };

    Ok(match export::export_task(&state, path.task_id, query.associated_id, actor).await {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => {
            if matches!(
                e.error.as_str(),
                "task-not-found" | "task-association-not-found"
            ) {
                return Ok(HttpResponse::NotFound().json(e));
            }

            e.error_response()
        }
    })
}
