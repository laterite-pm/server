// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{http::StatusCode, web, Scope};
use serde::Deserialize;
use uuid::Uuid;

use crate::error::LateriteApiError;
use laterite_core::{
    entities::projects::ensure_project_access,
    risk::{RiskEvent, RiskEventType},
    utils::error::LateriteError,
    AppState,
};

mod query;
mod select;
mod utils;

pub mod assignee;
pub mod due;
pub mod field;
pub mod section;
pub mod status;

pub(crate) use query::attach_field_values;
use query::{GroupsQuery, TasksQuery};
pub(crate) use select::project_association;
use select::{grouped_tasks, USER_COLUMNS};

pub fn task_group_router() -> Scope {
    web::scope("group")
        .service(
            web::scope("section/associated/{association_type}/{associated_id}")
                .service(section::get_tasks_by_section)
                .service(section::get_additional_section_tasks),
        )
        .service(
            web::scope("status/associated/{association_type}/{associated_id}")
                .service(status::get_tasks_by_status)
                .service(status::get_additional_status_tasks),
        )
        .service(
            web::scope("assignee/associated/{association_type}/{associated_id}")
                .service(assignee::get_tasks_by_assignee)
                .service(assignee::get_additional_assignee_tasks),
        )
        .service(
            web::scope("due/associated/{association_type}/{associated_id}")
                .service(due::get_tasks_by_due)
                .service(due::get_additional_due_tasks),
        )
        .service(
            web::scope("field/{field_id}/associated/{association_type}/{associated_id}")
                .service(field::get_tasks_by_field)
                .service(field::get_additional_field_tasks),
        )
}

/// Stands in for the group of tasks without a status, assignee or field
/// option, which has no id.
const NO_GROUP: &str = "none";

#[derive(Deserialize)]
struct GroupPath {
    association_type: TaskAssociationType,
    associated_id: Uuid,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum TaskAssociationType {
    Project,
    Assignee,
}

impl std::fmt::Display for TaskAssociationType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TaskAssociationType::Project => write!(f, "project"),
            TaskAssociationType::Assignee => write!(f, "assignee"),
        }
    }
}

impl TaskAssociationType {
    /// Statuses belong to a project, so an assignee view reads them from the
    /// task's first project association instead of its own.
    fn association_source(&self) -> &'static str {
        match self {
            TaskAssociationType::Assignee => "extra_assoc",
            TaskAssociationType::Project => "task_associations",
        }
    }
}

/// Ensures the caller may read grouped task lists for `(association_type, associated_id)`.
async fn ensure_group_access(
    state: &AppState,
    association_type: &TaskAssociationType,
    associated_id: Uuid,
    user_id: Uuid,
) -> Result<(), LateriteError> {
    match association_type {
        TaskAssociationType::Project => ensure_project_access(state, associated_id, user_id).await,
        TaskAssociationType::Assignee => {
            if associated_id == user_id {
                return Ok(());
            }

            RiskEvent {
                event_type: RiskEventType::AccessDenied,
                user_id: Some(user_id),
                ip: None,
                resource_id: Some(associated_id),
                meta: None,
            }
            .record(state)
            .await;

            Err(LateriteError {
                message: "You do not have permission to access this resource".to_string(),
                error: "insufficient-permissions".to_string(),
            })
        }
    }
}

/// A group id from a path: a uuid, or [`NO_GROUP`] for the id-less group.
/// Anything else is a 400 naming `kind` ("status", "user", "option").
fn parse_group_id(raw: &str, kind: &str) -> Result<Option<Uuid>, LateriteApiError> {
    if raw == NO_GROUP {
        return Ok(None);
    }

    Uuid::parse_str(raw).map(Some).map_err(|_| {
        LateriteApiError::with_status(
            StatusCode::BAD_REQUEST,
            LateriteError {
                message: format!("'{raw}' is not a {kind} id, nor '{NO_GROUP}'"),
                error: format!("invalid-{kind}-id"),
            },
        )
    })
}
