// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{
    patch,
    web::{self, Data},
    HttpRequest, HttpResponse,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{error::ErrorResponse, web_auth::get_user_id};
use laterite_core::{entities::notifications::mark_delivery_read, AppState};

#[derive(Deserialize)]
struct DeliveryParams {
    delivery_id: Uuid,
}

#[patch("delivery/{delivery_id}/read")]
pub async fn mark_notification_read(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<DeliveryParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match mark_delivery_read(&state, user_id, path.delivery_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) if e.error == "notification-not-found" => HttpResponse::NotFound().json(e),
        Err(e) => e.error_response(),
    }
}
