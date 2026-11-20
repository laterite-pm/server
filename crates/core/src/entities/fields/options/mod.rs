// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! The options a select or tags field offers.

use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    utils::error::LateriteError,
    AppState,
};

mod create;
mod delete;
mod update;

pub use create::{create_field_option, CreateFieldOptionData};
pub use delete::delete_field_option;
pub use update::{update_field_option, UpdateFieldOptionData};

#[derive(FromRow)]
struct FieldOption {
    option_name: String,
    option_color: Option<String>,
    option_icon: Option<String>,
    option_order_key: String,
}

/// Not found when the option belongs to another field.
async fn get_field_option(
    state: &AppState,
    field_id: &Uuid,
    option_id: &Uuid,
) -> Result<FieldOption, LateriteError> {
    Select::new("field_options", state)
        .columns(["option_name", "option_color", "option_icon", "option_order_key"])
        .filter(col("option_id").eq(*option_id))
        .filter(col("option_field_id").eq(*field_id))
        .fetch_one::<FieldOption>()
        .await
        .map_err(|e| {
            if e.error == "row-not-found" {
                LateriteError {
                    message: format!("Option with ID '{}' does not exist", option_id),
                    error: "option-not-found".to_string(),
                }
            } else {
                e
            }
        })
}
