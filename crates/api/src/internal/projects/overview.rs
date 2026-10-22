// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::ErrorResponse, web_auth::get_user_id};
use actix_web::{
    get,
    web::{self, Data},
    HttpRequest, HttpResponse,
};
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use laterite_core::{entities::projects::ensure_project_access, AppState};
use laterite_stats::{StatsScope, StatusTaskCount, TaskStatsMetric, TaskStatsPoint};

/// The overview cards compare the last week against the one before it.
const SERIES_DAYS: i64 = 14;
const DUE_DAYS: i64 = 7;

#[derive(Deserialize)]
struct ProjectParams {
    project_id: Uuid,
}

#[derive(Serialize)]
struct TaskSeries {
    current: Vec<TaskStatsPoint>,
    previous: Vec<TaskStatsPoint>,
}

#[derive(Serialize)]
struct ProjectOverview {
    open: TaskSeries,
    overdue: TaskSeries,
    completed: TaskSeries,
    due: i64,
    statuses: Vec<StatusTaskCount>,
}

/// Every stat on the project overview page: the open, overdue and completed
/// tasks per day for the last `SERIES_DAYS` days and the same number before
/// (the last point of `current` is today), the open tasks due in the next
/// `DUE_DAYS` days, and the task count per status.
#[get("overview")]
pub async fn get_project_overview(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<ProjectParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    if let Err(e) = ensure_project_access(&state, path.project_id, user_id).await {
        return e.error_response();
    }

    let scope = StatsScope::Project(path.project_id);
    let today = Utc::now()
        .date_naive()
        .and_time(Default::default())
        .and_utc();
    let series_from = today - Duration::days(SERIES_DAYS * 2 - 1);
    let series_to = today + Duration::days(1);

    let result = futures::try_join!(
        laterite_stats::get_task_series(
            &state,
            scope,
            TaskStatsMetric::Open,
            series_from,
            series_to
        ),
        laterite_stats::get_task_series(
            &state,
            scope,
            TaskStatsMetric::Overdue,
            series_from,
            series_to
        ),
        laterite_stats::get_task_series(
            &state,
            scope,
            TaskStatsMetric::Completed,
            series_from,
            series_to
        ),
        laterite_stats::count_due_tasks(&state, scope, today, today + Duration::days(DUE_DAYS)),
        laterite_stats::count_tasks_by_status(&state, scope),
    );

    match result {
        Ok((mut open, mut overdue, mut completed, due, statuses)) => {
            HttpResponse::Ok().json(ProjectOverview {
                open: TaskSeries {
                    current: open.split_off(SERIES_DAYS as usize),
                    previous: open,
                },
                overdue: TaskSeries {
                    current: overdue.split_off(SERIES_DAYS as usize),
                    previous: overdue,
                },
                completed: TaskSeries {
                    current: completed.split_off(SERIES_DAYS as usize),
                    previous: completed,
                },
                due,
                statuses,
            })
        }
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}
