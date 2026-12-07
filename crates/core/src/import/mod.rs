// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Creates entities from the documents `export` produces. Every row gets a new
//! id, and the keys inside descriptions, comments, page meta and field values
//! are rewritten to match.

mod project;
mod task;

use std::collections::HashMap;

use serde_json::Value;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{database::query::Insert, utils::error::LateriteError, AppState};

pub use project::{import_project, ProjectImport};
pub use task::{import_task, TaskImport};

fn remap_keys(value: &mut Value, keys: &HashMap<Uuid, Uuid>) {
    match value {
        Value::String(text) => {
            if let Some(id) = Uuid::parse_str(text).ok().and_then(|key| keys.get(&key)) {
                *text = id.to_string();
            }

            // A page sorts its tasks on a field as `field.<field id>`.
            if let Some(id) = text
                .strip_prefix("field.")
                .and_then(|key| Uuid::parse_str(key).ok())
                .and_then(|key| keys.get(&key))
            {
                *text = format!("field.{id}");
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| remap_keys(item, keys)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|field| remap_keys(field, keys)),
        _ => {}
    }
}

/// `Insert::entity_column` generates the id itself, while an import needs the
/// id before the row exists to rewrite the keys pointing at it.
async fn insert_resource(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    resource_id: Uuid,
    resource_type: &str,
) -> Result<(), LateriteError> {
    Insert::new("resources", state)
        .set("resource_id", resource_id)
        .set("resource_type", resource_type.to_string())
        .execute_with(&mut **tx)
        .await
}
