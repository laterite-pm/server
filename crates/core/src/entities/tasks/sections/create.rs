// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    {
        entities::activity::{ActivityLogEntity, CreateActivityLogData},
        actor::Actor,
        database::query::{col, Insert, Order, Select},
        entities::tasks::TaskSection,
    },
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct CreateTaskSectionData {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section_id: Option<String>,
    pub section_name: String,
    pub section_associated_id: Uuid,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_order_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_order_key: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub section_color: Option<String>,
}

#[derive(FromRow)]
struct ReturningTaskSection {
    section_id: Uuid,
}

/// Creates a new task section in the database.
///
/// Callers authorize: the API handler runs `ensure_section_access` first, and
/// internal callers create sections of resources they are already writing to.
///
/// # Arguments
///
/// * `app_data` - Application state.
/// * `data` - Section data to be inserted into the database.
/// * `user_id` - The ID of the user creating the section.
///
/// # Returns
///
/// * `Result<String, LateriteError>` - Returns the generated section ID on success, or a `LateriteError` on failure.
///
/// # Example
///
/// ```rust
/// let section_data = NewTaskSectionData {
///     section_id: None,
///     section_name: "Pre Production".to_string(),
///     section_description: Some("This is a section description".to_string()),
///     section_order_key: 1,
///     // ... other fields ...
/// };
///
/// let user_id = "user_123".to_string();
///
/// match new_section(&app_data, &section_data, user_id).await {
///     Ok(section_id) => println!("Created section with ID: {}", section_id),
///     Err(e) => eprintln!("Failed to create section: {}", e),
/// }
/// ```
pub async fn create_task_section(
    state: &AppState,
    data: &CreateTaskSectionData,
    write_activity_log: bool,
    user_id: &Uuid,
) -> Result<Uuid, LateriteError> {
    let order_key = if data.previous_order_key.is_none() && data.next_order_key.is_none() {
        match Select::new("task_sections", state)
            .column("section_order_key")
            .filter(col("section_associated_id").eq(data.section_associated_id))
            .filter(col("section_order_key").is_not_null())
            .order_by(vec!["section_order_key".to_string()])
            .order(Order::Desc)
            .collate("C".to_string())
            .fetch_one::<TaskSection>()
            .await
        {
            Ok(f) => generate_key_between(f.section_order_key.as_deref(), None)?,
            Err(e) if e.error == "row-not-found" => generate_key_between(None, None)?,
            Err(e) => return Err(e),
        }
    } else {
        generate_key_between(
            data.previous_order_key.as_deref(),
            data.next_order_key.as_deref(),
        )?
    };

    let section = Insert::new("task_sections", &state)
        .set("section_name", data.section_name.clone())
        .set("section_associated_id", data.section_associated_id)
        .set("section_order_key", order_key)
        .set("section_color", data.section_color.clone())
        .entity_column("section_id")
        .returning("section_id")
        .fetch_one::<ReturningTaskSection>()
        .await?;

    if write_activity_log {
        CreateActivityLogData {
            log_entity: ActivityLogEntity::TaskSection,
            log_action: "create".to_string(),
            log_entity_id: section.section_id,
            log_associated_id: Some(data.section_associated_id),
            log_meta: None,
            log_user_id: Actor::user(*user_id)?,
        }
        .insert(state)
        .await?;
    }

    Ok(section.section_id)
}
