// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::json;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Delete},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        fields::{get_field, options::get_field_option},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

/// Deletes an option, and through the foreign key every value that uses it.
/// The association and field arguments scope the delete so an option can only
/// be removed through the field it belongs to.
pub async fn delete_field_option(
    state: &AppState,
    association_type: &str,
    associated_id: &Uuid,
    field_id: &Uuid,
    option_id: &Uuid,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    ensure_permissions(*user_id, &[*associated_id], &["fields:update"], state).await?;

    let field = get_field(state, field_id, association_type, &[*associated_id]).await?;
    let option = get_field_option(state, field_id, option_id).await?;

    Delete::new("field_options", state)
        .filter(col("option_id").eq(*option_id))
        .execute()
        .await?;

    let log_entity: ActivityLogEntity = serde_json::from_value(json!(association_type))?;

    CreateActivityLogData {
        log_entity,
        log_action: "delete-field-option".to_string(),
        log_entity_id: *associated_id,
        log_associated_id: None,
        log_meta: Some(json!({
            "field_id": field_id,
            "field_name": field.field_name,
            "option_id": option_id,
            "option_name": option.option_name,
        })),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}
