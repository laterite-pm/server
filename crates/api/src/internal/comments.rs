// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::error::{ErrorResponse, LateriteApiError};
use crate::web_auth::get_user_id;
use actix_web::{
    get, patch, post, put,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use laterite_core::database::tables::{Comments, Table};
use laterite_core::{
    entities::comments,
    database::{
        query::{col, Join, Order, Select},
        query_v1::JsonRow,
    },
    request::params::Columns,
    entities::tasks::ensure_task_access,
    AppState,
};

pub fn comments_router() -> Scope {
    web::scope("/comments")
        .service(get_comments)
        .service(create_comment)
        .service(comment_router())
}

pub fn comment_router() -> Scope {
    web::scope("{comment_id}")
        .service(update_comment)
        .service(trash_comment)
        .service(restore_comment)
}

#[derive(Deserialize)]
struct CommentIdPath {
    comment_id: Uuid,
}

#[derive(Deserialize)]
struct CommentsQuery {
    associated_id: Uuid,
    association_type: String,
    columns: Columns,
    limit: Option<u32>,
    offset: Option<u32>,
    #[serde(default)]
    order_by: Columns,
    order: Option<Order>,
}

#[get("")]
pub async fn get_comments(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<CommentsQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    if query.association_type == "task" {
        if let Err(e) = ensure_task_access(&state, Some(query.associated_id), user_id).await {
            return Ok(e.error_response());
        }
    }

    let columns = query.columns.checked(Comments::COLUMNS)?;
    let order_by = query.order_by.checked(Comments::COLUMNS)?;

    Ok(match Select::new("comments", &state)
        .columns(columns)
        .join(Some(
            Join::left("users", "comment_user_id", "user_id").columns(["first_name", "last_name"]),
        ))
        .filter(col("comment_associated_id").eq(query.associated_id))
        .filter(col("comment_association_type").eq(query.association_type.clone()))
        .order_by(order_by)
        .order(query.order)
        .limit(query.limit)
        .offset(query.offset)
        .fetch_all::<JsonRow>()
        .await
    {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => HttpResponse::InternalServerError().json(e),
    })
}

#[post("create")]
pub async fn create_comment(
    app_data: Data<AppState>,
    req: HttpRequest,
    body: web::Json<comments::CreateCommentData>,
) -> HttpResponse {
    let user_id = match get_user_id(&app_data, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match comments::create_comment(&app_data, &body, user_id).await {
        Ok(v) => HttpResponse::Ok().json(json!({"comment_id": v})),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}

#[put("update")]
pub async fn update_comment(
    state: Data<AppState>,
    req: HttpRequest,
    body: web::Json<comments::UpdateCommentData>,
    path: web::Path<CommentIdPath>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match comments::update_comment(&state, &path.comment_id, &user_id, &body).await {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "comment-not-found" => HttpResponse::NotFound().json(e),
            "no-data-to-update" => HttpResponse::BadRequest().json(e),
            _ => HttpResponse::InternalServerError().json(e),
        },
    }
}

#[patch("trash")]
pub async fn trash_comment(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<CommentIdPath>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match comments::trash_comment(
        &state,
        &path.comment_id,
        &user_id,
        comments::TrashCommentOptions::Trash,
    )
    .await
    {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "comment-not-found" => HttpResponse::NotFound().json(e),
            _ => HttpResponse::InternalServerError().json(e),
        },
    }
}

#[patch("restore")]
pub async fn restore_comment(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<CommentIdPath>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    match comments::trash_comment(
        &state,
        &path.comment_id,
        &user_id,
        comments::TrashCommentOptions::Restore,
    )
    .await
    {
        Ok(_) => HttpResponse::NoContent().finish(),
        Err(e) => match e.error.as_str() {
            "comment-not-found" => HttpResponse::NotFound().json(e),
            _ => HttpResponse::InternalServerError().json(e),
        },
    }
}
