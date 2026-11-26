// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! The values tasks hold for the custom fields of their project.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{from_value, json, Map, Value};
use uuid::Uuid;

use crate::{
    actor::Actor,
    database::{
        query::{col, Delete, Insert, Select},
    },
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        fields::{get_field, Field, FieldType},
        tasks::{get_task_ancestor_ids, get_task_permission_associated_ids, task_exists},
        users::ensure_permissions,
    },
    utils::error::LateriteError,
    AppState,
};

/// The value of a date field that holds a range.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DateRangeValue {
    start: DateTime<Utc>,
    #[serde(default)]
    end: Option<DateTime<Utc>>,
}

/// The rows holding `value` for a field on a task association, next to the
/// ids of the options it picks. A null value gives no rows. `None` when the
/// value doesn't fit the type of the field. Whether the options are ones of
/// the field is left to the caller.
pub fn field_value_rows<'a>(
    state: &'a AppState,
    field: &Field,
    field_id: Uuid,
    association_id: i32,
    value: &Value,
) -> Option<(Vec<Insert<'a>>, Vec<Uuid>)> {
    let value_row = || {
        Insert::new("field_values", state)
            .set("field_value_field_id", field_id)
            .set("field_value_task_association_id", association_id)
    };
    let mut rows = Vec::new();
    let mut option_ids: Vec<Uuid> = Vec::new();

    let json = value.clone();
    let parsed = match field.field_type {
        _ if value.is_null() => Some(()),
        FieldType::Text => from_value::<String>(json)
            .ok()
            .map(|text| rows.push(value_row().set("field_value_text", text))),
        FieldType::Url => from_value::<String>(json)
            .ok()
            .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
            .map(|url| rows.push(value_row().set("field_value_text", url))),
        FieldType::Number => from_value::<f64>(json)
            .ok()
            .map(|number| rows.push(value_row().set("field_value_number", number))),
        FieldType::Date if field.is_date_range() => from_value::<DateRangeValue>(json)
            .ok()
            .filter(|range| range.end.is_none_or(|end| end >= range.start))
            .map(|range| {
                rows.push(
                    value_row()
                        .set("field_value_date", range.start)
                        .set("field_value_date_end", range.end),
                )
            }),
        FieldType::Date => from_value::<DateTime<Utc>>(json)
            .ok()
            .map(|date| rows.push(value_row().set("field_value_date", date))),
        FieldType::Checkbox => from_value::<bool>(json).ok().map(|checked| {
            if checked {
                rows.push(value_row().set("field_value_boolean", true)); // Unchecked is stored as no row
            }
        }),
        FieldType::Select => from_value::<Uuid>(json)
            .ok()
            .map(|option_id| option_ids.push(option_id)),
        FieldType::Tags => from_value::<Vec<Uuid>>(json)
            .ok()
            .map(|tags| option_ids = tags),
    };

    parsed?;

    option_ids.sort();
    option_ids.dedup();

    for option_id in &option_ids {
        rows.push(value_row().set("field_value_option_id", *option_id));
    }

    Some((rows, option_ids))
}

