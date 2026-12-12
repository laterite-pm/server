// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::{ErrorResponse, LateriteApiError};
use crate::web_auth::get_user_id;
use actix_web::{
    get,
    web::{self, Data},
    HttpRequest, HttpResponse,
};

use log::error;
use serde::Deserialize;
use uuid::Uuid;

use laterite_core::{
    database::query::{col, or, Join, Select},
    entities::tasks::TaskStatusGroup,
    AppState,
};

use super::{
    ensure_group_access, grouped_tasks, parse_group_id, project_association, GroupPath,
    GroupsQuery, TaskAssociationType, TasksQuery,
};

const STATUS_COLUMNS: [&str; 5] = [
    "status_id",
    "status_name",
    "status_color",
    "status_icon",
    "status_is_final",
];

/// The tasks of a project or assignee grouped by status, each group with its
/// first page of tasks, the group without a `status_id` last.
///
/// A project lists every status available to it, empty groups included. An
/// assignee's tasks span projects, so its groups are only the statuses those
/// tasks are actually in.
#[get("")]
pub async fn get_tasks_by_status(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<GroupPath>,
    query: web::Query<GroupsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    ensure_group_access(&state, &path.association_type, path.associated_id, user_id).await?;

    let search = query.search_pattern();
    let mut groups = match path.association_type {
        TaskAssociationType::Project => {
            match Select::new("status", &state)
                .columns(STATUS_COLUMNS)
                .filter(col("status_type").eq("task"))
                .filter_group(or(&[
                    col("status_associated_id").is_null(),
                    col("status_associated_id").eq(path.associated_id),
                ]))
                .order_by(vec!["status_name".to_string()])
                .order(query.order)
                .limit(query.limit())
                .offset(query.offset)
                .fetch_all::<TaskStatusGroup>()
                .await
            {
                Ok(mut s) => {
                    s.push(no_status_group());
                    s
                }
                Err(e) => {
                    error!("{e}");
                    return Ok(e.error_response());
                }
            }
        }
        // Tasks without a status, or without a project association to take one
        // from, come back as a row of nulls: the group of tasks that have none.
        TaskAssociationType::Assignee => {
            match Select::new("task_associations", &state)
                .destinct(true)
                .columns(Vec::<&str>::new())
                .filter(
                    col("task_association_associated_id")
                        .table("task_associations")
                        .eq(path.associated_id),
                )
                .filter(
                    col("task_association_type")
                        .table("task_associations")
                        .eq(TaskAssociationType::Assignee.to_string()),
                )
                .filter(col("task_name").table("tasks").ilike(search.clone()))
                .join(Some(
                    Join::left("tasks", "task_association_task_id", "task_id")
                        .filter(col("task_trashed").is_null()),
                ))
                // Without its columns, so that the distinct rows are the groups
                .join(Some(project_association().columns(Vec::<&str>::new())))
                .join(Some(
                    Join::left("status", "task_association_status", "status_id")
                        .from_table("extra_assoc")
                        .columns(STATUS_COLUMNS),
                ))
                // No collation: with SELECT DISTINCT, Postgres only accepts
                // ORDER BY expressions that appear verbatim in the select list
                .order_by(vec!["status_name".to_string()])
                .order_by_table("status".to_string())
                .order(query.order)
                .limit(query.limit())
                .offset(query.offset)
                .fetch_all::<TaskStatusGroup>()
                .await
            {
                Ok(mut s) => {
                    // Kept last whichever way the rest sorts
                    s.sort_by_key(|group| group.status_id.is_none());
                    s
                }
                Err(e) => {
                    error!("{e}");
                    return Ok(e.error_response());
                }
            }
        }
    };

    for group in &mut groups {
        let tasks = match query
            .task_page(&state, status_tasks(
                &state,
                &user_id,
                &path.association_type,
                path.associated_id,
                group.status_id,
                &search,
            )
            .await, &path.association_type)
            .await
        {
            Ok(t) => t,
            Err(e) => {
                error!("{e}");
                return Ok(e.error_response());
            }
        };

        group.has_more_tasks = Some(tasks.len() as u32 >= query.task_limit());
        group.tasks = Some(tasks);
    }

    Ok(HttpResponse::Ok().json(groups))
}

#[derive(Deserialize)]
struct StatusTasksPath {
    association_type: TaskAssociationType,
    associated_id: Uuid,
    status_id: String,
}

/// A further page of one group's tasks, shaped like a group so the caller can
/// merge it in. `offset` is the number of tasks it already holds.
#[get("{status_id}")]
pub async fn get_additional_status_tasks(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<StatusTasksPath>,
    query: web::Query<TasksQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    ensure_group_access(&state, &path.association_type, path.associated_id, user_id).await?;

    let status_id = parse_group_id(&path.status_id, "status")?;

    let tasks = match query
        .page(&state, status_tasks(
            &state,
            &user_id,
            &path.association_type,
            path.associated_id,
            status_id,
            &query.search_pattern(),
        )
        .await, &path.association_type)
        .await
    {
        Ok(t) => t,
        Err(e) => {
            error!("{e}");
            return Ok(e.error_response());
        }
    };

    Ok(HttpResponse::Ok().json(TaskStatusGroup {
        status_id,
        has_more_tasks: Some(tasks.len() as u32 >= query.limit()),
        tasks: Some(tasks),
        ..no_status_group()
    }))
}

fn no_status_group() -> TaskStatusGroup {
    TaskStatusGroup {
        status_id: None,
        status_name: None,
        status_color: None,
        status_icon: None,
        status_is_final: None,
        tasks: None,
        has_more_tasks: None,
    }
}

async fn status_tasks<'a>(
    state: &'a AppState,
    user_id: &Uuid,
    association_type: &TaskAssociationType,
    associated_id: Uuid,
    status_id: Option<Uuid>,
    search: &str,
) -> Select<'a> {
    let select = grouped_tasks(state, user_id, association_type, associated_id, search).await;
    let status = col("task_association_status").table(association_type.association_source());

    match status_id {
        Some(id) => select.filter(status.eq(id)),
        None => select.filter(status.is_null()),
    }
}
