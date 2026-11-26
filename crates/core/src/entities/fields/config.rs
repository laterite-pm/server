// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! The settings a field holds in `field_config`, which differ per field type.

use serde::Deserialize;
use serde_json::Value;

use crate::{entities::fields::FieldType, utils::error::LateriteError};

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct DateFieldConfig {
    #[serde(default)]
    pub range: bool,
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum OptionOrder {
    #[default]
    Custom,
    Alphabetical,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct OptionsFieldConfig {
    #[serde(default)]
    pub option_order: OptionOrder,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyFieldConfig {}

/// Rejects a `field_config` holding a setting the field type doesn't have, or
/// a value a setting can't take.
pub fn validate_field_config(
    field_type: FieldType,
    field_config: &Value,
) -> Result<(), LateriteError> {
    let config = field_config.clone();
    let parsed = match field_type {
        _ if field_config.is_null() => Ok(()),
        FieldType::Date => serde_json::from_value::<DateFieldConfig>(config).map(|_| ()),
        FieldType::Select | FieldType::Tags => {
            serde_json::from_value::<OptionsFieldConfig>(config).map(|_| ())
        }
        _ => serde_json::from_value::<EmptyFieldConfig>(config).map(|_| ()),
    };

    parsed.map_err(|e| LateriteError {
        message: format!(
            "Not a valid config for a {} field: {e}",
            field_type.as_str()
        ),
        error: "invalid-field-config".to_string(),
    })
}
