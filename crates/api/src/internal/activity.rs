// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::LateriteApiError, web_auth::get_user_id};
use actix_web::{
    get,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use serde::Deserialize;
use uuid::Uuid;

use laterite_core::database::tables::{ActivityLog, Table};
use laterite_core::{
    entities::activity::get_activity_feed,
    database::{
        query::{col, Order, Select},
        query_v1::JsonRow,
    },
    request::params::Columns,
    entities::tasks::ensure_task_access,
    utils::error::LateriteError,
    AppState,
};

pub fn activity_router() -> Scope {
    web::scope("/activity")
        .service(query_activity)
        .service(activity_feed)
}

#[derive(Deserialize)]
struct ActivityQuery {
    entity: String,
    entity_id: Uuid,
    columns: Columns,
    limit: Option<u32>,
    offset: Option<u32>,
    #[serde(default)]
    order_by: Columns,
    order: Option<Order>,
}

#[get("")]
pub async fn query_activity(
    state: Data<AppState>,
    req: HttpRequest,
    query: web::Query<ActivityQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return Ok(e),
    };

    if query.entity == "task" {
        ensure_task_access(&state, Some(query.entity_id), user_id).await?;
    }

    let columns = query.columns.checked(ActivityLog::COLUMNS)?;
    let order_by = query.order_by.checked(ActivityLog::COLUMNS)?;

    let activity = Select::new("activity_log", &state)
        .columns(columns)
        .filter(col("log_entity").eq(query.entity.clone()))
        .filter(col("log_entity_id").eq(query.entity_id))
        .limit(query.limit)
        .offset(query.offset)
        .order(query.order)
        .order_by(order_by)
        .fetch_all::<JsonRow>()
        .await?;

    Ok(HttpResponse::Ok().json(activity))
}

#[derive(Deserialize)]
struct ActivityFeedParams {
    limit: Option<i64>,
    offset: Option<i64>,
}

/// Task, comment and project activity the user may see, newest first, in pages
/// of `limit` (default 25, at most 100) starting at `offset`.
#[get("feed")]
pub async fn activity_feed(
    state: Data<AppState>,
    req: HttpRequest,
    params: web::Query<ActivityFeedParams>,
) -> HttpResponse {
    let user_id = match get_user_id(&state, &req) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let limit = params.limit.unwrap_or(25);
    let offset = params.offset.unwrap_or(0);

    if !(1..=100).contains(&limit) || offset < 0 {
        return HttpResponse::BadRequest().json(LateriteError {
            message: format!("'limit' must be between 1 and 100 and 'offset' at least 0, got {limit} and {offset}"),
            error: "invalid-paging".to_string(),
        });
    }

    match get_activity_feed(&state, &user_id, limit, offset).await {
        Ok(entries) => HttpResponse::Ok().json(entries),
        Err(e) => HttpResponse::InternalServerError().json(e),
    }
}
