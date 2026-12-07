// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{get, web::Data, HttpRequest, HttpResponse};
use laterite_core::{entities::notifications::NotificationType, AppState};

use crate::web_auth::get_user_id;

#[get("/types")]
pub async fn get_notification_types(state: Data<AppState>, req: HttpRequest) -> HttpResponse {
    if let Err(response) = get_user_id(&state, &req) {
        return response;
    }

    HttpResponse::Ok().json(NotificationType::ALL)
}
