// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        actor::Actor,
        database::query::{col, Insert, Order, Select},
        entities::tasks::{
            create_task_association, CreateTaskAssociationData, Task, TaskCollaborators,
        },
    },
};

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "lowercase")]
enum OrderPosition {
    Start,
    End,
}

#[derive(FromRow, Debug)]
struct ReturningTask {
    task_id: Uuid,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CreateTaskData {
    task_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    task_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    task_status: Option<Uuid>,

    #[serde(skip_serializing_if = "Option::is_none")]
    associated_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    section_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    association_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    order_position: Option<OrderPosition>,
}

/// Creates a new task in the database.
///
/// # Arguments
///
/// * `app_data` - Application state
/// * `data` - Task data to be inserted into the database.
///
/// # Returns
///
/// * `Result<String, LateriteError>` - Returns the generated task ID on success or a LateriteError on failure.
///
/// # Example
///
/// ```
/// let task_data = CreateTaskData {
///     task_name: "Finish Pre Production".to_string(),
///     task_description: Some("This is a description".to_string()),
///     task_status: Some(status_id),
/// };
///
/// match create_task(&app_data, &task_data).await {
///     Ok(task_id) => println!("Created task with ID: {}", task_id),
///     Err(e) => eprintln!("Failed to create task: {}", e),
/// }
/// ```
pub async fn create_task(
    state: &AppState,
    data: &CreateTaskData,
    user_id: Uuid,
) -> Result<Uuid, LateriteError> {
    let order_position = match data.order_position.clone() {
        Some(p) => p,
        None => OrderPosition::End,
    };

    let order_key = match data.associated_id {
        Some(associated_id) => {
            // Order keys only sort correctly byte-wise, hence COLLATE "C"
            let mut neighbor = Select::new("task_associations", state)
                .column("task_association_order_key")
                .filter(col("task_association_associated_id").eq(associated_id))
                .filter(col("task_association_order_key").is_not_null())
                .order_by(vec!["task_association_order_key".to_string()])
                .collate("C".to_string());

            neighbor = match data.association_type.clone() {
                Some(t) => neighbor.filter(col("task_association_type").eq(t)),
                None => neighbor.filter(col("task_association_type").is_null()),
            };
            neighbor = match data.section_id {
                Some(s) => neighbor.filter(col("task_association_section_id").eq(s)),
                None => neighbor.filter(col("task_association_section_id").is_null()),
            };
            if order_position == OrderPosition::End {
                neighbor = neighbor.order(Order::Desc);
            }

            let key = match neighbor.fetch_one::<Task>().await {
                Ok(first) => match order_position {
                    OrderPosition::Start => {
                        generate_key_between(None, first.task_association_order_key.as_deref())?
                    }
                    OrderPosition::End => {
                        generate_key_between(first.task_association_order_key.as_deref(), None)?
                    }
                },
                Err(e) if e.error == "row-not-found" => generate_key_between(None, None)?,
                Err(e) => return Err(e),
            };

            Some(key)
        }
        None => None,
    };

    let task = Insert::new("tasks", state)
        .set("task_name", data.task_name.clone())
        .set("task_description", data.task_description.clone())
        .set("task_creator_id", user_id)
        .entity_column("task_id")
        .returning("task_id")
        .fetch_one::<ReturningTask>()
        .await?;

    // Create task association
    if let Some(associated_id) = data.associated_id {
        create_task_association(
            state,
            &CreateTaskAssociationData {
                task_association_task_id: task.task_id,
                task_association_associated_id: associated_id,
                task_association_order_key: order_key,
                task_association_section_id: data.section_id,
                task_association_type: data.association_type.clone(),
            },
        )
        .await?;
    }

    // Add creator as collaborator
    TaskCollaborators::new(task.task_id, user_id, vec![user_id])
        .create(state)
        .await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Task,
        log_action: "create".to_string(),
        log_entity_id: task.task_id,
        log_associated_id: data.associated_id,
        log_meta: None,
        log_user_id: Actor::user(user_id)?,
    }
    .insert(state)
    .await?;

    Ok(task.task_id)
}
