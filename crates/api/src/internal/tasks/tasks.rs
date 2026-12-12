// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use super::associations::task_associations_router;
use super::group::{attach_field_values, project_association};
use crate::error::{ErrorResponse, LateriteApiError};
use crate::internal::tasks::{
    assignee::task_assignee_router, collaborators::task_collaborators_router, task_events_router,
    task_group_router, task_sections_router, task_stats_router,
};
use crate::web_auth::get_user_id;
use actix_web::{
    get, patch, post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use chrono::{DateTime, Utc};
use laterite_core::database::tables::{Table, Tasks};
use laterite_core::{
    database::{
        query::{col, Join, Order, Select, Subquery},
        query_v1::JsonRow,
    },
    entities::{
        projects::ensure_project_access,
        tasks::{self, ensure_task_access},
        users::has_permissions,
    },
    request::params::Columns,
    risk::{RiskEvent, RiskEventType},
    utils::error::LateriteError,
    AppState,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

pub fn tasks_router() -> Scope {
    web::scope("tasks")
        .service(query_tasks)
        .service(create_task)
        .service(task_stats_router())
        .service(task_sections_router())
        .service(task_group_router())
        .service(task_router())
}
pub fn task_router() -> Scope {
    web::scope("{task_id}")
        .service(get_task)
        .service(get_task_subtasks)
        .service(set_task_order)
        .service(set_task_status)
        .service(set_task_field)
        .service(set_task_due)
        .service(update_task)
        .service(trash_task)
        .service(restore_task)
        .service(close_task)
        .service(unclose_task)
        .service(task_associations_router())
        .service(task_assignee_router())
        .service(task_collaborators_router())
        .service(task_events_router())
}

#[derive(Deserialize)]
struct TasksQuery {
    associated_id: Option<Uuid>,
    association_type: Option<String>,
    columns: Columns,
    closed: Option<bool>,
    /// Keeps the tasks due at or after this moment, and the ones without a due date.
    due_from: Option<DateTime<Utc>>,
    /// Keeps the tasks due before this moment. Tasks without a due date never match.
    due_to: Option<DateTime<Utc>>,
    #[serde(default)]
    order_by: Columns,
    order: Option<Order>,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[derive(Deserialize)]
struct TaskIdPath {
    task_id: Uuid,
}

/// A task is due when its range ends, or on its start date when it has no range.
/// The bounds are formatted from parsed timestamps, so no request text reaches the SQL.
fn due_filter(from: Option<DateTime<Utc>>, to: Option<DateTime<Utc>>) -> String {
    const DUE: &str = "COALESCE(lt_tasks.task_due_end, lt_tasks.task_due_start)";
    let mut bounds = vec!["TRUE".to_string()];

    if let Some(from) = from {
        bounds.push(format!(
            "({DUE} >= '{}' OR {DUE} IS NULL)",
            from.to_rfc3339()
        ));
    }
    if let Some(to) = to {
        bounds.push(format!("{DUE} < '{}'", to.to_rfc3339()));
    }

    bounds.join(" AND ")
}

#[get("")]
pub async fn query_tasks(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<TasksQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    let columns = query.columns.checked(Tasks::COLUMNS)?;
    let order_by = query.order_by.checked(Tasks::COLUMNS)?;

    let associated_id = query.associated_id.unwrap_or(user_id);
    let mut filter_by_collaborator = false;

    match query.association_type.as_deref() {
        None | Some("assignee") | Some("user") => {
            if associated_id != user_id {
                RiskEvent {
                    event_type: RiskEventType::AccessDenied,
                    user_id: Some(user_id),
                    ip: None,
                    resource_id: Some(associated_id),
                    meta: None,
                }
                .record(&state)
                .await;

                return Err(LateriteError {
                    message: "You do not have permission to access this resource".to_string(),
                    error: "insufficient-permissions".to_string(),
                }
                .into());
            }
        }
        Some("project") => {
            ensure_project_access(&state, associated_id, user_id).await?;
            filter_by_collaborator =
                !has_permissions(user_id, &[associated_id], &["tasks:read"], &state).await?;
        }
        Some("task") => {
            ensure_task_access(&state, Some(associated_id), user_id).await?;
        }
        Some(other) => {
            return Ok(HttpResponse::BadRequest().json(LateriteError {
                message: format!(
                    "The association type has to be 'project', 'task', 'assignee' or 'user', got '{other}'"
                ),
                error: "invalid-association-type".to_string(),
            }));
        }
    }

    let mut select = Select::new("task_associations", &state)
        .columns(vec!["task_association_order_key"])
        .filter(
            col("task_association_associated_id")
                .table("task_associations")
                .eq(associated_id),
        );

    if let Some(association_type) = &query.association_type {
        select = select.filter(
            col("task_association_type")
                .table("task_associations")
                .eq(association_type.clone()),
        );
    }
    match query.closed {
        Some(true) => select = select.filter(col("task_closed").table("tasks").is_not_null()),
        Some(false) => select = select.filter(col("task_closed").table("tasks").is_null()),
        None => {}
    }

    select = select
        .join(Some(
            Join::left("tasks", "task_association_task_id", "task_id").columns(columns),
        ))
        .filter(col("task_trashed").table("tasks").is_null())
        .filter_expression(due_filter(query.due_from, query.due_to));

    if filter_by_collaborator {
        select = select.join(Some(
            Join::inner("task_associations", "task_association_task_id", "task_id")
                .alias("viewer_assoc")
                .from_table("viewer_assoc")
                .to_table("tasks")
                .columns(Vec::<&str>::new())
                .filter(col("task_association_type").table("viewer_assoc").eq("user"))
                .filter(
                    col("task_association_associated_id")
                        .table("viewer_assoc")
                        .eq(user_id),
                ),
        ));
    }

    let tasks = select
        .join(Some(project_association()))
        .join(Some(
            Join::left("status", "task_association_status", "status_id")
                .from_table("extra_assoc")
                .columns(["status_id", "status_name", "status_color", "status_icon"]),
        ))
        .subquery(
            Subquery::json_agg("task_associations", "task_id", "task_association_task_id")
                .alias("collab_assoc")
                .from_table("tasks")
                .filter(
                    col("task_association_type")
                        .table("collab_assoc")
                        .eq("user"),
                )
                .join(
                    Join::inner("users", "task_association_associated_id", "user_id").columns([
                        "user_id",
                        "first_name",
                        "last_name",
                    ]),
                ),
            "collaborators",
        )
        .subquery(
            Subquery::count("comments", "task_id", "comment_associated_id").from_table("tasks"),
            "comment_count",
        )
        .subquery(
            Subquery::count("task_associations", "task_id", "task_association_associated_id")
                .alias("subtask_assoc")
                .from_table("tasks")
                .filter(
                    col("task_association_type")
                        .table("subtask_assoc")
                        .eq("task"),
                )
                .join(
                    Join::inner("tasks", "task_association_task_id", "task_id")
                        .alias("subtask")
                        .columns(Vec::<&str>::new())
                        .filter(col("task_trashed").table("subtask").is_null()),
                ),
            "subtask_count",
        )
        .order_by(order_by)
        .order_by_table("tasks".to_string())
        .order(query.order)
        .limit(query.limit)
        .offset(query.offset)
        .fetch_all::<JsonRow>()
        .await?;

    Ok(HttpResponse::Ok().json(tasks))
}

#[post("create")]
pub async fn create_task(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<tasks::CreateTaskData>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match tasks::create_task(&state, &body, user_id).await {
        Ok(task_id) => HttpResponse::Ok().json(json!({"task_id": task_id})),
        Err(e) => {
            eprintln!("{:?}", e);
            HttpResponse::InternalServerError().json(e)
        }
    })
}

#[patch("set-order")]
pub async fn set_task_order(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<tasks::SetTaskOrderData>,
    path: web::Path<TaskIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match tasks::set_task_order(&state, &path.task_id, &user_id, &body).await {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) if e.error == "task-association-not-found" => HttpResponse::NotFound().json(e),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
}

#[derive(Deserialize)]
struct SetTaskStatusParams {
    status_id: Uuid,
    associated_id: Uuid,
}

#[patch("set-status")]
pub async fn set_task_status(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<TaskIdPath>,
    params: web::Query<SetTaskStatusParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match tasks::set_task_status(
        &state,
        &path.task_id,
        &params.associated_id,
        &params.status_id,
        &user_id,
    )
    .await
    {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if matches!(
                e.error.as_str(),
                "task-not-found" | "status-not-found" | "task-association-not-found"
            ) {
                return Ok(HttpResponse::NotFound().json(e));
            }

            HttpResponse::InternalServerError().json(e)
        }
    })
}

