// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{
    error::{ErrorResponse, LateriteApiError},
    internal::projects::{
        collaborators::project_collaborators_router,
        delete_summary::get_project_delete_summary, fields::project_fields_router,
        overview::get_project_overview,
    },
    web_auth::get_user_id,
};
use actix_web::{
    get, patch, post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::database::tables::{Projects, Table};
use laterite_core::{
    actor::Actor,
    database::{
        query::{col, or, Join, Order, Select, Subquery},
        query_v1::JsonRow,
    },
    entities::projects::{self, ensure_project_access},
    entities::users::has_permissions,
    request::params::{Columns, CommaSeparated},
    utils::error::LateriteError,
    AppState,
};

pub fn project_router() -> Scope {
    web::scope("/{project_id}")
        .service(query_project)
        .service(update_project)
        .service(archive_project)
        .service(unarchive_project)
        .service(trash_project)
        .service(restore_project)
        .service(get_project_overview)
        .service(get_project_delete_summary)
        .service(project_collaborators_router())
        .service(project_fields_router())
}

pub fn projects_router() -> Scope {
    web::scope("/projects")
        .service(query_projects)
        .service(create_project)
        .service(project_router())
}

#[derive(Deserialize)]
struct ProjectsQuery {
    search: Option<String>,
    columns: Columns,
    exclude_ids: Option<CommaSeparated>,
    include_archived: Option<bool>,
    limit: Option<u32>,
    offset: Option<u32>,
    #[serde(default)]
    order_by: Columns,
    order: Option<Order>,
}

#[get("query")]
pub async fn query_projects(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<ProjectsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    let columns = query.columns.checked(Projects::COLUMNS)?;
    let order_by = query.order_by.checked(Projects::COLUMNS)?;

    let pattern = format!("%{}%", query.search.clone().unwrap_or_default());

    let mut select = Select::new("projects", &state)
        .columns(columns)
        .limit(query.limit)
        .offset(query.offset)
        .expression("count(*) OVER()", "total_count")
        // Aggregated per project; the join builder has no group by, so a
        // regular join would yield one row per collaborator
        .subquery(
            Subquery::json_agg(
                "project_associations",
                "project_id",
                "project_association_project_id",
            )
            .filter(
                col("project_association_type")
                    .table("project_associations")
                    .eq("user"),
            )
            .join(
                Join::inner("users", "project_association_associated_id", "user_id").columns([
                    "user_id",
                    "first_name",
                    "last_name",
                ]),
            ),
            "collaborators",
        )
        .subquery(
            Subquery::count(
                "task_associations",
                "project_id",
                "task_association_associated_id",
            )
            .filter(
                col("task_association_type")
                    .table("task_associations")
                    .eq("project"),
            )
            .join(
                Join::inner("tasks", "task_association_task_id", "task_id")
                    .filter(col("task_closed").table("tasks").is_null())
                    .filter(col("task_trashed").table("tasks").is_null()),
            ),
            "open_task_count",
        )
        .subquery(
            Subquery::count(
                "file_associations",
                "project_id",
                "file_association_associated_id",
            )
            .join(
                Join::inner("files", "file_association_file_id", "file_id")
                    .filter(col("file_trashed").table("files").is_null()),
            ),
            "file_count",
        )
        .order(query.order)
        .order_by(order_by)
        .join(Some(
            Join::left("clients", "project_client_id", "client_id").columns(["client_name"]),
        ))
        .join(Some(
            Join::left("status", "project_status", "status_id").columns([
                "status_name",
                "status_color",
                "status_icon",
            ]),
        ))
        .filter(col("project_name").ilike(pattern));

    if !query.include_archived.unwrap_or(false) {
        select = select.filter(col("project_archived").table("projects").is_null());
    }

    let mut exclude_ids: Vec<Uuid> = Vec::new();
    if let Some(ids) = &query.exclude_ids {
        for id in ids.to_vec() {
            match Uuid::parse_str(&id) {
                Ok(v) => exclude_ids.push(v),
                Err(_) => {
                    return Ok(HttpResponse::BadRequest().json(LateriteError {
                        message: format!("'{id}' is not a project id"),
                        error: "invalid-project-id".to_string(),
                    }))
                }
            }
        }
    }
    if !exclude_ids.is_empty() {
        select = select.filter(col("project_id").table("projects").not_in(&exclude_ids));
    }

    if !has_permissions(user_id, &[], &["projects:read"], &state)
        .await
        .unwrap_or(false)
    {
        select = select.join(Some(
            Join::inner(
                "project_associations",
                "project_id",
                "project_association_project_id",
            )
            .columns(Vec::<&str>::new())
            .filter(col("project_association_type").eq("user"))
            .filter(col("project_association_associated_id").eq(user_id)),
        ));
    }

    Ok(match select.fetch_all::<JsonRow>().await {
        Ok(mut d) => {
            let count = d
                .first()
                .map(|r| r["total_count"].clone())
                .unwrap_or(json!(0));
            for row in &mut d {
                if let Some(obj) = row.0.as_object_mut() {
                    obj.remove("total_count");
                }
            }

            HttpResponse::Ok().json(json!({
                "data": d,
                "meta": {
                    "count": count
                }
            }))
        }
        Err(e) => e.error_response(),
    })
}

#[derive(Deserialize)]
struct ProjectParams {
    project_id: Uuid,
}

#[derive(Deserialize)]
struct ProjectQuery {
    columns: Columns,
    include_pages: Option<bool>,
}

#[get("query")]
pub async fn query_project(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<ProjectQuery>,
    path: web::Path<ProjectParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    if let Err(e) = ensure_project_access(&state, path.project_id, user_id).await {
        return Ok(e.error_response());
    }

    let columns = query.columns.checked(Projects::COLUMNS)?;

    let select = Select::new("projects", &state)
        .columns(columns)
        .join(Some(
            Join::left("clients", "project_client_id", "client_id").columns(["client_name"]),
        ))
        .join(Some(
            Join::left("storage_stats", "project_id", "storage_stat_associated_id")
                .columns(["storage_stat_total_size"]),
        ))
        .filter(col("project_id").eq(path.project_id));

    Ok(match select.fetch_one::<JsonRow>().await {
        Ok(mut d) => {
            if query.include_pages.unwrap_or(false) {
                match Select::new("pages", &state)
                    .columns(vec![
                        "page_id",
                        "page_title",
                        "page_icon",
                        "page_type",
                        "page_meta",
                        "page_order_key",
                    ])
                    .filter(col("page_association_type").eq("project"))
                    .filter(col("page_associated_id").eq(path.project_id))
                    .filter_group(or(&[
                        col("page_visibility").eq(1),
                        col("page_user_id").eq(user_id),
                    ]))
                    .order_by(vec!["page_order_key".to_string()])
                    .collate("C".to_string())
                    .fetch_all::<JsonRow>()
                    .await
                {
                    Ok(pages) => d.0["pages"] = json!(pages),
                    Err(e) => return Ok(e.error_response()),
                }
            }

            HttpResponse::Ok().json(d)
        }
        Err(e) => {
            if e.error == "row-not-found" {
                return Ok(HttpResponse::NotFound().json(LateriteError {
                    message: format!("Project with ID '{}' does not exist", path.project_id),
                    error: "project-not-found".to_string(),
                }));
            }

            HttpResponse::InternalServerError().json(e)
        }
    })
}

#[post("create")]
pub async fn create_project(
    app_data: Data<AppState>,
    req: HttpRequest,
    body: web::Json<projects::CreateProjectData>,
) -> HttpResponse {
    let user_id = match get_user_id(&app_data, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match projects::create_project(&app_data, &user_id, &body).await {
        Ok(project_id) => HttpResponse::Ok().json(json!({"project_id": project_id})),
        Err(e) => e.error_response(),
    }
}

#[put("update")]
pub async fn update_project(
    app_data: Data<AppState>,
    req: HttpRequest,
    body: web::Json<projects::Project>,
    path: web::Path<ProjectParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&app_data, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match projects::update_project(&app_data, &path.project_id, &user_id, &body).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "project-not-found" {
                return HttpResponse::NotFound().json(e);
            }

            e.error_response()
        }
    }
}

