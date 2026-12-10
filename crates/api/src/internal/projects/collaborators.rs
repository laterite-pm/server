// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::{ErrorResponse, LateriteApiError};
use crate::web_auth::get_user_id;
use actix_web::{
    delete, get,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::database::tables::{Table, UserProfiles};
use laterite_core::{
    database::{
        query::{col, or, Join, Order, Select},
        query_v1::JsonRow,
    },
    entities::projects,
    request::params::Columns,
    entities::users::ensure_permissions,
    AppState,
};

pub fn project_collaborators_router() -> Scope {
    web::scope("/collaborators")
        .service(get_project_collaborators)
        .service(get_indirect_project_collaborators)
        .service(delete_project_collaborators)
}

#[derive(Deserialize)]
struct ProjectCollaboratorsParams {
    project_id: Uuid,
}

#[derive(Deserialize)]
struct ProjectCollaboratorsData {
    user_ids: Vec<Uuid>,
}

#[delete("")]
pub async fn delete_project_collaborators(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<ProjectCollaboratorsData>,
    path: web::Path<ProjectCollaboratorsParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match projects::delete_project_collaborators(
        &state,
        &path.project_id,
        &user_id,
        &body.user_ids,
        true,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => e.error_response(),
    }
}

#[derive(Deserialize)]
struct ProjectCollaboratorsQuery {
    search: Option<String>,
    columns: Columns,
    limit: Option<u32>,
    offset: Option<u32>,
    #[serde(default)]
    order_by: Columns,
    order: Option<Order>,
}

/// Queries users that are direct collaborators of a project, i.e. users
/// associated to the project through a project association of type "user", as
/// well as users with a pending invite to the project. Invited users can be
/// recognized by a null `project_association_type`.
#[get("")]
pub async fn get_project_collaborators(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<ProjectCollaboratorsQuery>,
    path: web::Path<ProjectCollaboratorsParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    if let Err(e) = ensure_permissions(
        user_id,
        &[path.project_id],
        &[
            "projects:view-collaborators",
            "projects:manage-collaborators",
        ],
        &state,
    )
    .await
    {
        return Ok(e.error_response());
    }

    let columns = query.columns.checked(UserProfiles::COLUMNS)?;
    let order_by = query.order_by.checked(UserProfiles::COLUMNS)?;

    let pattern = format!("%{}%", query.search.clone().unwrap_or_default());

    let collab_join = |columns: &[&str]| {
        Join::left(
            "project_associations",
            "user_id",
            "project_association_associated_id",
        )
        .columns(columns.to_vec())
        .filter(col("project_association_type").eq("user"))
        .filter(col("project_association_project_id").eq(path.project_id))
    };

    let invite_join = |columns: &[&str]| {
        Join::left("invites", "user_id", "invite_user_id")
            .columns(columns.to_vec())
            .filter(
                col("invite_association_type")
                    .table("invites")
                    .eq("project"),
            )
            .filter(
                col("invite_associated_id")
                    .table("invites")
                    .eq(path.project_id),
            )
            .filter(col("invite_status").table("invites").eq("pending"))
    };

    let collab_or_invited_filter = || {
        or(&[
            col("project_association_associated_id")
                .table("project_associations")
                .is_not_null(),
            col("invite_id").table("invites").is_not_null(),
        ])
    };

    let search_filters = || {
        or(&[
            col("first_name").ilike(pattern.clone()),
            col("last_name").ilike(pattern.clone()),
            col("email").ilike(pattern.clone()),
        ])
    };

    // A user can match with both an association and (multiple) pending
    // invites, so the data query needs DISTINCT and the total has to be
    // counted separately
    let count = match Select::new("users", &state)
        .columns(Vec::<&str>::new())
        .expression("count(DISTINCT user_id)", "total_count")
        .join(Some(collab_join(&[])))
        .join(Some(invite_join(&[])))
        .filter_group(collab_or_invited_filter())
        .filter_group(search_filters())
        .fetch_one::<JsonRow>()
        .await
    {
        Ok(row) => row["total_count"].clone(),
        Err(e) => return Ok(e.error_response()),
    };

    Ok(match Select::new("users", &state)
        .destinct(true)
        .columns(columns)
        .limit(query.limit)
        .offset(query.offset)
        .order(query.order)
        .order_by(order_by)
        .join(Some(collab_join(&["project_association_type"])))
        .join(Some(invite_join(&["invite_id", "invite_expires"])))
        .filter_group(collab_or_invited_filter())
        .filter_group(search_filters())
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(d) => HttpResponse::Ok().json(json!({
            "data": d,
            "meta": {
                "count": count
            }
        })),
        Err(e) => e.error_response(),
    })
}