#[derive(Deserialize)]
struct SetTaskFieldParams {
    field_id: Uuid,
    associated_id: Uuid,
}

#[derive(Deserialize)]
struct SetTaskFieldBody {
    value: serde_json::Value,
}

#[patch("set-field")]
pub async fn set_task_field(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<TaskIdPath>,
    params: web::Query<SetTaskFieldParams>,
    body: web::Json<SetTaskFieldBody>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match tasks::set_task_field(
        &state,
        &path.task_id,
        &params.associated_id,
        &params.field_id,
        &body.value,
        &user_id,
    )
    .await
    {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "task-not-found" | "field-not-found" | "task-association-not-found" => {
                HttpResponse::NotFound().json(e)
            }
            "invalid-field-value" | "option-not-in-field" => HttpResponse::BadRequest().json(e),
            _ => e.error_response(),
        },
    })
}

#[derive(Deserialize)]
struct SetTaskDueParams {
    task_due_start: Option<DateTime<Utc>>,
    task_due_end: Option<DateTime<Utc>>,
}

#[patch("set-due")]
pub async fn set_task_due(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<TaskIdPath>,
    body: web::Json<SetTaskDueParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match tasks::set_task_due(
        &state,
        &path.task_id,
        &body.task_due_start,
        &body.task_due_end,
        &user_id,
    )
    .await
    {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
}

#[derive(Deserialize)]
struct TaskQuery {
    columns: Columns,
    associated_id: Option<Uuid>,
    /// Adds the parent tasks as `parents`, top-level task first.
    #[serde(default)]
    include_parents: bool,
}

#[get("")]
pub async fn get_task(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<TaskQuery>,
    path: web::Path<TaskIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    if let Err(e) = ensure_task_access(&state, Some(path.task_id), user_id).await {
        return Ok(e.error_response());
    }

    let columns = query.columns.checked(Tasks::COLUMNS)?;

    let association_join = match query.associated_id {
        Some(associated_id) => {
            Join::left("task_associations", "task_id", "task_association_task_id")
                .filter(col("task_association_associated_id").eq(associated_id))
        }
        None => Join::left_lateral("task_associations", "task_id", "task_association_task_id")
            .filter(col("task_association_type").in_values(&["project", "task"]))
            .order_by("task_association_created")
            .limit(1),
    };

    let mut task = match Select::new("tasks", &state)
        .columns(columns)
        .filter(col("task_id").eq(path.task_id))
        .join(Some(association_join.columns([
            "task_association_status",
            "task_association_associated_id",
            "task_association_type",
        ])))
        .fetch_one::<JsonRow>()
        .await
    {
        Ok(d) => d,
        Err(e) => {
            if e.error == "row-not-found" {
                return Ok(HttpResponse::NotFound().json(LateriteError {
                    message: format!("Task with ID '{}' does not exist", path.task_id),
                    error: "task-not-found".to_string(),
                }));
            }

            return Ok(HttpResponse::InternalServerError().json(e));
        }
    };

    if query.include_parents {
        match tasks::get_task_parents(&state, path.task_id).await {
            Ok(parents) => task.0["parents"] = json!(parents),
            Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
        }
    }

    // A subtask is only associated with its parent task, the statuses it can
    // use come from the entity its parent tasks belong to.
    let inherited_associated_id = if task.0["task_association_type"] == "task" {
        let ancestor_ids = match tasks::get_task_ancestor_ids(&state, path.task_id).await {
            Ok(ids) => ids,
            Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
        };

        match Select::new("task_associations", &state)
            .column("task_association_associated_id")
            .filter(col("task_association_task_id").in_values(&ancestor_ids))
            .filter(col("task_association_type").eq("project"))
            .order_by(vec!["task_association_created".to_string()])
            .limit(1)
            .fetch_all::<(Uuid,)>()
            .await
        {
            Ok(associations) => associations.first().map(|(id,)| *id),
            Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
        }
    } else {
        None
    };

    task.0["inherited_associated_id"] = json!(inherited_associated_id);

    Ok(HttpResponse::Ok().json(task))
}

#[derive(Deserialize)]
struct SubtasksQuery {
    columns: Columns,
}

/// The subtasks of a task, oldest first. A subtask's status is the one on its
/// association with this parent task.
#[get("subtasks")]
pub async fn get_task_subtasks(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<SubtasksQuery>,
    path: web::Path<TaskIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    if let Err(e) = ensure_task_access(&state, Some(path.task_id), user_id).await {
        return Ok(e.error_response());
    }

    let columns = query.columns.checked(Tasks::COLUMNS)?;

    let mut subtasks = match Select::new("task_associations", &state)
        .columns(vec![
            "task_association_id",
            "task_association_order_key",
            "task_association_status",
        ])
        .filter(
            col("task_association_associated_id")
                .table("task_associations")
                .eq(path.task_id),
        )
        .filter(
            col("task_association_type")
                .table("task_associations")
                .eq("task"),
        )
        .join(Some(
            Join::left("tasks", "task_association_task_id", "task_id").columns(columns),
        ))
        .filter(col("task_trashed").table("tasks").is_null())
        .join(Some(
            Join::left("status", "task_association_status", "status_id")
                .from_table("task_associations")
                .columns(["status_id", "status_name", "status_color", "status_icon"]),
        ))
        .join(Some(
            Join::left("task_associations", "task_association_task_id", "task_id")
                .alias("user_assoc")
                .from_table("user_assoc")
                .to_table("tasks")
                .columns(Vec::<&str>::new())
                .filter(
                    col("task_association_type")
                        .table("user_assoc")
                        .eq("assignee"),
                ),
        ))
        .join(Some(
            Join::left("users", "task_association_associated_id", "user_id")
                .from_table("user_assoc")
                .columns(["user_id", "first_name", "last_name"]),
        ))
        .subquery(
            Subquery::count("comments", "task_id", "comment_associated_id").from_table("tasks"),
            "comment_count",
        )
        .subquery(
            Subquery::count("task_associations", "task_id", "task_association_associated_id")
                .alias("subtask_assoc")
                .from_table("tasks")
                .filter(
                    col("task_association_type")
                        .table("subtask_assoc")
                        .eq("task"),
                )
                .join(
                    Join::inner("tasks", "task_association_task_id", "task_id")
                        .alias("subtask")
                        .columns(Vec::<&str>::new())
                        .filter(col("task_trashed").table("subtask").is_null()),
                ),
            "subtask_count",
        )
        .order_by(vec!["task_created".to_string()])
        .order_by_table("tasks".to_string())
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(d) => d,
        Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
    };

    let mut ancestor_ids = match tasks::get_task_ancestor_ids(&state, path.task_id).await {
        Ok(ids) => ids,
        Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
    };
    ancestor_ids.push(path.task_id);

    // Subtasks take their statuses from the entity their parent tasks belong
    // to.
    let inherited_associated_id = match Select::new("task_associations", &state)
        .column("task_association_associated_id")
        .filter(col("task_association_task_id").in_values(&ancestor_ids))
        .filter(col("task_association_type").eq("project"))
        .order_by(vec!["task_association_created".to_string()])
        .limit(1)
        .fetch_all::<(Uuid,)>()
        .await
    {
        Ok(associations) => associations.first().map(|(id,)| *id),
        Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
    };

    for subtask in &mut subtasks {
        subtask.0["inherited_associated_id"] = json!(inherited_associated_id);
    }

    if let Err(e) = attach_field_values(&state, &mut subtasks).await {
        return Ok(HttpResponse::InternalServerError().json(e));
    }

    Ok(HttpResponse::Ok().json(subtasks))
}

