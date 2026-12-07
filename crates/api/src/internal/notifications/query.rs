// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{
    get,
    web::{self, Data},
    HttpRequest, HttpResponse,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{error::ErrorResponse, web_auth::get_user_id};
use laterite_core::{
    database::query_v1::JsonRow,
    entities::notifications::{get_delivery, unread_delivery_count, user_deliveries_select},
    AppState,
};

#[derive(Deserialize)]
struct NotificationsQuery {
    limit: Option<u32>,
    offset: Option<u32>,
}

#[get("")]
pub async fn get_notifications(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<NotificationsQuery>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match user_deliveries_select(&state, user_id)
        .limit(query.limit)
        .offset(query.offset)
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => e.error_response(),
    }
}

#[get("unread-count")]
pub async fn get_unread_count(state: Data<AppState>, req: HttpRequest) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match unread_delivery_count(&state, user_id).await {
        Ok(count) => HttpResponse::Ok().json(json!({ "count": count })),
        Err(e) => e.error_response(),
    }
}

#[derive(Deserialize)]
struct DeliveryParams {
    delivery_id: Uuid,
}

#[get("delivery/{delivery_id}")]
pub async fn get_notification_delivery(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<DeliveryParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match get_delivery(&state, user_id, path.delivery_id).await {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) if e.error == "notification-not-found" => HttpResponse::NotFound().json(e),
        Err(e) => e.error_response(),
    }
}
