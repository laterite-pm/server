// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::runner::utils::get_cutoff;
use crate::utils::error::LateriteError;
use crate::AppState;

pub async fn purge(state: &AppState) -> Result<(), LateriteError> {
    let prefix = &state.config.database.table_prefix;

    sqlx::query(&format!(
        "DELETE FROM {prefix}_risk_events WHERE risk_event_date < $1"
    ))
    .bind(get_cutoff(state.config.risk.event_retention_days))
    .execute(&state.db_pool)
    .await?;

    sqlx::query(&format!(
        "DELETE FROM {prefix}_sign_ins WHERE sign_in_date < $1"
    ))
    .bind(get_cutoff(state.config.risk.sign_in_retention_days))
    .execute(&state.db_pool)
    .await?;

    Ok(())
}
