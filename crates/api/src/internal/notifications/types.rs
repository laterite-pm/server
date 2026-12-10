// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{get, web::Data, HttpRequest, HttpResponse};
use laterite_core::{entities::notifications::NotificationType, AppState};

use crate::{error::LateriteApiError, web_auth::get_user_id};

#[get("/types")]
pub async fn get_notification_types(
    state: Data<AppState>,
    req: HttpRequest,
) -> Result<HttpResponse, LateriteApiError> {
    get_user_id(&state, &req)?;

    Ok(HttpResponse::Ok().json(NotificationType::ALL))
}
