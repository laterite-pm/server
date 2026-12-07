// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::io::{self, Write};

use serde_json::{to_writer, Value};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{utils::LateriteError, AppState};

pub async fn add_storage_usage(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    associated_id: Uuid,
    bytes: i64,
) -> Result<(), LateriteError> {
    let prefix = &state.config.database.table_prefix;
    let table = format!("{prefix}_storage_stats");

    let sql = format!(
        "INSERT INTO {table} (storage_stat_associated_id, storage_stat_total_size) \
         VALUES ($1, $2) \
         ON CONFLICT (storage_stat_associated_id) DO UPDATE SET \
         storage_stat_total_size = {table}.storage_stat_total_size + EXCLUDED.storage_stat_total_size, \
         storage_stat_updated = CURRENT_TIMESTAMP"
    );

    sqlx::query(&sql)
        .bind(associated_id)
        .bind(bytes)
        .execute(&mut **tx)
        .await
        .map_err(|e| LateriteError {
            message: format!("Failed to update storage statistics: {e}"),
            error: "storage-stats-error".to_string(),
        })?;

    Ok(())
}

struct CountingWriter(usize);

impl Write for CountingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn get_json_size_bytes(value: &Value) -> Result<i64, LateriteError> {
    let mut w = CountingWriter(0);

    to_writer(&mut w, value)?;

    Ok(i64::try_from(w.0)?)
}