/// `value` is JSON matching the field's type, or null to clear the field. A
/// date field set to hold a range takes `{"start": ..., "end": ...}`, with
/// `end` optional.
/// `associated_id` is the task's project, or the parent task of a subtask.
pub async fn set_task_field(
    state: &AppState,
    task_id: &Uuid,
    associated_id: &Uuid,
    field_id: &Uuid,
    value: &Value,
    user_id: &Uuid,
) -> Result<(), LateriteError> {
    task_exists(state, *task_id).await?;

    let resource_ids = get_task_permission_associated_ids(state, *task_id).await?;
    ensure_permissions(*user_id, &resource_ids, &["tasks:set-field"], state).await?;

    let (association_id, association_type) = Select::new("task_associations", state)
        .columns(["task_association_id", "task_association_type"])
        .filter(col("task_association_task_id").eq(*task_id))
        .filter(col("task_association_associated_id").eq(*associated_id))
        .filter(col("task_association_type").in_values(&["project", "task"]))
        .fetch_one::<(i32, String)>()
        .await
        .map_err(|e| {
            if e.error == "row-not-found" {
                LateriteError {
                    message: format!(
                        "Task '{}' is not associated with '{}'",
                        task_id, associated_id
                    ),
                    error: "task-association-not-found".to_string(),
                }
            } else {
                e
            }
        })?;

    let project_ids = if association_type == "project" {
        vec![*associated_id]
    } else {
        let parent_ids = get_task_ancestor_ids(state, *task_id).await?;

        Select::new("task_associations", state)
            .column("task_association_associated_id")
            .filter(col("task_association_task_id").in_values(&parent_ids))
            .filter(col("task_association_type").eq("project"))
            .fetch_all::<(Uuid,)>()
            .await?
            .into_iter()
            .map(|(id,)| id)
            .collect()
    };

    let field = get_field(state, field_id, "project", &project_ids).await?;

    let Some((rows, option_ids)) =
        field_value_rows(state, &field, *field_id, association_id, value)
    else {
        return Err(LateriteError {
            message: format!(
                "{} is not a valid value for a {} field",
                value,
                field.field_type.as_str()
            ),
            error: "invalid-field-value".to_string(),
        });
    };

    if !option_ids.is_empty() {
        let known_options = Select::new("field_options", state)
            .column("option_id")
            .filter(col("option_field_id").eq(*field_id))
            .filter(col("option_id").in_values(&option_ids))
            .fetch_all::<(Uuid,)>()
            .await?;

        if known_options.len() != option_ids.len() {
            return Err(LateriteError {
                message: format!("Field '{}' does not have every given option", field_id),
                error: "option-not-in-field".to_string(),
            });
        }
    }

    let old_value = get_task_field_values(state, &[association_id])
        .await?
        .remove(&association_id)
        .and_then(|mut values| values.remove(&field_id.to_string()));

    let mut tx = state.db_pool.begin().await?;

    Delete::new("field_values", state)
        .filter(col("field_value_field_id").eq(*field_id))
        .filter(col("field_value_task_association_id").eq(association_id))
        .execute_with(&mut *tx)
        .await?;

    for row in rows {
        row.execute_with(&mut *tx).await?;
    }

    tx.commit().await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Task,
        log_action: "set-field".to_string(),
        log_entity_id: *task_id,
        log_associated_id: Some(*associated_id),
        log_meta: Some(json!({
            "field_id": field_id,
            "field_name": field.field_name,
            "from": old_value,
            "to": value,
        })),
        log_user_id: Actor::user(*user_id)?,
    }
    .insert(state)
    .await?;

    Ok(())
}

/// The field values of each task association, keyed by field id. A date field
/// set to hold a range gives `{"start": ..., "end": ...}`.
pub async fn get_task_field_values(
    state: &AppState,
    association_ids: &[i32],
) -> Result<HashMap<i32, Map<String, Value>>, LateriteError> {
    let prefix = &state.config.database.table_prefix;
    let sql = format!(
        "SELECT v.field_value_task_association_id, v.field_value_field_id, \
             CASE WHEN f.field_type = 'tags' THEN jsonb_agg(v.field_value_option_id) \
             WHEN f.field_type = 'date' AND f.field_config ->> 'range' = 'true' \
                 THEN jsonb_agg(jsonb_build_object( \
                     'start', v.field_value_date, 'end', v.field_value_date_end)) -> 0 \
             ELSE jsonb_agg(COALESCE( \
                 to_jsonb(v.field_value_text), to_jsonb(v.field_value_number), \
                 to_jsonb(v.field_value_date), to_jsonb(v.field_value_boolean), \
                 to_jsonb(v.field_value_option_id))) -> 0 \
             END \
         FROM {prefix}_field_values v \
         JOIN {prefix}_fields f ON f.field_id = v.field_value_field_id \
         WHERE v.field_value_task_association_id = ANY($1) \
         GROUP BY v.field_value_task_association_id, v.field_value_field_id, f.field_id"
    );

    let rows: Vec<(i32, Uuid, Value)> = sqlx::query_as(&sql)
        .bind(association_ids)
        .fetch_all(&state.db_pool)
        .await?;

    let mut values: HashMap<i32, Map<String, Value>> = HashMap::new();
    for (association_id, field_id, value) in rows {
        values
            .entry(association_id)
            .or_default()
            .insert(field_id.to_string(), value);
    }

    Ok(values)
}