#[put("update")]
pub async fn update_task(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<tasks::Task>,
    path: web::Path<TaskIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match tasks::update_task(&state, &path.task_id, &user_id, &body).await {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
}

#[patch("trash")]
pub async fn trash_task(
    app_data: Data<AppState>,
    req: HttpRequest,
    path: web::Path<TaskIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&app_data, &req)?;

    Ok(match tasks::trash_task(
        &app_data,
        &path.task_id,
        user_id,
        tasks::TrashTaskOptions::Trash,
    )
    .await
    {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "task-not-found" {
                return Ok(HttpResponse::NotFound().json(e));
            }

            HttpResponse::InternalServerError().json(e)
        }
    })
}

#[patch("restore")]
pub async fn restore_task(
    app_data: Data<AppState>,
    req: HttpRequest,
    path: web::Path<TaskIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&app_data, &req)?;

    Ok(match tasks::trash_task(
        &app_data,
        &path.task_id,
        user_id,
        tasks::TrashTaskOptions::Restore,
    )
    .await
    {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "task-not-found" {
                return Ok(HttpResponse::NotFound().json(e));
            }

            HttpResponse::InternalServerError().json(e)
        }
    })
}

#[patch("close")]
pub async fn close_task(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<TaskIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match tasks::set_task_closed(&state, &path.task_id, true, &user_id).await {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "task-not-found" {
                return Ok(HttpResponse::NotFound().json(e));
            }

            e.error_response()
        }
    })
}

#[patch("unclose")]
pub async fn unclose_task(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<TaskIdPath>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    Ok(match tasks::set_task_closed(&state, &path.task_id, false, &user_id).await {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "task-not-found" {
                return Ok(HttpResponse::NotFound().json(e));
            }

            e.error_response()
        }
    })
}
