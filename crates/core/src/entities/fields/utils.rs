// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use uuid::Uuid;

use crate::{
    database::query::{col, Select},
    entities::fields::Field,
    utils::error::LateriteError,
    AppState,
};

pub async fn get_field(
    state: &AppState,
    field_id: &Uuid,
    association_type: &str,
    associated_ids: &[Uuid],
) -> Result<Field, LateriteError> {
    if associated_ids.is_empty() {
        return Err(LateriteError {
            message: format!("Field with ID '{}' does not exist", field_id),
            error: "field-not-found".to_string(),
        });
    }

    Select::new("fields", state)
        .columns(["field_name", "field_type", "field_config"])
        .filter(col("field_id").eq(*field_id))
        .filter(col("field_association_type").eq(association_type.to_string()))
        .filter(col("field_associated_id").in_values(associated_ids))
        .fetch_one::<Field>()
        .await
        .map_err(|e| {
            if e.error == "row-not-found" {
                LateriteError {
                    message: format!("Field with ID '{}' does not exist", field_id),
                    error: "field-not-found".to_string(),
                }
            } else {
                e
            }
        })
}
