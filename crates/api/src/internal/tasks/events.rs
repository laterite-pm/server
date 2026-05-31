// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::web_auth::get_user_id;
use actix_web::{
    post,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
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

#[post("schedule")]
pub async fn schedule_task_events(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<CreateTaskEventsPath>,
    body: web::Json<CreateTaskEventsBody>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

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
            associated_id: body.user.clone(),
            association_type: Some("user".to_string()),
            resource_id: Some(path.task_id),
            resource_type: Some("task".to_string()),
        })
        .collect::<Vec<planner::CreatePlannerEventData>>();

    for event in events {
        match planner::create_planner_event(&state, &event, user_id).await {
            Ok(_) => (),
            Err(e) => {
                return HttpResponse::InternalServerError().json(e);
            }
        };
    }

    HttpResponse::NoContent().finish()
}
