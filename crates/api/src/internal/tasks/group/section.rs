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
    database::query::{col, Select},
    entities::tasks::TaskSection,
    utils::error::LateriteError,
    AppState,
};

use super::{
    ensure_group_access, grouped_tasks, GroupPath, GroupsQuery, TaskAssociationType, TasksQuery,
};

const SECTION_COLUMNS: [&str; 4] = [
    "section_id",
    "section_name",
    "section_color",
    "section_order_key",
];

#[get("")]
pub async fn get_tasks_by_section(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<GroupPath>,
    query: web::Query<GroupsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    ensure_group_access(&state, &path.association_type, path.associated_id, user_id).await?;

    let mut sections = match Select::new("task_sections", &state)
        .columns(SECTION_COLUMNS)
        .filter(col("section_associated_id").eq(path.associated_id))
        .order_by(vec!["section_order_key".to_string()])
        .order(query.order)
        .collate("C".to_string())
        .limit(query.limit())
        .offset(query.offset)
        .fetch_all::<TaskSection>()
        .await
    {
        Ok(s) => s,
        Err(e) => {
            error!("{e}");
            return Ok(e.error_response());
        }
    };

    if sections.is_empty() {
        return Ok(HttpResponse::NotFound().json(LateriteError {
            message: format!(
                "No task sections found with associated_id '{}'",
                path.associated_id
            ),
            error: "task-sections-not-found".to_string(),
        }));
    }

    let search = query.search_pattern();

    for section in &mut sections {
        let Some(section_id) = section.section_id else {
            continue;
        };

        let tasks = match query
            .task_page(&state, section_tasks(
                &state,
                &user_id,
                &path.association_type,
                path.associated_id,
                section_id,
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

        section.has_more_tasks = Some(tasks.len() as u32 >= query.task_limit());
        section.tasks = Some(tasks);
    }

    Ok(HttpResponse::Ok().json(sections))
}

#[derive(Deserialize)]
struct SectionTasksPath {
    association_type: TaskAssociationType,
    associated_id: Uuid,
    section_id: Uuid,
}

/// A further page of one section's tasks, shaped like a section so the caller
/// can merge it in. `offset` is the number of tasks it already holds.
#[get("{section_id}")]
pub async fn get_additional_section_tasks(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<SectionTasksPath>,
    query: web::Query<TasksQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = get_user_id(&state, &req)?;

    ensure_group_access(&state, &path.association_type, path.associated_id, user_id).await?;

    let tasks = match query
        .page(&state, section_tasks(
            &state,
            &user_id,
            &path.association_type,
            path.associated_id,
            path.section_id,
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

    Ok(HttpResponse::Ok().json(TaskSection {
        section_id: Some(path.section_id),
        section_name: None,
        section_color: None,
        section_order_key: None,
        has_more_tasks: Some(tasks.len() as u32 >= query.limit()),
        tasks: Some(tasks),
    }))
}

async fn section_tasks<'a>(
    state: &'a AppState,
    user_id: &Uuid,
    association_type: &TaskAssociationType,
    associated_id: Uuid,
    section_id: Uuid,
    search: &str,
) -> Select<'a> {
    grouped_tasks(state, user_id, association_type, associated_id, search).await.filter(
        col("task_association_section_id")
            .table("task_associations")
            .eq(section_id),
    )
}
