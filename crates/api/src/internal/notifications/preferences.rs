// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{
    get, put,
    web::{self, Data},
    HttpRequest, HttpResponse,
};

use crate::{error::ErrorResponse, web_auth::get_user_id};
use laterite_core::{
    entities::notifications::{
        list_user_notification_preferences, update_user_notification_preferences,
        NotificationPreferenceUpdate,
    },
    AppState,
};

#[get("preferences")]
pub async fn get_preferences(state: Data<AppState>, req: HttpRequest) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match list_user_notification_preferences(&state, &user_id).await {
        Ok(preferences) => HttpResponse::Ok().json(preferences),
        Err(e) => e.error_response(),
    }
}

#[put("preferences")]
pub async fn update_preferences(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<Vec<NotificationPreferenceUpdate>>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match update_user_notification_preferences(&state, &user_id, &body).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) if e.error == "invalid-notification-preference" => {
            HttpResponse::BadRequest().json(e)
        }
        Err(e) => e.error_response(),
    }
}
