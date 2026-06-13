// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    utils::error::LateriteError,
    AppState,
    {
        actor::Actor,
        database::query::{col, Insert, Select},
        entities::{
            activity::{ActivityLogEntity, CreateActivityLogData},
            tasks::get_task_permission_associated_ids,
            users::ensure_permissions,
        },
    },
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CreateDirectoryData {
    pub directory_name: String,
    pub directory_associated_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory_parent_id: Option<Uuid>,
}

#[derive(FromRow)]
struct ReturningDirectory {
    directory_id: Uuid,
}

/// Creates a directory and its backing `lt_resources` row.
///
/// A directory is either nested under another directory (`directory_parent_id`)
/// or lives at the root of its owning resource (`directory_associated_id`). The
/// database enforces name uniqueness within each parent and within each root.
///
/// Returns the generated `directory_id`.
pub async fn create_directory(
    state: &AppState,
    user_id: &Uuid,
    data: &CreateDirectoryData,
) -> Result<Uuid, LateriteError> {
    let resource_ids =
        get_task_permission_associated_ids(state, data.directory_associated_id).await?;

    ensure_permissions(*user_id, &resource_ids, &["files:create"], state).await?;

    if let Some(parent_id) = data.directory_parent_id {
        match Select::new("directories", state)
            .column("directory_id")
            .filter(col("directory_id").eq(parent_id))
            .filter(col("directory_associated_id").eq(data.directory_associated_id))
            .fetch_one::<(Uuid,)>()
            .await
        {
            Ok(_) => (),
            Err(e) if e.error == "row-not-found" => {
                return Err(LateriteError {
                    message: format!(
                        "Directory with ID '{parent_id}' does not exist on '{}'",
                        data.directory_associated_id
                    ),
                    error: "parent-directory-not-found".to_string(),
                })
            }
            Err(e) => return Err(e),
        }
    }

    let directory = Insert::new("directories", state)
        .set("directory_name", data.directory_name.clone())
        .set("directory_associated_id", data.directory_associated_id)
        .set("directory_parent_id", data.directory_parent_id)
        .entity_column("directory_id")
        .returning("directory_id")
        .fetch_one::<ReturningDirectory>()
        .await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Directory,
        log_action: "create".to_string(),
        log_entity_id: directory.directory_id,
        log_associated_id: Some(data.directory_associated_id),
        log_meta: None,
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(directory.directory_id)
}
