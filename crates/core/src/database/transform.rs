// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only


use crate::{database::transformers::TRANSFORMERS, utils::error::LateriteError, AppState};

use super::query_v1::JsonRow;

/// Called by `Select::fetch_all` and `Select::fetch_one`; not intended for
/// direct use. Skips entries whose table wasn't queried or whose column isn't
/// present on any row.
pub async fn apply_transformers(
    tables: &[&str],
    rows: &mut [JsonRow],
    state: &AppState,
) -> Result<(), LateriteError> {
    for (table, column, owner_column, transformer) in TRANSFORMERS {
        if !should_transform(rows, tables, column, table) {
            continue;
        }

        transformer(rows, column, owner_column, state).await?;
    }
    Ok(())
}

fn should_transform(rows: &[JsonRow], tables: &[&str], column: &str, table: &str) -> bool {
    if !tables.contains(&table) {
        return false;
    }
    rows.iter()
        .any(|row| row.0.as_object().is_some_and(|o| o.contains_key(column)))
}
