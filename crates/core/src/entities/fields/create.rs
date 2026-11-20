// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::Insert,
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        fields::{validate_field_config, FieldType},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

#[derive(Deserialize)]
pub struct CreateFieldData {
    pub field_name: String,
    pub field_type: FieldType,
    pub field_config: Option<Value>,
}

/// Creates a field for the given association and returns its ID.
pub async fn create_field(
    state: &AppState,
    association_type: &str,
    associated_id: &Uuid,
    data: &CreateFieldData,
    user_id: &Uuid,
) -> Result<Uuid, LateriteError> {
    ensure_permissions(*user_id, &[*associated_id], &["fields:create"], state).await?;

    if let Some(field_config) = &data.field_config {
        validate_field_config(data.field_type, field_config)?;
    }

    let (field_id,) = Insert::new("fields", state)
        .set("field_name", data.field_name.clone())
        .set("field_type", data.field_type.as_str().to_string())
        .set("field_config", data.field_config.clone())
        .set("field_association_type", association_type.to_string())
        .set("field_associated_id", *associated_id)
        .returning("field_id")
        .fetch_one::<(Uuid,)>()
        .await?;

    let log_entity: ActivityLogEntity = serde_json::from_value(json!(association_type))?;

    CreateActivityLogData {
        log_entity,
        log_action: "create-field".to_string(),
        log_entity_id: *associated_id,
        log_associated_id: None,
        log_meta: Some(json!({
            "field_id": field_id,
            "field_name": data.field_name,
            "field_type": data.field_type,
        })),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(field_id)
}
