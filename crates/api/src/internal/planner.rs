// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::LateriteApiError, web_auth::UserId};
use actix_web::{
    delete, get, post, put,
    http::StatusCode,
    web::{self, Data},
    HttpResponse, Scope,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{hash_map::Entry, HashMap};
use uuid::Uuid;

use laterite_core::database::tables::{PlannerEvents, Table};
use laterite_core::{
    database::{ query::{col, Join, Select}, query_v1::JsonRow, },
    entities::planner::{
        create_planner_events, get_managed_planners, get_planner_managers, share_planner,
        stop_sharing_planner, update_planner_event, CreatePlannerEventData, PlannerEvent,
    },
    entities::tasks::can_access_task,
    request::params::Columns,
    utils::error::LateriteError,
    AppState,
};

pub fn planner_router() -> Scope {
    web::scope("/planner")
        .service(
            web::scope("events")
                .service(query_events)
                .service(create_event)
                .service(event_router()),
        )
        .service(
            web::scope("share")
                .service(share)
                .service(stop_sharing)
                .service(list_managers),
        )
        .service(web::scope("shared").service(list_managed))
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

/// The events on the caller's planner. An event planned for a task comes with
/// the `task_id` and `task_name` of that task, unless the caller may not open
/// it.
#[post("query")]
pub async fn query_events(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<EventsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let columns = body.columns.checked(PlannerEvents::COLUMNS)?;

    let mut select = Select::new("event_associations", &state)
        .column("event_association_id")
        .filter(col("event_association_type").eq("user"))
        .filter(col("event_association_associated_id").eq(*user_id))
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

    let mut events = select.fetch_all::<JsonRow>().await?;

    // A linked task is only shown when the caller may open it
    let mut openable: HashMap<Uuid, bool> = HashMap::new();
    for event in &mut events {
        let Some(task_id) = event.0["task_id"].as_str().and_then(|id| Uuid::parse_str(id).ok())
        else {
            continue;
        };

        let may_open = match openable.entry(task_id) {
            Entry::Occupied(may_open) => *may_open.get(),
            Entry::Vacant(may_open) => {
                let accessible = can_access_task(&state, task_id, *user_id).await?;
                may_open.insert(accessible);
                accessible
            }
        };

        if !may_open {
            if let Some(event) = event.0.as_object_mut() {
                event["task_id"] = Value::Null;
                event["task_name"] = Value::Null;
            }
        }
    }

    Ok(HttpResponse::Ok().json(events))
}

#[post("create")]
pub async fn create_event(
    app_data: Data<AppState>,
    user_id: UserId,
    body: web::Json<CreatePlannerEventData>,
) -> Result<HttpResponse, LateriteApiError> {
    match create_planner_events(&app_data, &[body.into_inner()], *user_id).await {
        Ok(event_ids) => Ok(HttpResponse::Ok().json(json!({"event_id": event_ids[0]}))),
        Err(e) if matches!(e.error.as_str(), "task-not-found" | "user-not-found") => {
            Ok(HttpResponse::NotFound().json(e))
        }
        Err(e)
            if matches!(
                e.error.as_str(),
                "incomplete-resource-link"
                    | "invalid-resource-type"
                    | "invalid-association-type"
                    | "missing-associated-id"
            ) =>
        {
            Ok(HttpResponse::BadRequest().json(e))
        }
        Err(e) => Err(e.into()),
    }
}

#[put("update")]
pub async fn update_event(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<PlannerEvent>,
    path: web::Path<EventIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    match update_planner_event(&state, &path.event_id, &user_id, &body).await {
        Ok(_) => Ok(HttpResponse::NoContent().finish()),
        Err(e) if e.error == "event-not-found" => Ok(HttpResponse::NotFound().json(e)),
        Err(e)
            if matches!(
                e.error.as_str(),
                "invalid-datetime" | "empty-body" | "invalid-json-body"
            ) =>
        {
            Ok(HttpResponse::BadRequest().json(e))
        }
        Err(e) => Err(e.into()),
    }
}

#[derive(Deserialize)]
struct ShareBody {
    user_id: Uuid,
}

#[post("")]
pub async fn share(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<ShareBody>,
) -> Result<HttpResponse, LateriteApiError> {
    if body.user_id == *user_id {
        return Err(LateriteApiError::with_status(
            StatusCode::BAD_REQUEST,
            LateriteError {
                message: "You already manage your own planner".to_string(),
                error: "cannot-share-own-planner".to_string(),
            },
        ));
    }

    match share_planner(&state, *user_id, body.user_id).await {
        Ok(()) => Ok(HttpResponse::NoContent().finish()),
        Err(e) if e.error == "user-not-found" => Ok(HttpResponse::NotFound().json(e)),
        Err(e) => Err(e.into()),
    }
}

#[delete("")]
pub async fn stop_sharing(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<ShareBody>,
) -> Result<HttpResponse, LateriteApiError> {
    stop_sharing_planner(&state, *user_id, body.user_id).await?;

    Ok(HttpResponse::NoContent().finish())
}

/// The users allowed to manage the planner of the caller.
#[get("")]
pub async fn list_managers(
    state: Data<AppState>,
    user_id: UserId,
) -> Result<HttpResponse, LateriteApiError> {
    let managers = get_planner_managers(&state, *user_id).await?;

    Ok(HttpResponse::Ok().json(managers))
}

/// The users whose planner the caller is allowed to manage.
#[get("")]
pub async fn list_managed(
    state: Data<AppState>,
    user_id: UserId,
) -> Result<HttpResponse, LateriteApiError> {
    let managed = get_managed_planners(&state, *user_id).await?;

    Ok(HttpResponse::Ok().json(managed))
}
