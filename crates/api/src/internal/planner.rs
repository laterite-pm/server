// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::LateriteApiError, web_auth::UserId};
use actix_web::{
    delete, get,
    http::StatusCode,
    post, put,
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
    database::{
        query::{col, Join, Select},
        query_v1::JsonRow,
    },
    entities::planner::{
        create_planner_events, delete_planner_event, ensure_planner_allows, get_managed_planners,
        share_planner, stop_sharing_planner, update_planner_event, CreatePlannerEventData,
        PlannerEvent, PLANNER_PERMISSIONS,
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
                .service(stop_sharing),
        )
        .service(web::scope("shared").service(list_managed))
}

pub fn event_router() -> Scope {
    web::scope("{event_id}")
        .service(update_event)
        .service(delete_event)
}

#[derive(Deserialize)]
struct EventIdPath {
    event_id: Uuid,
}

#[derive(Deserialize)]
struct EventsQuery {
    columns: Columns,
    association_type: Option<String>,
    associated_id: Option<Uuid>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[post("query")]
pub async fn query_events(
    state: Data<AppState>,
    user_id: UserId,
    body: web::Json<EventsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let columns = body.columns.checked(PlannerEvents::COLUMNS)?;

    let (association_type, associated_id) =
        match (body.association_type.as_deref(), body.associated_id) {
            (None, None) => ("user", *user_id),
            (Some("project"), Some(project_id)) => {
                ensure_planner_allows(&state, "project", project_id, *user_id, "read").await?;
                ("project", project_id)
            }
            (Some("user"), Some(owner_id)) => {
                ensure_planner_allows(&state, "user", owner_id, *user_id, "read").await?;
                ("user", owner_id)
            }
            (Some(_), None) => {
                return Err(LateriteApiError::with_status(
                    StatusCode::BAD_REQUEST,
                    LateriteError {
                        message: "A planner is named by an association type and an id".to_string(),
                        error: "missing-associated-id".to_string(),
                    },
                ))
            }
            _ => {
                return Err(LateriteApiError::with_status(
                    StatusCode::BAD_REQUEST,
                    LateriteError {
                        message: "A planner can only be the one of a 'user' or a 'project'"
                            .to_string(),
                        error: "invalid-association-type".to_string(),
                    },
                ))
            }
        };

    let mut select = Select::new("event_associations", &state)
        .column("event_association_id")
        .filter(col("event_association_type").eq(association_type))
        .filter(col("event_association_associated_id").eq(associated_id))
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
        let Some(task_id) = event.0["task_id"]
            .as_str()
            .and_then(|id| Uuid::parse_str(id).ok())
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
        Err(e)
            if matches!(
                e.error.as_str(),
                "task-not-found" | "user-not-found" | "project-not-found"
            ) =>
        {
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

#[delete("")]
pub async fn delete_event(
    state: Data<AppState>,
    user_id: UserId,
    path: web::Path<EventIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    match delete_planner_event(&state, path.event_id, *user_id).await {
        Ok(_) => Ok(HttpResponse::NoContent().finish()),
        Err(e) if e.error == "event-not-found" => Ok(HttpResponse::NotFound().json(e)),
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

#[derive(Deserialize)]
struct SharedQuery {
    /// Keeps only the planners the caller holds this planner permission on,
    /// such as `read` to view them or `create` to put events on them.
    permission: Option<String>,
}

/// The users whose planner is shared with the caller.
#[get("")]
pub async fn list_managed(
    state: Data<AppState>,
    user_id: UserId,
    query: web::Query<SharedQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    if let Some(permission) = query.permission.as_deref() {
        if !PLANNER_PERMISSIONS.contains(&permission) {
            return Err(LateriteApiError::with_status(
                StatusCode::BAD_REQUEST,
                LateriteError {
                    message: format!("Unknown planner permission '{permission}'"),
                    error: "unknown-permission".to_string(),
                },
            ));
        }
    }

    let managed = get_managed_planners(&state, *user_id, query.permission.as_deref()).await?;

    Ok(HttpResponse::Ok().json(managed))
}
