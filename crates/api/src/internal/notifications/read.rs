// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{
    patch,
    web::{self, Data},
    HttpResponse,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::UserId};
use laterite_core::{entities::notifications::mark_delivery_read, AppState};

#[derive(Deserialize)]
struct DeliveryParams {
    delivery_id: Uuid,
}

#[patch("delivery/{delivery_id}/read")]
pub async fn mark_notification_read(
    state: Data<AppState>,
    user_id: UserId,
    path: web::Path<DeliveryParams>,
) -> Result<HttpResponse, LateriteApiError> {
    Ok(match mark_delivery_read(&state, *user_id, path.delivery_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) if e.error == "notification-not-found" => HttpResponse::NotFound().json(e),
        Err(e) => e.error_response(),
    })
}
