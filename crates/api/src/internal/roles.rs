// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::ErrorResponse, web_auth::get_user_id};
use actix_web::{
    get, post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::{
    database::query::{col, or, Join, Select},
    entities::roles::{self, Role},
    entities::users::ensure_permissions,
    AppState,
};

pub fn roles_router() -> Scope {
    web::scope("/roles")
        .service(get_roles)
        .service(create_role)
        .service(get_role_permissions)
        .service(update_role)
}

#[derive(Deserialize)]
struct RolesFilterParams {
    role_name: Option<String>,
    role_association_type: Option<String>,
    role_associated_id: Option<Uuid>,
}

#[get("")]
pub async fn get_roles(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<RolesFilterParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    if let Err(e) = ensure_permissions(
        user_id,
        query.role_associated_id.as_slice(),
        &["roles:read"],
        &state,
    )
    .await
    {
        return e.error_response();
    }

    let mut select = Select::new("roles", &state)
        .columns([
            "role_id",
            "role_name",
            "role_association_type",
            "role_associated_id",
        ])
        .join(Some(
            Join::left("projects", "role_associated_id", "project_id")
                .filter(col("role_association_type").table("roles").eq("project"))
                .columns(["project_name", "project_icon", "project_color"]),
        ))
        .order_by(vec!["role_name".to_string(), "role_id".to_string()])
        .limit(None);

    if let Some(role_name) = &query.role_name {
        select = select.filter(col("role_name").ilike(format!("%{}%", role_name)));
    }

    if let Some(association_type) = &query.role_association_type {
        select = select.filter(col("role_association_type").eq(association_type.clone()));
    }

    // Roles tied to another association are hidden; global roles stay available everywhere.
    if let Some(associated_id) = query.role_associated_id {
        select = select.filter_group(or(&[
            col("role_associated_id").eq(associated_id),
            col("role_associated_id").is_null(),
        ]));
    }

    match select.fetch_all::<Role>().await {
        Ok(roles) => HttpResponse::Ok().json(roles),
        Err(e) => e.error_response(),
    }
}

#[post("create")]
pub async fn create_role(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<roles::CreateRoleData>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match roles::create_role(&state, &body, &user_id).await {
        Ok(role_id) => HttpResponse::Ok().json(json!({"role_id": role_id})),
        Err(e) => match e.error.as_str() {
            "invalid-role-name" | "unknown-permission" => HttpResponse::BadRequest().json(e),
            "role-already-exists" => HttpResponse::Conflict().json(e),
            _ => e.error_response(),
        },
    }
}

#[derive(Deserialize)]
struct RoleParams {
    role_id: Uuid,
    associated_id: Option<Uuid>,
}

#[get("permissions")]
pub async fn get_role_permissions(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<RoleParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match roles::get_role_permissions(&state, &query.role_id, query.associated_id, &user_id).await {
        Ok(permissions) => HttpResponse::Ok().json(json!({"data": permissions})),
        Err(e) => match e.error.as_str() {
            "role-not-found" => HttpResponse::NotFound().json(e),
            _ => e.error_response(),
        },
    }
}

#[put("{role_id}/update")]
pub async fn update_role(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<RoleParams>,
    body: web::Json<roles::UpdateRoleData>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match roles::update_role(&state, &path.role_id, &body, &user_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "role-not-found" => HttpResponse::NotFound().json(e),
            "invalid-role-name" | "unknown-permission" => HttpResponse::BadRequest().json(e),
            "role-already-exists" => HttpResponse::Conflict().json(e),
            _ => e.error_response(),
        },
    }
}
