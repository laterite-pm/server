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
    actor::Actor,
    database::{
        query::{col, or, Order, Select},
        query_v1::JsonRow,
    },
    entities::users::{self, ensure_permissions},
    request::params::CommaSeparated,
    risk::{self, RiskSubject},
    utils::error::LateriteError,
    AppState,
};

pub fn user_router() -> Scope {
    web::scope("{user_id}")
        .service(query_user)
        .service(get_user_display)
        .service(get_user_risk)
        .service(block_user)
        .service(unblock_user)
        .service(approve_user)
        .service(user_permissions_router())
        .service(user_roles_router())
}

pub fn user_roles_router() -> Scope {
    web::scope("roles")
        .service(get_user_roles)
        .service(set_user_roles)
}

pub fn user_permissions_router() -> Scope {
    web::scope("permissions")
        .service(get_permissions)
        .service(grant_permissions)
        .service(revoke_permissions)
}

#[derive(Deserialize)]
struct AssociatedQuery {
    associated_id: Option<Uuid>,
}

#[get("")]
pub async fn get_permissions(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<UserParams>,
    query: web::Query<AssociatedQuery>,
) -> HttpResponse {
    let acting_user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    if let Err(e) = ensure_permissions(
        acting_user_id,
        query.associated_id.as_slice(),
        &["users:read-permissions"],
        &state,
    )
    .await
    {
        return HttpResponse::Forbidden().json(e);
    }

    match users::get_user_permissions(path.user_id, query.associated_id, &state).await {
        Ok(permissions) => HttpResponse::Ok().json(json!({ "data": permissions })),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}

pub fn users_router() -> Scope {
    web::scope("users")
        .service(query_users)
        .service(user_router())
}

#[derive(Deserialize)]
struct UsersQuery {
    search: Option<String>,
    columns: CommaSeparated,
    limit: Option<u32>,
    offset: Option<u32>,
    order_by: Option<String>,
    order: Option<Order>,
    #[serde(default)]
    include_invited: bool,
}

#[get("")]
pub async fn query_users(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<UsersQuery>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    if let Err(e) = ensure_permissions(user_id, &[], &["users:read"], &state).await {
        return e.error_response();
    }

    let pattern = format!("%{}%", query.search.clone().unwrap_or_default());

    let mut select = Select::new("users", &state)
        .columns(query.columns.to_vec())
        .limit(query.limit)
        .offset(query.offset)
        .expression("count(*) OVER()", "total_count")
        .order(query.order)
        .order_by(query.order_by.clone())
        .filter_group(or(&[
            col("first_name").ilike(pattern.clone()),
            col("last_name").ilike(pattern.clone()),
            col("email").ilike(pattern.clone()),
        ]));

    if query.include_invited {
        select = select.union_all(
            Select::new("email_invitations", &state)
                .columns([
                    "email_invitation_id",
                    "email_invitation_email",
                    "email_invitation_created",
                    "email_invitation_expires",
                ])
                .filter(col("email_invitation_status").eq("pending"))
                .filter(col("email_invitation_email").ilike(pattern)),
        );
    }

    match select.fetch_all::<JsonRow>().await {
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
    }
}

#[derive(Deserialize)]
struct UserParams {
    user_id: Uuid,
}

#[get("risk")]
pub async fn get_user_risk(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<UserParams>,
) -> HttpResponse {
    let acting_user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    if let Err(e) = ensure_permissions(acting_user_id, &[], &["users:read-risk"], &state).await {
        return e.error_response();
    }

    let score = match risk::score(&state, RiskSubject::User(path.user_id)).await {
        Ok(v) => v,
        Err(e) => return e.error_response(),
    };

    match risk::get_recent_user_events(&state, path.user_id, 50).await {
        Ok(events) => HttpResponse::Ok().json(json!({ "score": score, "events": events })),
        Err(e) => e.error_response(),
    }
}

#[post("block")]
pub async fn block_user(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<UserParams>,
) -> HttpResponse {
    let acting_user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let actor = match Actor::user(acting_user_id) {
        Ok(v) => v,
        Err(e) => return e.error_response(),
    };

    match users::set_user_blocked(&state, path.user_id, actor, true).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "user-not-found" => HttpResponse::NotFound().json(e),
            "cannot-block-self" => HttpResponse::BadRequest().json(e),
            "user-already-blocked" => HttpResponse::Conflict().json(e),
            _ => e.error_response(),
        },
    }
}

#[post("unblock")]
pub async fn unblock_user(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<UserParams>,
) -> HttpResponse {
    let acting_user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let actor = match Actor::user(acting_user_id) {
        Ok(v) => v,
        Err(e) => return e.error_response(),
    };

    match users::set_user_blocked(&state, path.user_id, actor, false).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "user-not-found" => HttpResponse::NotFound().json(e),
            "cannot-block-self" => HttpResponse::BadRequest().json(e),
            "user-not-blocked" => HttpResponse::Conflict().json(e),
            _ => e.error_response(),
        },
    }
}

