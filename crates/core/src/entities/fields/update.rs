// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Update},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        fields::{get_field, validate_field_config},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

/// Has no `field_type`: values are stored per type, so a field keeps the type
/// it was created with. A body that carries one is rejected.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateFieldData {
    pub field_name: Option<String>,
    pub field_config: Option<Value>,
}

/// Updates the non-null fields of `data` on a field. `field_config` replaces
/// the settings as a whole and has to fit the type of the field. The association
/// arguments scope the update so a field can only be changed through the
/// association it belongs to.
pub async fn update_field(
    state: &AppState,
    field_id: &Uuid,
    association_type: &str,
    associated_id: &Uuid,
    user_id: &Uuid,
    data: &UpdateFieldData,
) -> Result<(), LateriteError> {
    ensure_permissions(*user_id, &[*associated_id], &["fields:update"], state).await?;

    let field = get_field(state, field_id, association_type, &[*associated_id]).await?;

    let mut update = Update::new("fields", state).filter(col("field_id").eq(*field_id));
    let mut changes = serde_json::Map::new();

    if let Some(field_name) = &data.field_name {
        update = update.set("field_name", field_name.clone());
        changes.insert(
            "field_name".to_string(),
            json!({"from": field.field_name, "to": field_name}),
        );
    }

    if let Some(field_config) = &data.field_config {
        validate_field_config(field.field_type, field_config)?;

        update = update.set("field_config", field_config.clone());
        changes.insert(
            "field_config".to_string(),
            json!({"from": field.field_config, "to": field_config}),
        );
    }

    if changes.is_empty() {
        return Err(LateriteError {
            message: "The body does not contain any data.".to_string(),
            error: "empty-body".to_string(),
        });
    }

    update.execute().await?;

    let log_entity: ActivityLogEntity = serde_json::from_value(json!(association_type))?;

    CreateActivityLogData {
        log_entity,
        log_action: "update-field".to_string(),
        log_entity_id: *associated_id,
        log_associated_id: None,
        log_meta: Some(json!({
            "field_id": field_id,
            "changes": changes,
        })),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}
