// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_macros::optional_fields;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Join, Order, Select, Update},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        projects::ensure_project_access,
        tasks::{get_task_permission_associated_ids, task_exists, TaskAssociation},
        users::{ensure_own_resource, ensure_permissions},
    },
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct SetTaskOrderData {
    previous_order_key: Option<String>,
    next_order_key: Option<String>,
    associated_id: Uuid,

    #[serde(skip_serializing_if = "Option::is_none")]
    section_id: Option<Uuid>,
}

#[optional_fields]
#[derive(FromRow, Deserialize)]
struct TaskSection {
    task_association_section_id: Option<Uuid>,
    section_name: Option<String>,
    section_color: Option<String>,
}

/// Updates the order and optionally the section of a task association in the database.
///
/// # Arguments
///
/// * `state` - Application state
/// * `task_id` - The UUID of the task to update
/// * `user_id` - The UUID of the user making the update
/// * `data` - Order and section data containing previous/next order keys and optional section ID
///
/// # Returns
///
/// * `Result<(), LateriteError>` - Returns `Ok(())` on success or a `LateriteError` on failure.
pub async fn set_task_order(
    state: &AppState,
    task_id: &Uuid,
    user_id: &Uuid,
    data: &SetTaskOrderData,
) -> Result<(), LateriteError> {
    task_exists(state, *task_id).await?;

    let association_type = Select::new("task_associations", state)
        .column("task_association_type")
        .filter(col("task_association_task_id").eq(*task_id))
        .filter(col("task_association_associated_id").eq(data.associated_id))
        .filter(col("task_association_type").in_values(&["project", "assignee"]))
        .limit(1)
        .fetch_all::<(String,)>()
        .await?
        .into_iter()
        .next()
        .map(|(kind,)| kind);

    let association_type = match association_type.as_deref() {
        Some("project") => {
            ensure_project_access(state, data.associated_id, *user_id).await?;
            let resource_ids = get_task_permission_associated_ids(state, *task_id).await?;
            ensure_permissions(*user_id, &resource_ids, &["tasks:update"], state).await?;
            "project"
        }
        Some("assignee") => {
            ensure_own_resource(state, data.associated_id, *user_id).await?;
            "assignee"
        }
        _ => {
            // Check task update permission before disclosing that no matching
            // list association exists for a foreign `associated_id`.
            if data.associated_id != *user_id {
                let resource_ids = get_task_permission_associated_ids(state, *task_id).await?;
                ensure_permissions(*user_id, &resource_ids, &["tasks:update"], state).await?;
            }

            return Err(LateriteError {
                message: format!(
                    "Task '{}' is not associated with '{}'",
                    task_id, data.associated_id
                ),
                error: "task-association-not-found".to_string(),
            });
        }
    };

    // Determine if the order actually has to be updated
    if data.previous_order_key.is_none()
        && data.next_order_key.is_none()
        && data.section_id.is_none()
    {
        return Ok(());
    }

    let order_key = match (
        data.previous_order_key.as_deref(),
        data.next_order_key.as_deref(),
        data.section_id,
    ) {
        // Section move without a position: place the task at the end of the target section
        (None, None, Some(section_id)) => {
            let last = Select::new("task_associations", state)
                .column("task_association_order_key")
                .filter(col("task_association_associated_id").eq(data.associated_id))
                .filter(col("task_association_type").eq(association_type))
                .filter(col("task_association_section_id").eq(section_id))
                .filter(col("task_association_task_id").ne(*task_id))
                .filter(col("task_association_order_key").is_not_null())
                .order_by(vec!["task_association_order_key".to_string()])
                .order(Order::Desc)
                .collate("C".to_string())
                .fetch_one::<TaskAssociation>()
                .await;

            match last {
                Ok(a) => generate_key_between(a.task_association_order_key.as_deref(), None)?,
                Err(e) if e.error == "row-not-found" => generate_key_between(None, None)?,
                Err(e) => return Err(e),
            }
        }
        (prev, next, _) => generate_key_between(prev, next)?,
    };

    let mut q = Update::new("task_associations", state)
        .filter(col("task_association_associated_id").eq(data.associated_id))
        .filter(col("task_association_task_id").eq(*task_id))
        .filter(col("task_association_type").eq(association_type))
        .set("task_association_order_key", order_key);

    let mut activity_log: Option<CreateActivityLogData> = None;
    if let Some(section_id) = data.section_id {
        q = q.set("task_association_section_id", section_id);

        let old_section = match Select::new("task_associations", state)
            .column("task_association_section_id")
            .join(Some(
                Join::left("task_sections", "task_association_section_id", "section_id")
                    .columns(["section_name", "section_color"]),
            ))
            .filter(col("task_association_associated_id").eq(data.associated_id))
            .filter(col("task_association_task_id").eq(*task_id))
            .filter(col("task_association_type").eq(association_type))
            .fetch_one::<TaskSection>()
            .await
        {
            Ok(s) => Some(s),
            Err(_) => {
                // TODO: The error here should in the future be logged in error log
                None
            }
        };

        let new_section = match Select::new("task_sections", &state)
            .column("section_name")
            .column("section_color")
            .filter(col("section_id").eq(section_id))
            .fetch_one::<TaskSection>()
            .await
        {
            Ok(s) => Some(s),
            Err(_) => {
                // TODO: The error here should in the future be logged in error log
                None
            }
        };

        activity_log = Some(CreateActivityLogData {
            log_entity: ActivityLogEntity::Task,
            log_action: "section-move".to_string(),
            log_entity_id: task_id.clone(),
            log_associated_id: Some(data.associated_id.clone()),
            log_meta: Some({
                let mut map = serde_json::Map::new();
                map.insert("associated_id".to_string(), json!(data.associated_id));

                if let Some(old) = old_section {
                    let mut from = serde_json::Map::new();
                    if let Some(id) = old.task_association_section_id {
                        from.insert("section_id".to_string(), json!(id));
                    }
                    if let Some(name) = old.section_name {
                        from.insert("section_name".to_string(), json!(name));
                    }
                    if let Some(color) = old.section_color {
                        from.insert("section_color".to_string(), json!(color));
                    }
                    if !from.is_empty() {
                        map.insert("from".to_string(), json!(from));
                    }
                }
                let mut to = serde_json::Map::new();
                to.insert("section_id".to_string(), json!(section_id));

                if let Some(new) = new_section {
                    if let Some(name) = new.section_name {
                        to.insert("section_name".to_string(), json!(name));
                    }
                    if let Some(color) = new.section_color {
                        to.insert("section_color".to_string(), json!(color));
                    }
                    if !to.is_empty() {
                        map.insert("to".to_string(), json!(to));
                    }
                }
                json!(map)
            }),
            log_user_id: Actor::user(user_id.clone())?,
        });
    }

    q.execute().await?;

    if let Some(activity_log) = activity_log {
        activity_log.insert(state).await?;
    }

    Ok(())
}
