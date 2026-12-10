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
struct ProjectParams {
    project_id: Uuid,
}

#[get("projects/{project_id}")]
pub async fn export_project(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<ProjectParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    let actor = match Actor::user(user_id) {
        Ok(v) => v,
        Err(e) => return Ok(e.error_response()),
    };

    Ok(match export::export_project(&state, path.project_id, actor).await {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => {
            if e.error == "project-not-found" {
                return Ok(HttpResponse::NotFound().json(e));
            }

            e.error_response()
        }
    })
}
