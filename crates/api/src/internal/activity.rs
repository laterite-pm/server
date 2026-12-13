// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::LateriteApiError, web_auth::UserId};
use actix_web::{
    get,
    http::StatusCode,
    web::{self, Data},
    HttpResponse, Scope,
};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use laterite_core::database::tables::{ActivityLog, Table};
use laterite_core::{
    database::{
        query::{col, Order, Select},
        query_v1::JsonRow,
    },
    entities::{
        activity::{get_activity_feed, ActivityLogEntity},
        files::ensure_file_permission,
        planner::planner_allows,
        projects::ensure_project_access,
        tasks::{ensure_task_access, get_task_permission_associated_ids},
        users::{ensure_own_resource, ensure_permissions, has_permissions},
    },
    request::params::Columns,
    risk::{RiskEvent, RiskEventType},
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
    user_id: UserId,
    query: web::Query<ActivityQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let entity = serde_json::from_value::<ActivityLogEntity>(Value::String(query.entity.clone()))
        .map_err(|_| {
            LateriteApiError::with_status(
                StatusCode::BAD_REQUEST,
                LateriteError {
                    message: format!("Unknown activity entity '{}'", query.entity),
                    error: "invalid-entity".to_string(),
                },
            )
        })?;

    match entity {
        ActivityLogEntity::Task => {
            ensure_task_access(&state, Some(query.entity_id), *user_id).await?;
        }
        ActivityLogEntity::Project => {
            ensure_project_access(&state, query.entity_id, *user_id).await?;
        }
        ActivityLogEntity::Comment => {
            match Select::new("comments", &state)
                .columns(["comment_association_type", "comment_associated_id"])
                .filter(col("comment_id").eq(query.entity_id))
                .fetch_one::<(String, Uuid)>()
                .await
            {
                Ok((association_type, associated_id)) if association_type == "task" => {
                    ensure_task_access(&state, Some(associated_id), *user_id).await?;
                }
                Ok(_) => {
                    ensure_task_access(&state, None, *user_id).await?;
                }
                Err(e) if e.error == "row-not-found" => {
                    ensure_task_access(&state, None, *user_id).await?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        ActivityLogEntity::TaskSection => {
            match Select::new("task_sections", &state)
                .column("section_associated_id")
                .filter(col("section_id").eq(query.entity_id))
                .fetch_one::<(Uuid,)>()
                .await
            {
                Ok((associated_id,)) => {
                    let is_project = Select::new("projects", &state)
                        .filter(col("project_id").eq(associated_id))
                        .exists()
                        .await?;
                    if is_project {
                        ensure_project_access(&state, associated_id, *user_id).await?;
                    } else {
                        ensure_own_resource(&state, associated_id, *user_id).await?;
                    }
                }
                Err(e) if e.error == "row-not-found" => {
                    ensure_permissions(*user_id, &[], &["projects:read"], &state).await?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        ActivityLogEntity::File => {
            match ensure_file_permission(&state, *user_id, query.entity_id, "read").await {
                Ok(()) => {}
                Err(e) if e.error == "row-not-found" => {
                    ensure_permissions(*user_id, &[], &["files:read"], &state).await?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        ActivityLogEntity::Directory => {
            match Select::new("directories", &state)
                .column("directory_associated_id")
                .filter(col("directory_id").eq(query.entity_id))
                .fetch_one::<(Uuid,)>()
                .await
            {
                Ok((associated_id,)) => {
                    let resource_ids =
                        get_task_permission_associated_ids(&state, associated_id).await?;
                    ensure_permissions(*user_id, &resource_ids, &["files:read"], &state).await?;
                }
                Err(e) if e.error == "row-not-found" => {
                    ensure_permissions(*user_id, &[], &["files:read"], &state).await?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        ActivityLogEntity::PlannerEvent => {
            let owners: Vec<(Option<String>, Uuid)> = Select::new("event_associations", &state)
                .columns(["event_association_type", "event_association_associated_id"])
                .filter(col("event_association_event_id").eq(query.entity_id))
                .limit(100_000)
                .fetch_all::<(Option<String>, Uuid)>()
                .await?;

            let mut allowed = false;
            if owners.is_empty() {
                allowed = has_permissions(*user_id, &[], &["planner:read"], &state).await?;
            } else {
                for (association_type, owner) in &owners {
                    if planner_allows(
                        &state,
                        association_type.as_deref().unwrap_or(""),
                        *owner,
                        *user_id,
                        "read",
                    )
                    .await?
                    {
                        allowed = true;
                        break;
                    }
                }
            }

            if !allowed {
                RiskEvent {
                    event_type: RiskEventType::AccessDenied,
                    user_id: Some(*user_id),
                    ip: None,
                    resource_id: Some(query.entity_id),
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
        ActivityLogEntity::User => {
            ensure_permissions(*user_id, &[], &["users:read-permissions"], &state).await?;
        }
        ActivityLogEntity::EmailInvitation => {
            ensure_permissions(*user_id, &[], &["users:create"], &state).await?;

            match Select::new("email_invitations", &state)
                .columns([
                    "email_invitation_association_type",
                    "email_invitation_associated_id",
                ])
                .filter(col("email_invitation_id").eq(query.entity_id))
                .fetch_one::<(Option<String>, Option<Uuid>)>()
                .await
            {
                Ok((Some(association_type), Some(associated_id)))
                    if association_type == "project" =>
                {
                    ensure_permissions(
                        *user_id,
                        &[associated_id],
                        &["projects:manage-collaborators"],
                        &state,
                    )
                    .await?;
                }
                Ok(_) => {}
                Err(e) if e.error == "row-not-found" => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    let columns = query.columns.checked(ActivityLog::COLUMNS)?;
    let order_by = query.order_by.checked(ActivityLog::COLUMNS)?;

    let activity = Select::new("activity_log", &state)
        .columns(columns)
        .filter(col("log_entity").eq(entity.as_str()))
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
    user_id: UserId,
    params: web::Query<ActivityFeedParams>,
) -> Result<HttpResponse, LateriteApiError> {
    let limit = params.limit.unwrap_or(25);
    let offset = params.offset.unwrap_or(0);

    if !(1..=100).contains(&limit) || offset < 0 {
        return Ok(HttpResponse::BadRequest().json(LateriteError {
            message: format!("'limit' must be between 1 and 100 and 'offset' at least 0, got {limit} and {offset}"),
            error: "invalid-paging".to_string(),
        }));
    }

    let entries = get_activity_feed(&state, &user_id, limit, offset).await?;

    Ok(HttpResponse::Ok().json(entries))
}
