// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::web_auth::get_user_id;
use actix_web::{
    get,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};

mod themes;

use laterite_core::AppState;
use serde_json::json;
use themes::themes_router;

pub fn config_router() -> Scope {
    web::scope("config")
        .service(themes_router())
        .service(get_config)
}

#[get("")]
pub async fn get_config(state: Data<AppState>, req: HttpRequest) -> HttpResponse {
    if let Err(e) = get_user_id(&state, &req) {
        return e;
    }

    HttpResponse::Ok().json(json!({
        "projects": {
            "allow_public_projects": state.config.projects.allow_public_projects,
            "trash_retention_days": state.config.projects.trash_retention_days,
        }
    }))
}
