// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::LateriteApiError, web_auth::UserId};
use actix_web::{
    post,
    web::{self, Data},
    HttpResponse, Scope,
};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use uuid::Uuid;

use laterite_core::{
    entities::planner,
    AppState,
};

pub fn task_events_router() -> Scope {
    web::scope("events").service(schedule_task_events)
}

#[derive(Deserialize)]
struct TaskEvent {
    start_time: DateTime<Utc>,
    end_time: DateTime<Utc>,
}

#[derive(Deserialize)]
struct CreateTaskEventsPath {
    task_id: Uuid,
}

#[derive(Deserialize)]
struct CreateTaskEventsBody {
    user: Vec<Uuid>,
    event_name: String,
    event_description: Option<serde_json::Value>,
    events: Vec<TaskEvent>,
}

/// Puts the time slots on the planner of every user in `user`, each linked to
/// the task. The caller has to be able to open the task and hold
/// `planner:create` for each of those users.
#[post("schedule")]
pub async fn schedule_task_events(
    state: Data<AppState>,
    user_id: UserId,
    path: web::Path<CreateTaskEventsPath>,
    body: web::Json<CreateTaskEventsBody>,
) -> Result<HttpResponse, LateriteApiError> {
    let events = body
        .events
        .iter()
        .map(|e| planner::CreatePlannerEventData {
            event_name: body.event_name.clone(),
            event_description: body.event_description.clone(),
            event_start: e.start_time,
            event_end: e.end_time,
            event_all_day: Some(false),
            event_disallow_overlap: Some(true),
            event_color: None,
            associated_id: body.user.clone(),
            association_type: Some("user".to_string()),
            resource_id: Some(path.task_id),
            resource_type: Some("task".to_string()),
        })
        .collect::<Vec<planner::CreatePlannerEventData>>();

    match planner::create_planner_events(&state, &events, *user_id).await {
        Ok(_) => Ok(HttpResponse::NoContent().finish()),
        Err(e) if matches!(e.error.as_str(), "task-not-found" | "user-not-found") => {
            Ok(HttpResponse::NotFound().json(e))
        }
        Err(e) if e.error == "missing-associated-id" => Ok(HttpResponse::BadRequest().json(e)),
        Err(e) => Err(e.into()),
    }
}
