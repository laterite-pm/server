// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::{ErrorResponse, LateriteApiError};
use crate::web_auth::get_user_id;
use actix_web::{
    get,
    http::StatusCode,
    web::{self, Data},
    HttpRequest, HttpResponse,
};

use chrono::Utc;
use log::error;
use serde::{de::value::StrDeserializer, Deserialize};
use uuid::Uuid;

use laterite_core::{
    database::query::{col, Join, Select},
    entities::{
        fields::{get_field, Field, FieldType},
        tasks::{DueBucket, TaskDueGroup, TaskFieldGroup},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

use super::{
    ensure_group_access, grouped_tasks, parse_group_id,
    utils::{date_bucket_filter, date_buckets},
    GroupsQuery, TaskAssociationType, TasksQuery,
};

#[derive(Deserialize)]
struct FieldGroupPath {
    field_id: Uuid,
    association_type: TaskAssociationType,
    associated_id: Uuid,
}

/// The tasks of a project grouped by a field, each group with its first page
/// of tasks.
///
/// A select or tags field gives a group for each of its options, empty ones
/// included, the group without an `option_id` last. The options are ordered
/// the way the field's config asks for. A task with several tags appears under
/// each of them.
///
/// A date field gives the buckets of the due grouping, cut on the date the
/// tasks hold for the field, or on the end of the range when it holds one.
/// Only the buckets holding tasks are returned.
#[get("")]
pub async fn get_tasks_by_field(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<FieldGroupPath>,
    query: web::Query<GroupsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;
    let field = groupable_field(&state, &user_id, &path).await?;

    let search = query.search_pattern();

    if field.field_type == FieldType::Date {
        let mut groups = Vec::new();

        for mut group in date_buckets(Utc::now()) {
            let tasks = match query
                .task_page(
                    &state,
                    date_tasks(&state, &user_id, &path, &field, &group, &search).await,
                    &path.association_type,
                )
                .await
            {
                Ok(t) => t,
                Err(e) => {
                    error!("{e}");
                    return Ok(e.error_response());
                }
            };

            if tasks.is_empty() {
                continue;
            }

            group.has_more_tasks = Some(tasks.len() as u32 >= query.task_limit());
            group.tasks = Some(tasks);
            groups.push(group);
        }

        return Ok(HttpResponse::Ok().json(groups));
    }

    let options = Select::new("field_options", &state)
        .columns(OPTION_COLUMNS)
        .filter(col("option_field_id").eq(path.field_id));

    let options = if field.has_alphabetical_options() {
        options.order_by(vec!["option_name".to_string()])
    } else {
        options
            .order_by(vec!["option_order_key".to_string()])
            .collate("C".to_string())
    };

    let mut groups = match options
        .order(query.order)
        .limit(query.limit())
        .offset(query.offset)
        .fetch_all::<TaskFieldGroup>()
        .await
    {
        Ok(mut options) => {
            options.push(no_option_group());
            options
        }
        Err(e) => {
            error!("{e}");
            return Ok(e.error_response());
        }
    };

    for group in &mut groups {
        let tasks = match query
            .task_page(
                &state,
                option_tasks(&state, &user_id, &path, group.option_id, &search).await,
                &path.association_type,
            )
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
struct FieldTasksPath {
    field_id: Uuid,
    association_type: TaskAssociationType,
    associated_id: Uuid,
    group_id: String,
}

/// A further page of one group's tasks, shaped like a group so the caller can
/// merge it in. `offset` is the number of tasks it already holds. `group_id`
/// is an option id or `none` for a select or tags field, and the name of a
/// bucket for a date field.
#[get("{group_id}")]
pub async fn get_additional_field_tasks(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<FieldTasksPath>,
    query: web::Query<TasksQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    let path = path.into_inner();
    let group_id = path.group_id;
    let path = FieldGroupPath {
        field_id: path.field_id,
        association_type: path.association_type,
        associated_id: path.associated_id,
    };

    let field = groupable_field(&state, &user_id, &path).await?;

    let search = query.search_pattern();

    if field.field_type == FieldType::Date {
        let bucket = DueBucket::deserialize(StrDeserializer::<serde::de::value::Error>::new(
            &group_id,
        ))
        .ok();

        let mut group = match date_buckets(Utc::now())
            .into_iter()
            .find(|group| Some(group.due) == bucket)
        {
            Some(g) => g,
            None => return Ok(HttpResponse::NotFound().finish()),
        };

        let tasks = match query
            .page(
                &state,
                date_tasks(&state, &user_id, &path, &field, &group, &search).await,
                &path.association_type,
            )
            .await
        {
            Ok(t) => t,
            Err(e) => {
                error!("{e}");
                return Ok(e.error_response());
            }
        };

        group.has_more_tasks = Some(tasks.len() as u32 >= query.limit());
        group.tasks = Some(tasks);

        return Ok(HttpResponse::Ok().json(group));
    }

    let option_id = parse_group_id(&group_id, "option")?;

    let tasks = match query
        .page(
            &state,
            option_tasks(&state, &user_id, &path, option_id, &search).await,
            &path.association_type,
        )
        .await
    {
        Ok(t) => t,
        Err(e) => {
            error!("{e}");
            return Ok(e.error_response());
        }
    };

    Ok(HttpResponse::Ok().json(TaskFieldGroup {
        option_id,
        has_more_tasks: Some(tasks.len() as u32 >= query.limit()),
        tasks: Some(tasks),
        ..no_option_group()
    }))
}

const OPTION_COLUMNS: [&str; 5] = [
    "option_id",
    "option_name",
    "option_color",
    "option_icon",
    "option_order_key",
];

/// The field, when tasks can be grouped by it. Field values hang on a task's
/// project association, and an assignee's tasks span projects with fields of
/// their own, so only a project can be grouped.
async fn groupable_field(
    state: &AppState,
    user_id: &Uuid,
    path: &FieldGroupPath,
) -> Result<Field, LateriteApiError> {
    if !matches!(path.association_type, TaskAssociationType::Project) {
        return Err(LateriteApiError::with_status(
            StatusCode::BAD_REQUEST,
            LateriteError {
                message: "Tasks can only be grouped by a field within a project".to_string(),
                error: "field-grouping-requires-project".to_string(),
            },
        ));
    }

    ensure_group_access(state, &path.association_type, path.associated_id, *user_id).await?;
    ensure_permissions(*user_id, &[path.associated_id], &["fields:read"], state).await?;

    let field = match get_field(state, &path.field_id, "project", &[path.associated_id]).await {
        Ok(field) => field,
        Err(e) if e.error == "field-not-found" => {
            return Err(LateriteApiError::with_status(StatusCode::NOT_FOUND, e));
        }
        Err(e) => return Err(e.into()),
    };

    if !field.field_type.has_options() && field.field_type != FieldType::Date {
        return Err(LateriteApiError::with_status(
            StatusCode::BAD_REQUEST,
            LateriteError {
                message: format!(
                    "Tasks can't be grouped by a {} field, only by a select, tags or date field",
                    field.field_type.as_str()
                ),
                error: "field-not-groupable".to_string(),
            },
        ));
    }

    Ok(field)
}

fn no_option_group() -> TaskFieldGroup {
    TaskFieldGroup {
        option_id: None,
        option_name: None,
        option_color: None,
        option_icon: None,
        option_order_key: None,
        tasks: None,
        has_more_tasks: None,
    }
}

/// The values the tasks hold for the field, joined as `group_value`. A task
/// without a value has no row to join.
fn field_value(field_id: Uuid) -> Join {
    Join::left(
        "field_values",
        "task_association_id",
        "field_value_task_association_id",
    )
    .alias("group_value")
    .columns(Vec::<&str>::new())
    .filter(
        col("field_value_field_id")
            .table("group_value")
            .eq(field_id),
    )
}

async fn option_tasks<'a>(
    state: &'a AppState,
    user_id: &Uuid,
    path: &FieldGroupPath,
    option_id: Option<Uuid>,
    search: &str,
) -> Select<'a> {
    let select = grouped_tasks(
        state,
        user_id,
        &path.association_type,
        path.associated_id,
        search,
    )
    .await
    .join(Some(field_value(path.field_id)));

    match option_id {
        Some(id) => select.filter(col("field_value_option_id").table("group_value").eq(id)),
        None => select.filter(col("field_value_id").table("group_value").is_null()),
    }
}

async fn date_tasks<'a>(
    state: &'a AppState,
    user_id: &Uuid,
    path: &FieldGroupPath,
    field: &Field,
    bucket: &TaskDueGroup,
    search: &str,
) -> Select<'a> {
    let value = format!("{}_group_value", state.config.database.table_prefix);

    // Like a task's due date, a range counts as the day it ends.
    let date = if field.is_date_range() {
        format!("COALESCE({value}.field_value_date_end, {value}.field_value_date)")
    } else {
        format!("{value}.field_value_date")
    };

    grouped_tasks(
        state,
        user_id,
        &path.association_type,
        path.associated_id,
        search,
    )
    .await
    .join(Some(field_value(path.field_id)))
    .filter_expression(date_bucket_filter(&date, bucket))
}