#[post("approve")]
pub async fn approve_user(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<UserParams>,
) -> HttpResponse {
    let acting_user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let actor = match Actor::user(acting_user_id) {
        Ok(v) => v,
        Err(e) => return e.error_response(),
    };

    match users::approve_user(&state, path.user_id, actor).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "user-not-found" => HttpResponse::NotFound().json(e),
            "user-not-pending" => HttpResponse::Conflict().json(e),
            _ => e.error_response(),
        },
    }
}

#[post("grant")]
pub async fn grant_permissions(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<Vec<users::UserPermission>>,
    path: web::Path<UserParams>,
    query: web::Query<AssociatedQuery>,
) -> HttpResponse {
    let actor = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let actor = match Actor::user(actor) {
        Ok(v) => v,
        Err(e) => return e.error_response(),
    };

    match users::grant_permissions(&state, &path.user_id, &body, actor, query.associated_id).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "user-not-found" => HttpResponse::NotFound().json(e),
            "unknown-permission" => HttpResponse::BadRequest().json(e),
            _ => HttpResponse::InternalServerError().json(e),
        },
    }
}

#[post("revoke")]
pub async fn revoke_permissions(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<Vec<users::UserPermission>>,
    path: web::Path<UserParams>,
    query: web::Query<AssociatedQuery>,
) -> HttpResponse {
    let acting_user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match users::revoke_permissions(
        &state,
        &path.user_id,
        &body,
        &acting_user_id,
        query.associated_id,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "user-not-found" => HttpResponse::NotFound().json(e),
            "unknown-permission" => HttpResponse::BadRequest().json(e),
            _ => HttpResponse::InternalServerError().json(e),
        },
    }
}

#[derive(Deserialize)]
struct UserQuery {
    columns: CommaSeparated,
}

#[get("query")]
pub async fn query_user(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<UserQuery>,
    path: web::Path<UserParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    if let Err(e) = ensure_permissions(user_id, &[], &["users:read"], &state).await {
        return HttpResponse::Forbidden().json(e);
    }

    match Select::new("users", &state)
        .columns(query.columns.to_vec())
        .filter(col("user_id").eq(path.user_id))
        .fetch_one::<JsonRow>()
        .await
    {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => {
            if e.error == "row-not-found" {
                return HttpResponse::NotFound().json(LateriteError {
                    message: format!("User with ID '{}' does not exist", path.user_id),
                    error: "user-not-found".to_string(),
                });
            }

            HttpResponse::InternalServerError().json(e)
        }
    }
}

const DISPLAY_COLUMNS: [&str; 4] = ["email", "first_name", "last_name", "user_created"];

#[get("display")]
pub async fn get_user_display(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<UserQuery>,
    path: web::Path<UserParams>,
) -> HttpResponse {
    if let Err(e) = get_user_id(&state, &req) {
        return e;
    }

    let columns = query.columns.to_vec();
    if let Some(column) = columns
        .iter()
        .find(|c| !DISPLAY_COLUMNS.contains(&c.as_str()))
    {
        return HttpResponse::BadRequest().json(LateriteError {
            message: format!(
                "Column '{}' is not available for display, allowed columns are: {}",
                column,
                DISPLAY_COLUMNS.join(", ")
            ),
            error: "invalid-column".to_string(),
        });
    }

    match Select::new("users", &state)
        .columns(columns)
        .filter(col("user_id").eq(path.user_id))
        .fetch_one::<JsonRow>()
        .await
    {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => {
            if e.error == "row-not-found" {
                return HttpResponse::NotFound().json(LateriteError {
                    message: format!("User with ID '{}' does not exist", path.user_id),
                    error: "user-not-found".to_string(),
                });
            }

            HttpResponse::InternalServerError().json(e)
        }
    }
}

#[derive(Deserialize)]
struct UserRolesQuery {
    associated_id: Option<Uuid>,
    /// Restricts the roles to those without an association.
    #[serde(default)]
    global: bool,
}

#[get("")]
pub async fn get_user_roles(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<UserParams>,
    query: web::Query<UserRolesQuery>,
) -> HttpResponse {
    let acting_user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match users::get_user_roles(
        &state,
        &path.user_id,
        &acting_user_id,
        query.associated_id,
        query.global,
    )
    .await
    {
        Ok(roles) => HttpResponse::Ok().json(json!({ "data": roles })),
        Err(e) => e.error_response(),
    }
}

#[put("")]
pub async fn set_user_roles(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<UserParams>,
    body: web::Json<Vec<users::UserRole>>,
    query: web::Query<UserRolesQuery>,
) -> HttpResponse {
    let acting_user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let actor = match Actor::user(acting_user_id) {
        Ok(v) => v,
        Err(e) => return e.error_response(),
    };

    match users::set_user_roles(
        &state,
        &path.user_id,
        &body,
        actor,
        query.associated_id,
        query.global,
    )
    .await
    {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "user-not-found" | "role-not-found" => HttpResponse::NotFound().json(e),
            "foreign-key-violation" | "duplicate-association" | "role-not-applicable" => {
                HttpResponse::BadRequest().json(e)
            }
            _ => e.error_response(),
        },
    }
}
