// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    entities::{
        files::NoteAssociationType, tasks::get_task_permission_associated_ids,
        users::has_permissions,
    },
    risk::{RiskEvent, RiskEventType},
    utils::LateriteError,
    AppState,
};

#[derive(FromRow)]
struct FileAssociation {
    file_association_associated_id: Uuid,
    file_association_type: NoteAssociationType,
}

/// Files attached to a task also accept grants on any project or user the task
/// is associated with.
pub async fn file_permission_resource_ids(
    state: &AppState,
    association_type: &NoteAssociationType,
    associated_id: Uuid,
) -> Result<Vec<Uuid>, LateriteError> {
    match association_type {
        NoteAssociationType::Project => Ok(vec![associated_id]),
        NoteAssociationType::Task => get_task_permission_associated_ids(state, associated_id).await,
    }
}

/// Passes when the user created the file, or when any of its associations
/// grants `files:{action}` (e.g. "read" -> "files:read").
pub async fn ensure_file_permission(
    state: &AppState,
    user_id: Uuid,
    file_id: Uuid,
    action: &str,
) -> Result<(), LateriteError> {
    let (file_user_id,) = Select::new("files", state)
        .column("file_user_id")
        .filter(col("file_id").eq(file_id))
        .fetch_one::<(Uuid,)>()
        .await?;

    if file_user_id == user_id {
        return Ok(());
    }

    let associations = Select::new("file_associations", state)
        .columns(["file_association_associated_id", "file_association_type"])
        .filter(col("file_association_file_id").eq(file_id))
        .filter(col("file_association_type").in_values(&["project", "task"]))
        .filter(col("file_association_associated_id").is_not_null())
        .limit(100_000)
        .fetch_all::<FileAssociation>()
        .await?;

    let mut resource_ids = Vec::new();
    for association in associations {
        resource_ids.extend(
            file_permission_resource_ids(
                state,
                &association.file_association_type,
                association.file_association_associated_id,
            )
            .await?,
        );
    }

    if has_permissions(user_id, &resource_ids, &[&format!("files:{action}")], state).await? {
        return Ok(());
    }

    RiskEvent {
        event_type: RiskEventType::AccessDenied,
        user_id: Some(user_id),
        ip: None,
        resource_id: Some(file_id),
        meta: None,
    }
    .record(state)
    .await;

    Err(LateriteError {
        message: "You do not have permission to perform this action".to_string(),
        error: "insufficient-permissions".to_string(),
    })
}
