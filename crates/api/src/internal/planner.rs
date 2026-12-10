// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::LateriteApiError, web_auth::get_user_id};
use actix_web::{
    post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::database::tables::{PlannerEvents, Table};
use laterite_core::{
    database::{ query::{col, Join, Select}, query_v1::JsonRow, },
    entities::planner::{ create_planner_event, update_planner_event, CreatePlannerEventData, PlannerEvent, },
    request::params::Columns,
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

#[derive(Deserialize)]
struct EventsQuery {
    columns: Columns,
    /// Keeps the events that end at or after this moment.
    from: Option<DateTime<Utc>>,
    /// Keeps the events that start at or before this moment.
    to: Option<DateTime<Utc>>,
    limit: Option<u32>,
    offset: Option<u32>,
}

/// An event planned for a task comes with the `task_id` and `task_name` of
/// that task.
#[post("query")]
pub async fn query_events(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<EventsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    // Maybe use later for user that only have permissions to see their own projects
    let _user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    let columns = body.columns.checked(PlannerEvents::COLUMNS)?;

    let mut select = Select::new("event_associations", &state)
        .column("event_association_id")
        .limit(body.limit)
        .offset(body.offset)
        .join(Some(
            Join::left("planner_events", "event_association_event_id", "event_id").columns(columns),
        ))
        .join(Some(
            Join::left("tasks", "event_resource_id", "task_id")
                .from_table("planner_events")
                .columns(["task_id", "task_name"])
                .filter(
                    col("event_resource_type")
                        .table("planner_events")
                        .eq("task"),
                ),
        ));

    if let Some(from) = body.from {
        select = select.filter(col("event_end").table("planner_events").gte(from));
    }
    if let Some(to) = body.to {
        select = select.filter(col("event_start").table("planner_events").lte(to));
    }

    Ok(match select.fetch_all::<JsonRow>().await {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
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
