// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::query::{col, Insert, Order, Select},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        fields::get_field,
        users::ensure_permissions,
    },
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

#[derive(Deserialize)]
pub struct CreateFieldOptionData {
    pub option_name: String,
    pub option_color: Option<String>,
    pub option_icon: Option<String>,
    pub previous_order_key: Option<String>,
    pub next_order_key: Option<String>,
}

/// Creates an option on a select or tags field and returns its ID.
///
/// When no order keys are provided, the option is placed after the field's
/// current last option.
pub async fn create_field_option(
    state: &AppState,
    association_type: &str,
    associated_id: &Uuid,
    field_id: &Uuid,
    data: &CreateFieldOptionData,
    user_id: &Uuid,
) -> Result<Uuid, LateriteError> {
    ensure_permissions(*user_id, &[*associated_id], &["fields:update"], state).await?;

    let field = get_field(state, field_id, association_type, &[*associated_id]).await?;

    if !field.field_type.has_options() {
        return Err(LateriteError {
            message: format!(
                "Field '{}' is a {} field, which does not support options",
                field_id,
                field.field_type.as_str()
            ),
            error: "field-options-not-supported".to_string(),
        });
    }

    let mut previous_order_key = data.previous_order_key.clone();
    if previous_order_key.is_none() && data.next_order_key.is_none() {
        previous_order_key = Select::new("field_options", state)
            .column("option_order_key")
            .filter(col("option_field_id").eq(*field_id))
            .order_by(vec!["option_order_key".to_string()])
            .order(Order::Desc)
            .collate("C".to_string())
            .fetch_one::<(String,)>()
            .await
            .ok()
            .map(|(order_key,)| order_key);
    }

    let (option_id,) = Insert::new("field_options", state)
        .set("option_field_id", *field_id)
        .set("option_name", data.option_name.clone())
        .set("option_color", data.option_color.clone())
        .set("option_icon", data.option_icon.clone())
        .set(
            "option_order_key",
            generate_key_between(
                previous_order_key.as_deref(),
                data.next_order_key.as_deref(),
            )?,
        )
        .returning("option_id")
        .fetch_one::<(Uuid,)>()
        .await?;

    let log_entity: ActivityLogEntity = serde_json::from_value(json!(association_type))?;

    CreateActivityLogData {
        log_entity,
        log_action: "create-field-option".to_string(),
        log_entity_id: *associated_id,
        log_associated_id: None,
        log_meta: Some(json!({
            "field_id": field_id,
            "field_name": field.field_name,
            "option_id": option_id,
            "option_name": data.option_name,
        })),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(option_id)
}
