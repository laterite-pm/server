// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::get_user_id};
use actix_web::{
    get, post,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use laterite_core::database::tables::{Directories, Table};
use laterite_core::{
    database::{ query::{col, Order, Select}, query_v1::JsonRow, },
    entities::{
        files::{create_directory, CreateDirectoryData},
        tasks::get_task_permission_associated_ids,
        users::ensure_permissions,
    },
    request::params::Columns,
    utils::error::LateriteError,
    AppState,
};

pub fn directories_router() -> Scope {
    web::scope("directories")
        .service(get_directories)
        .service(get_directory_path)
        .service(create)
}

#[derive(Deserialize)]
struct DirectoriesParams {
    associated_id: Uuid,
    parent_id: Option<Uuid>,
    search: Option<String>,
    order: Option<Order>,
    #[serde(default)]
    order_by: Columns,
    limit: Option<u32>,
    offset: Option<u32>,
}

#[get("")]
pub async fn get_directories(
    state: Data<AppState>,
    req: HttpRequest,
    params: web::Query<DirectoriesParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    let resource_ids = match get_task_permission_associated_ids(&state, params.associated_id).await {
        Ok(ids) => ids,
        Err(e) => return Ok(HttpResponse::InternalServerError().json(e)),
    };

    if let Err(e) = ensure_permissions(user_id, &resource_ids, &["files:read"], &state).await {
        return Ok(e.error_response());
    }

    let order_by = params.order_by.checked(Directories::COLUMNS)?;

    let mut query = Select::new("directories", &state)
        .columns(["directory_id", "directory_name", "directory_created"])
        .filter(col("directory_associated_id").eq(params.associated_id))
        .order_by(order_by)
        .order(params.order)
        .limit(params.limit)
        .offset(params.offset);

    if let Some(parent_id) = params.parent_id {
        query = query.filter(col("directory_parent_id").eq(parent_id));
    } else {
        query = query.filter(col("directory_parent_id").is_null());
    }

    if let Some(search) = params.search.as_deref() {
        if !search.is_empty() {
            query = query.filter(col("directory_name").ilike(format!("%{search}%")));
        }
    }

    Ok(match query.fetch_all::<JsonRow>().await {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
}

#[derive(Serialize, FromRow)]
struct DirectoryPathEntry {
    directory_id: Uuid,
    directory_name: String,
}

#[derive(Deserialize)]
struct DirectoryPathParams {
    directory_id: Uuid,
}

/// Returns the ordered ancestry of a directory, from the root down to the
/// directory itself, for rendering breadcrumbs.
#[get("{directory_id}/path")]
pub async fn get_directory_path(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<DirectoryPathParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let (associated_id,) = match Select::new("directories", &state)
        .column("directory_associated_id")
        .filter(col("directory_id").eq(path.directory_id))
        .fetch_one::<(Uuid,)>()
        .await
    {
        Ok(row) => row,
        Err(e) if e.error == "row-not-found" => {
            return HttpResponse::NotFound().json(LateriteError {
                message: format!("Directory with ID '{}' does not exist", path.directory_id),
                error: "directory-not-found".to_string(),
            })
        }
        Err(e) => return HttpResponse::InternalServerError().json(e),
    };

    let resource_ids = match get_task_permission_associated_ids(&state, associated_id).await {
        Ok(ids) => ids,
        Err(e) => return HttpResponse::InternalServerError().json(e),
    };

    if let Err(e) = ensure_permissions(user_id, &resource_ids, &["files:read"], &state).await {
        return e.error_response();
    }

    let rows = sqlx::query_as::<_, DirectoryPathEntry>(
        r#"
        WITH RECURSIVE ancestors AS (
            SELECT directory_id, directory_name, directory_parent_id, 0 AS depth
            FROM lt_directories
            WHERE directory_id = $1
            UNION ALL
            SELECT d.directory_id, d.directory_name, d.directory_parent_id, a.depth + 1
            FROM lt_directories d
            JOIN ancestors a ON d.directory_id = a.directory_parent_id
        )
        SELECT directory_id, directory_name
        FROM ancestors
        ORDER BY depth DESC
        "#,
    )
    .bind(path.directory_id)
    .fetch_all(&state.db_pool)
    .await;

    match rows {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => HttpResponse::InternalServerError().json(LateriteError {
            message: format!("Failed to load directory path: {e}"),
            error: "directory-path-error".to_string(),
        }),
    }
}

#[post("")]
pub async fn create(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<CreateDirectoryData>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match create_directory(&state, &user_id, &body).await {
        Ok(directory_id) => HttpResponse::Ok().json(directory_id),
        Err(e) => match e.error.as_str() {
            "foreign-key-violation" | "parent-directory-not-found" => {
                HttpResponse::UnprocessableEntity().json(e)
            }
            "duplicate-association" => HttpResponse::Conflict().json(e),
            _ => e.error_response(),
        },
    }
}
