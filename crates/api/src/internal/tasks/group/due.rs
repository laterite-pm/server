// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::ErrorResponse;
use crate::web_auth::get_user_id;
use actix_web::{
    get,
    web::{self, Data},
    HttpRequest, HttpResponse,
};

use chrono::Utc;
use log::error;
use serde::Deserialize;
use uuid::Uuid;

use laterite_core::{entities::tasks::DueBucket, AppState};

use super::{
    grouped_tasks,
    utils::{date_bucket_filter, date_buckets},
    GroupPath, GroupsQuery, TaskAssociationType, TasksQuery,
};

/// A task is due when its range ends, or on its start date when it has no range.
const DUE: &str = "COALESCE(lt_tasks.task_due_end, lt_tasks.task_due_start)";

/// The tasks of a project or assignee grouped by when they are due, each group
/// with its first page of tasks and the window it covers. Only the groups
/// holding tasks are returned.
#[get("")]
pub async fn get_tasks_by_due(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<GroupPath>,
    query: web::Query<GroupsQuery>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(id) => id,
        Err(e) => return e,
    };

    let search = query.search_pattern();
    let mut groups = Vec::new();

    for mut group in date_buckets(Utc::now()) {
        let tasks = match query
            .task_page(
                &state,
                grouped_tasks(
                    &state,
                    &user_id,
                    &path.association_type,
                    path.associated_id,
                    &search,
                )
                .await
                .filter_expression(date_bucket_filter(DUE, &group)),
                &path.association_type,
            )
            .await
        {
            Ok(t) => t,
            Err(e) => {
                error!("{e}");
                return e.error_response();
            }
        };

        if tasks.is_empty() {
            continue;
        }

        group.has_more_tasks = Some(tasks.len() as u32 >= query.task_limit());
        group.tasks = Some(tasks);
        groups.push(group);
    }

    HttpResponse::Ok().json(groups)
}

#[derive(Deserialize)]
struct DueTasksPath {
    association_type: TaskAssociationType,
    associated_id: Uuid,
    due: DueBucket,
}

/// A further page of one group's tasks, shaped like a group so the caller can
/// merge it in. `offset` is the number of tasks it already holds.
#[get("{due}")]
pub async fn get_additional_due_tasks(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<DueTasksPath>,
    query: web::Query<TasksQuery>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(id) => id,
        Err(e) => return e,
    };

    let mut group = match date_buckets(Utc::now())
        .into_iter()
        .find(|group| group.due == path.due)
    {
        Some(g) => g,
        None => return HttpResponse::NotFound().finish(),
    };

    let search = query.search_pattern();
    let tasks = match query
        .page(
            &state,
            grouped_tasks(
                &state,
                &user_id,
                &path.association_type,
                path.associated_id,
                &search,
            )
            .await
            .filter_expression(date_bucket_filter(DUE, &group)),
            &path.association_type,
        )
        .await
    {
        Ok(t) => t,
        Err(e) => {
            error!("{e}");
            return e.error_response();
        }
    };

    group.has_more_tasks = Some(tasks.len() as u32 >= query.limit());
    group.tasks = Some(tasks);

    HttpResponse::Ok().json(group)
}
