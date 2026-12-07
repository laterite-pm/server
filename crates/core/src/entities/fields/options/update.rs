// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Update},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        fields::{get_field, options::get_field_option},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

#[derive(Deserialize)]
pub struct UpdateFieldOptionData {
    pub option_name: Option<String>,
    pub option_color: Option<String>,
    pub option_icon: Option<String>,
    pub option_order_key: Option<String>,
}

/// Updates the non-null fields of `data` on an option. The association and
/// field arguments scope the update so an option can only be changed through
/// the field it belongs to.
pub async fn update_field_option(
    state: &AppState,
    association_type: &str,
    associated_id: &Uuid,
    field_id: &Uuid,
    option_id: &Uuid,
    user_id: &Uuid,
    data: &UpdateFieldOptionData,
) -> Result<(), LateriteError> {
    ensure_permissions(*user_id, &[*associated_id], &["fields:update"], state).await?;

    let field = get_field(state, field_id, association_type, &[*associated_id]).await?;
    let option = get_field_option(state, field_id, option_id).await?;

    let mut update = Update::new("field_options", state).filter(col("option_id").eq(*option_id));
    let mut changes = serde_json::Map::new();

    for (column, from, to) in [
        ("option_name", Some(option.option_name), &data.option_name),
        ("option_color", option.option_color, &data.option_color),
        ("option_icon", option.option_icon, &data.option_icon),
        ("option_order_key", Some(option.option_order_key), &data.option_order_key),
    ] {
        if let Some(to) = to {
            update = update.set(column, to.clone());
            changes.insert(column.to_string(), json!({"from": from, "to": to}));
        }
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
        log_action: "update-field-option".to_string(),
        log_entity_id: *associated_id,
        log_associated_id: None,
        log_meta: Some(json!({
            "field_id": field_id,
            "field_name": field.field_name,
            "option_id": option_id,
            "changes": changes,
        })),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}