/// Queries users that are indirect collaborators of a project, i.e. users
/// collaborating on tasks that are linked to the project without being direct
/// collaborators of the project itself.
#[get("indirect")]
pub async fn get_indirect_project_collaborators(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<ProjectCollaboratorsQuery>,
    path: web::Path<ProjectCollaboratorsParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    if let Err(e) = ensure_permissions(
        user_id,
        &[path.project_id],
        &[
            "projects:view-collaborators",
            "projects:manage-collaborators",
        ],
        &state,
    )
    .await
    {
        return Ok(e.error_response());
    }

    let columns = query.columns.checked(UserProfiles::COLUMNS)?;
    let order_by = query.order_by.checked(UserProfiles::COLUMNS)?;

    let pattern = format!("%{}%", query.search.clone().unwrap_or_default());

    let user_assoc_join = || {
        Join::inner(
            "task_associations",
            "user_id",
            "task_association_associated_id",
        )
        .alias("user_assoc")
        .columns(Vec::<&str>::new())
        .filter(
            col("task_association_type")
                .table("user_assoc")
                .in_values(&["user", "assignee"]),
        )
    };

    let project_assoc_join = || {
        Join::inner(
            "task_associations",
            "task_association_task_id",
            "task_association_task_id",
        )
        .alias("project_assoc")
        .from_table("user_assoc")
        .columns(Vec::<&str>::new())
        .filter(
            col("task_association_type")
                .table("project_assoc")
                .eq("project"),
        )
        .filter(
            col("task_association_associated_id")
                .table("project_assoc")
                .eq(path.project_id),
        )
    };

    // Anti-join used to exclude users that are already direct collaborators
    let direct_assoc_join = || {
        Join::left(
            "project_associations",
            "user_id",
            "project_association_associated_id",
        )
        .alias("direct_assoc")
        .columns(Vec::<&str>::new())
        .filter(
            col("project_association_type")
                .table("direct_assoc")
                .eq("user"),
        )
        .filter(
            col("project_association_project_id")
                .table("direct_assoc")
                .eq(path.project_id),
        )
    };

    let not_direct_filter = || {
        col("project_association_associated_id")
            .table("direct_assoc")
            .is_null()
    };

    let search_filters = || {
        or(&[
            col("first_name").ilike(pattern.clone()),
            col("last_name").ilike(pattern.clone()),
            col("email").ilike(pattern.clone()),
        ])
    };

    let count = match Select::new("users", &state)
        .columns(Vec::<&str>::new())
        .expression("count(DISTINCT user_id)", "total_count")
        .join(Some(user_assoc_join()))
        .join(Some(project_assoc_join()))
        .join(Some(direct_assoc_join()))
        .filter(not_direct_filter())
        .filter_group(search_filters())
        .fetch_one::<JsonRow>()
        .await
    {
        Ok(row) => row["total_count"].clone(),
        Err(e) => return Ok(e.error_response()),
    };

    Ok(match Select::new("users", &state)
        .destinct(true)
        .columns(columns)
        .limit(query.limit)
        .offset(query.offset)
        .order(query.order)
        .order_by(order_by)
        .join(Some(user_assoc_join()))
        .join(Some(project_assoc_join()))
        .join(Some(direct_assoc_join()))
        .filter(not_direct_filter())
        .filter_group(search_filters())
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(d) => HttpResponse::Ok().json(json!({
            "data": d,
            "meta": {
                "count": count
            }
        })),
        Err(e) => e.error_response(),
    })
}
