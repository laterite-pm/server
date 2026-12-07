// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! User-defined fields on the tasks of a project.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::prelude::FromRow;

mod config;
mod create;
mod delete;
pub mod options;
mod update;
mod utils;

pub use config::{validate_field_config, DateFieldConfig, OptionOrder, OptionsFieldConfig};
pub use create::{create_field, CreateFieldData};
pub use delete::delete_field;
pub use update::{update_field, UpdateFieldData};
pub use utils::get_field;

pub const FIELD_PERMISSIONS: &[&str] = &["read", "create", "update", "delete"];

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Text,
    Url,
    Number,
    Date,
    Checkbox,
    Select,
    Tags,
}

impl FieldType {
    pub fn as_str(&self) -> &'static str {
        match self {
            FieldType::Text => "text",
            FieldType::Url => "url",
            FieldType::Number => "number",
            FieldType::Date => "date",
            FieldType::Checkbox => "checkbox",
            FieldType::Select => "select",
            FieldType::Tags => "tags",
        }
    }

    pub fn has_options(&self) -> bool {
        matches!(self, FieldType::Select | FieldType::Tags)
    }
}

impl TryFrom<String> for FieldType {
    type Error = serde_json::Error;

    fn try_from(field_type: String) -> Result<Self, Self::Error> {
        serde_json::from_value(Value::String(field_type))
    }
}

#[derive(FromRow)]
pub struct Field {
    pub field_name: String,
    #[sqlx(try_from = "String")]
    pub field_type: FieldType,
    pub field_config: Option<Value>,
}

impl Field {
    /// Whether tasks hold a start and an end date for this date field. A
    /// config that doesn't parse counts as the default.
    pub fn is_date_range(&self) -> bool {
        self.field_type == FieldType::Date
            && self
                .field_config
                .clone()
                .and_then(|config| serde_json::from_value::<DateFieldConfig>(config).ok())
                .unwrap_or_default()
                .range
    }

    /// Whether the options of this select or tags field are ordered by name
    /// instead of by their order key.
    pub fn has_alphabetical_options(&self) -> bool {
        self.field_type.has_options()
            && self
                .field_config
                .clone()
                .and_then(|config| serde_json::from_value::<OptionsFieldConfig>(config).ok())
                .unwrap_or_default()
                .option_order
                == OptionOrder::Alphabetical
    }
}