#[patch("archive")]
pub async fn archive_project(
    app_data: Data<AppState>,
    req: HttpRequest,
    path: web::Path<ProjectParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&app_data, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match projects::archive_project(
        &app_data,
        &path.project_id,
        user_id,
        projects::ArchiveProjectOptions::Archive,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "project-not-found" {
                return HttpResponse::NotFound().json(e);
            }

            e.error_response()
        }
    }
}

#[patch("unarchive")]
pub async fn unarchive_project(
    app_data: Data<AppState>,
    req: HttpRequest,
    path: web::Path<ProjectParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&app_data, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match projects::archive_project(
        &app_data,
        &path.project_id,
        user_id,
        projects::ArchiveProjectOptions::Unarchive,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "project-not-found" {
                return HttpResponse::NotFound().json(e);
            }

            e.error_response()
        }
    }
}

#[patch("trash")]
pub async fn trash_project(
    app_data: Data<AppState>,
    req: HttpRequest,
    path: web::Path<ProjectParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&app_data, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let actor = match Actor::user(user_id) {
        Ok(v) => v,
        Err(e) => return e.error_response(),
    };

    match projects::trash_project(
        &app_data,
        &path.project_id,
        actor,
        projects::TrashProjectOptions::Trash,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "project-not-found" {
                return HttpResponse::NotFound().json(e);
            }

            e.error_response()
        }
    }
}

#[patch("restore")]
pub async fn restore_project(
    app_data: Data<AppState>,
    req: HttpRequest,
    path: web::Path<ProjectParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&app_data, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let actor = match Actor::user(user_id) {
        Ok(v) => v,
        Err(e) => return e.error_response(),
    };

    match projects::trash_project(
        &app_data,
        &path.project_id,
        actor,
        projects::TrashProjectOptions::Restore,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => {
            if e.error == "project-not-found" {
                return HttpResponse::NotFound().json(e);
            }

            e.error_response()
        }
    }
}
