// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::ErrorResponse, web_auth::get_user_id};
use actix_web::{
    post,
    web::{self, Data},
    HttpRequest, HttpResponse,
};
use serde::Deserialize;
use serde_json::json;

use laterite_core::{
    actor::Actor,
    import::{self, ProjectImport},
    AppState,
};

#[derive(Deserialize)]
struct ImportProjectBody {
    name: String,
    data: ProjectImport,
}

#[post("projects")]
pub async fn import_project(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<ImportProjectBody>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let actor = match Actor::user(user_id) {
        Ok(v) => v,
        Err(e) => return e.error_response(),
    };

    let body = body.into_inner();

    match import::import_project(&state, body.data, body.name, actor).await {
        Ok(project_id) => HttpResponse::Ok().json(json!({"project_id": project_id})),
        Err(e) => {
            if matches!(
                e.error.as_str(),
                "unsupported-format-version" | "missing-project-name" | "invalid-field-config"
            ) {
                return HttpResponse::BadRequest().json(e);
            }

            e.error_response()
        }
    }
}
