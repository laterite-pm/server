// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{get, HttpResponse};
use laterite_core::entities::notifications::NotificationType;

use crate::{error::LateriteApiError, web_auth::UserId};

#[get("/types")]
pub async fn get_notification_types(_user_id: UserId) -> Result<HttpResponse, LateriteApiError> {
    Ok(HttpResponse::Ok().json(NotificationType::ALL))
}
