// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::web_auth::get_user_id;
use actix_web::{
    post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::{
    database::{ query::{Join, Select}, query_v1::JsonRow, },
    entities::planner::{ create_planner_event, update_planner_event, CreatePlannerEventData, PlannerEvent, },
    request::body::QueryBody,
    AppState,
};

pub fn planner_router() -> Scope {
    web::scope("/planner/events")
        .service(query_events)
        .service(create_event)
        .service(event_router())
}

pub fn event_router() -> Scope {
    web::scope("{event_id}").service(update_event)
}

#[derive(Deserialize)]
struct EventIdPath {
    event_id: Uuid,
}

#[post("query")]
pub async fn query_events(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<QueryBody>,
) -> HttpResponse {
    // Maybe use later for user that only have permissions to see their own projects
    let _user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match Select::new("event_associations", &state)
        .column("event_association_id")
        .limit(body.limit)
        .join(Some(
            Join::left("planner_events", "event_association_event_id", "event_id")
                .columns(body.columns.clone())
                .filters(body.filters.clone()),
        ))
        .joins(body.joins.clone())
        .offset(body.offset)
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}

#[post("create")]
pub async fn create_event(
    app_data: Data<AppState>,
    req: HttpRequest,
    body: web::Json<CreatePlannerEventData>,
) -> HttpResponse {
    let user_id = match get_user_id(&app_data, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match create_planner_event(&app_data, &body, user_id).await {
        Ok(v) => HttpResponse::Ok().json(json!({"event_id": v})),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}

#[put("update")]
pub async fn update_event(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<PlannerEvent>,
    path: web::Path<EventIdPath>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match update_planner_event(&state, &path.event_id, &user_id, &body).await {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}
