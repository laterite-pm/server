// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::web_auth::get_user_id;
use actix_web::{
    get,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use laterite_core::{utils::error::LateriteError, AppState};
use chrono::{Duration, Utc};
use laterite_stats::{StatsScope, TaskStatsMetric, TaskStatsPoint};
use serde::{Deserialize, Serialize};

pub fn task_stats_router() -> Scope {
    web::scope("stats")
        .service(get_task_stats)
        .service(get_due_tasks)
}

#[derive(Deserialize)]
struct TaskStatsParams {
    metric: TaskStatsMetric,
    days: Option<i64>,
}

#[derive(Serialize)]
struct TaskStatsResponse {
    current: Vec<TaskStatsPoint>,
    previous: Vec<TaskStatsPoint>,
}

/// Per-day values of `metric` (`open`, `completed`, `overdue` or `activity`)
/// for the user, for the last `days` days (default 10, at most 90) and the same
/// number of days before. The last point of `current` is today.
#[get("")]
pub async fn get_task_stats(
    state: Data<AppState>,
    req: HttpRequest,
    params: web::Query<TaskStatsParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let days = params.days.unwrap_or(10);

    if !(1..=90).contains(&days) {
        return HttpResponse::BadRequest().json(LateriteError {
            message: format!("'days' must be between 1 and 90, got {days}"),
            error: "invalid-days".to_string(),
        });
    }

    let today = Utc::now()
        .date_naive()
        .and_time(Default::default())
        .and_utc();

    match laterite_stats::get_task_series(
        &state,
        StatsScope::User(user_id),
        params.metric,
        today - Duration::days(days * 2 - 1),
        today + Duration::days(1),
    )
    .await
    {
        Ok(mut previous) => {
            let current = previous.split_off(days as usize);
            HttpResponse::Ok().json(TaskStatsResponse { current, previous })
        }
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}

#[derive(Deserialize)]
struct DueTasksParams {
    days: Option<i64>,
}

#[derive(Serialize)]
struct DueTasksResponse {
    due: i64,
}

/// Number of open tasks assigned to the user that are due within the next
/// `days` days (default 7, at most 90), counting from the start of today.
#[get("due")]
pub async fn get_due_tasks(
    state: Data<AppState>,
    req: HttpRequest,
    params: web::Query<DueTasksParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let days = params.days.unwrap_or(7);

    if !(1..=90).contains(&days) {
        return HttpResponse::BadRequest().json(LateriteError {
            message: format!("'days' must be between 1 and 90, got {days}"),
            error: "invalid-days".to_string(),
        });
    }

    let today = Utc::now()
        .date_naive()
        .and_time(Default::default())
        .and_utc();

    match laterite_stats::count_due_tasks(
        &state,
        StatsScope::User(user_id),
        today,
        today + Duration::days(days),
    )
    .await
    {
        Ok(due) => HttpResponse::Ok().json(DueTasksResponse { due }),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}
