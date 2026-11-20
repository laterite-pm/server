// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde_json::json;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Delete},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        fields::get_field,
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

/// Deletes a field, and through the foreign keys its options and every value
/// tasks hold for it. The association arguments scope the delete so a field
/// can only be removed through the association it belongs to.
pub async fn delete_field(
    state: &AppState,
    field_id: &Uuid,
    association_type: &str,
    associated_id: &Uuid,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    ensure_permissions(*user_id, &[*associated_id], &["fields:delete"], state).await?;

    let field = get_field(state, field_id, association_type, &[*associated_id]).await?;

    Delete::new("fields", state)
        .filter(col("field_id").eq(*field_id))
        .execute()
        .await?;

    let log_entity: ActivityLogEntity = serde_json::from_value(json!(association_type))?;

    CreateActivityLogData {
        log_entity,
        log_action: "delete-field".to_string(),
        log_entity_id: *associated_id,
        log_associated_id: None,
        log_meta: Some(json!({
            "field_id": field_id,
            "field_name": field.field_name,
            "field_type": field.field_type,
        })),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}
