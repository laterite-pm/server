// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};

use laterite_core::{utils::error::LateriteError, AppState};

use crate::StatsScope;

/// Counts the open, untrashed tasks due from `from` up to, not including, `to`.
/// A task is due at its due end, or its due start when it has no end.
pub async fn count_due_tasks(
    state: &AppState,
    scope: StatsScope,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<i64, LateriteError> {
    let prefix = &state.config.database.table_prefix;

    let count = sqlx::query_scalar::<_, i64>(&format!(
        "SELECT COUNT(t.task_id) \
        FROM {prefix}_tasks t \
        JOIN {prefix}_task_associations a \
            ON a.task_association_task_id = t.task_id \
            AND a.task_association_associated_id = $1 \
            AND a.task_association_type = '{}' \
        WHERE t.task_closed IS NULL \
            AND t.task_trashed IS NULL \
            AND COALESCE(t.task_due_end, t.task_due_start) >= $2 \
            AND COALESCE(t.task_due_end, t.task_due_start) < $3",
        scope.task_association_type()
    ))
    .bind(scope.id())
    .bind(from)
    .bind(to)
    .fetch_one(&state.db_pool)
    .await?;

    Ok(count)
}
