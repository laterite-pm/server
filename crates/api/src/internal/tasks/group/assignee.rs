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
    entities::tasks::TaskAssigneeGroup,
    utils::error::LateriteError,
    AppState,
};

use super::{
    ensure_group_access, grouped_tasks, parse_group_id, GroupPath, GroupsQuery,
    TaskAssociationType, TasksQuery, USER_COLUMNS,
};

/// The tasks of a project or assignee grouped by the user they are assigned to,
/// each group with its first page of tasks, the group without a `user_id` last.
///
/// A project groups by its collaborators, empty groups included, along with
/// anyone else holding one of its tasks. An assignee view only ever groups by
/// the assignee it queries. Tasks with several assignees appear under each.
#[get("")]
pub async fn get_tasks_by_assignee(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<GroupPath>,
    query: web::Query<GroupsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let viewer_id = get_user_id(&state, &req)?;

    ensure_group_access(&state, &path.association_type, path.associated_id, viewer_id).await?;

    let search = query.search_pattern();
    let mut groups = match path.association_type {
        // A project's tasks can be assigned to its collaborators, plus anyone
        // holding one of its tasks without being one
        TaskAssociationType::Project => {
            match Select::new("users", &state)
                .destinct(true)
                .columns(USER_COLUMNS)
                .join(Some(
                    Join::left(
                        "project_associations",
                        "user_id",
                        "project_association_associated_id",
                    )
                    .filter(col("project_association_type").eq("user"))
                    .filter(col("project_association_project_id").eq(path.associated_id)),
                ))
                .join(Some(
                    Join::left("task_associations", "user_id", "task_association_associated_id")
                        .alias("assign_assoc")
                        .filter(
                            col("task_association_type")
                                .table("assign_assoc")
                                .eq("assignee"),
                        ),
                ))
                .join(Some(
                    Join::left(
                        "task_associations",
                        "task_association_task_id",
                        "task_association_task_id",
                    )
                    .alias("proj_assoc")
                    .from_table("assign_assoc")
                    .filter(
                        col("task_association_type")
                            .table("proj_assoc")
                            .eq("project"),
                    )
                    .filter(
                        col("task_association_associated_id")
                            .table("proj_assoc")
                            .eq(path.associated_id),
                    ),
                ))
                .filter_group(or(&[
                    col("project_association_associated_id")
                        .table("project_associations")
                        .is_not_null(),
                    col("task_association_id").table("proj_assoc").is_not_null(),
                ]))
                .order_by(vec!["first_name".to_string(), "last_name".to_string()])
                .order(query.order)
                .limit(query.limit())
                .offset(query.offset)
                .fetch_all::<TaskAssigneeGroup>()
                .await
            {
                Ok(mut a) => {
                    a.push(no_assignee_group());
                    a
                }
                Err(e) => {
                    error!("{e}");
                    return Ok(e.error_response());
                }
            }
        }
        // An assignee view holds nothing but its own tasks, so it has the one
        // group
        TaskAssociationType::Assignee => {
            match Select::new("users", &state)
                .columns(USER_COLUMNS)
                .filter(col("user_id").eq(path.associated_id))
                .fetch_one::<TaskAssigneeGroup>()
                .await
            {
                Ok(group) => vec![group],
                Err(e) if e.error == "row-not-found" => {
                    return Ok(HttpResponse::NotFound().json(LateriteError {
                        message: format!("User with ID '{}' does not exist", path.associated_id),
                        error: "user-not-found".to_string(),
                    }))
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
            .task_page(&state, assignee_tasks(
                &state,
                &viewer_id,
                &path.association_type,
                path.associated_id,
                group.user_id,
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
struct AssigneeTasksPath {
    association_type: TaskAssociationType,
    associated_id: Uuid,
    user_id: String,
}

/// A further page of one group's tasks, shaped like a group so the caller can
/// merge it in. `offset` is the number of tasks it already holds.
#[get("{user_id}")]
pub async fn get_additional_assignee_tasks(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<AssigneeTasksPath>,
    query: web::Query<TasksQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let viewer_id = get_user_id(&state, &req)?;

    ensure_group_access(&state, &path.association_type, path.associated_id, viewer_id).await?;

    let user_id = parse_group_id(&path.user_id, "user")?;

    let tasks = match query
        .page(&state, assignee_tasks(
            &state,
            &viewer_id,
            &path.association_type,
            path.associated_id,
            user_id,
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

    Ok(HttpResponse::Ok().json(TaskAssigneeGroup {
        user_id,
        has_more_tasks: Some(tasks.len() as u32 >= query.limit()),
        tasks: Some(tasks),
        ..no_assignee_group()
    }))
}

fn no_assignee_group() -> TaskAssigneeGroup {
    TaskAssigneeGroup {
        user_id: None,
        first_name: None,
        last_name: None,
        tasks: None,
        has_more_tasks: None,
    }
}

async fn assignee_tasks<'a>(
    state: &'a AppState,
    viewer_id: &Uuid,
    association_type: &TaskAssociationType,
    associated_id: Uuid,
    user_id: Option<Uuid>,
    search: &str,
) -> Select<'a> {
    let select = grouped_tasks(state, viewer_id, association_type, associated_id, search).await;
    let assignee = col("task_association_associated_id").table("user_assoc");

    match user_id {
        Some(id) => select.filter(assignee.eq(id)),
        None => select.filter(assignee.is_null()),
    }
}
