// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{
    database::query::{col, Update},
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

#[derive(FromRow)]
struct AssociationRow {
    task_association_id: i32,
    task_association_associated_id: Uuid,
    task_association_type: Option<String>,
    task_association_section_id: Option<Uuid>,
    task_association_order_key: Option<String>,
    task_association_created: DateTime<Utc>,
}

pub struct RecalculatedOrderKeys {
    pub scanned: usize,
    pub updated: usize,
}

/// Reassigns sequential order keys ("a0", "a1", ...) to every task association,
/// repairing duplicate and missing keys.
///
/// Associations are grouped per ordering namespace (associated id, type,
/// section) and keep their current relative order: existing keys compare
/// byte-wise, ties and NULL keys fall back to creation time (NULLs last).
/// Only rows whose key actually changes are written.
pub async fn recalculate_task_order_keys(
    state: &AppState,
) -> Result<RecalculatedOrderKeys, LateriteError> {
    let prefix = &state.config.database.table_prefix;
    let sql = format!(
        "SELECT task_association_id, task_association_associated_id, task_association_type, \
         task_association_section_id, task_association_order_key, task_association_created \
         FROM {prefix}_task_associations"
    );

    let mut rows: Vec<AssociationRow> = sqlx::query_as(&sql)
        .fetch_all(&state.db_pool)
        .await
        .map_err(|e| LateriteError {
            message: e.to_string(),
            error: "postgres-fetch-error".to_string(),
        })?;

    rows.sort_by(|a, b| {
        (
            a.task_association_associated_id,
            &a.task_association_type,
            a.task_association_section_id,
            a.task_association_order_key.is_none(),
            &a.task_association_order_key,
            a.task_association_created,
        )
            .cmp(&(
                b.task_association_associated_id,
                &b.task_association_type,
                b.task_association_section_id,
                b.task_association_order_key.is_none(),
                &b.task_association_order_key,
                b.task_association_created,
            ))
    });

    let mut updated = 0;
    let mut current_group: Option<(Uuid, Option<String>, Option<Uuid>)> = None;
    let mut previous_key: Option<String> = None;

    for row in &rows {
        let group = (
            row.task_association_associated_id,
            row.task_association_type.clone(),
            row.task_association_section_id,
        );
        if current_group.as_ref() != Some(&group) {
            current_group = Some(group);
            previous_key = None;
        }

        let key = generate_key_between(previous_key.as_deref(), None)?;
        if row.task_association_order_key.as_deref() != Some(key.as_str()) {
            Update::new("task_associations", state)
                .filter(col("task_association_id").eq(row.task_association_id))
                .set("task_association_order_key", key.clone())
                .execute()
                .await?;
            updated += 1;
        }
        previous_key = Some(key);
    }

    Ok(RecalculatedOrderKeys {
        scanned: rows.len(),
        updated,
    })
}
