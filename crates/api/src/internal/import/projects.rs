// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::UserId};
use actix_web::{
    post,
    web::{self, Data},
    HttpResponse,
};
use serde::Deserialize;
use serde_json::json;

use laterite_core::{
    actor::Actor,
    export::Schedule,
    import::{self, ProjectImport},
    AppState,
};

#[derive(Deserialize)]
struct ImportProjectBody {
    name: String,
    /// Only needed for a document with relative dates.
    schedule: Option<Schedule>,
    data: ProjectImport,
}

#[post("projects")]
pub async fn import_project(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<ImportProjectBody>,
) -> Result<HttpResponse, LateriteApiError> {
    let actor = match Actor::user(*user_id) {
        Ok(v) => v,
        Err(e) => return Ok(e.error_response()),
    };

    let body = body.into_inner();

    Ok(match import::import_project(&state, body.data, body.name, body.schedule, actor).await {
        Ok(project_id) => HttpResponse::Ok().json(json!({"project_id": project_id})),
        Err(e) => {
            if matches!(
                e.error.as_str(),
                "unsupported-format-version"
                    | "missing-project-name"
                    | "invalid-field-config"
                    | "missing-start-date"
                    | "invalid-relative-date"
            ) {
                return Ok(HttpResponse::BadRequest().json(e));
            }

            e.error_response()
        }
    })
}
