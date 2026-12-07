// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Serialize;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use laterite_core::{utils::error::LateriteError, AppState};

use crate::StatsScope;

#[derive(Serialize, FromRow, Debug)]
pub struct StatusTaskCount {
    pub status_id: Option<Uuid>,
    pub status_name: Option<String>,
    pub status_color: Option<String>,
    pub status_icon: Option<String>,
    pub status_is_final: Option<bool>,
    pub count: i64,
}

/// Counts the scope's tasks per status, ordered by name. Global statuses and
/// the ones belonging to the scope are always listed, empty ones included;
/// other statuses only when tasks use them. Tasks without a status come last as
/// a row without a `status_id`, only when there are any. Trashed tasks are
/// never counted. A user's task counts under the status of its first project
/// association, like in the assignee task view.
pub async fn count_tasks_by_status(
    state: &AppState,
    scope: StatsScope,
) -> Result<Vec<StatusTaskCount>, LateriteError> {
    let prefix = &state.config.database.table_prefix;

    let (status_join, status_column) = match scope {
        StatsScope::User(_) => (
            format!(
                "LEFT JOIN LATERAL ( \
                    SELECT p.task_association_status \
                    FROM {prefix}_task_associations p \
                    WHERE p.task_association_task_id = t.task_id \
                        AND p.task_association_type = 'project' \
                    ORDER BY p.task_association_order_key COLLATE \"C\" \
                    LIMIT 1 \
                ) p ON true"
            ),
            "p.task_association_status",
        ),
        StatsScope::Project(_) => (String::new(), "a.task_association_status"),
    };

    let scoped = format!(
        "WITH scoped AS ( \
            SELECT t.task_id, {status_column} AS status_id \
            FROM {prefix}_task_associations a \
            JOIN {prefix}_tasks t \
                ON t.task_id = a.task_association_task_id \
                AND t.task_trashed IS NULL \
            {status_join} \
            WHERE a.task_association_associated_id = $1 \
                AND a.task_association_type = '{}' \
        )",
        scope.task_association_type()
    );

    let mut counts = sqlx::query_as::<_, StatusTaskCount>(&format!(
        "{scoped} \
        SELECT s.status_id, s.status_name, s.status_color, s.status_icon, s.status_is_final, \
            COUNT(sc.task_id) AS count \
        FROM {prefix}_status s \
        LEFT JOIN scoped sc ON sc.status_id = s.status_id \
        WHERE s.status_type = 'task' \
            AND (s.status_associated_id IS NULL \
                OR s.status_associated_id = $1 \
                OR sc.task_id IS NOT NULL) \
        GROUP BY s.status_id \
        ORDER BY s.status_name"
    ))
    .bind(scope.id())
    .fetch_all(&state.db_pool)
    .await?;

    let without_status = sqlx::query_scalar::<_, i64>(&format!(
        "{scoped} SELECT COUNT(*) FROM scoped WHERE status_id IS NULL"
    ))
    .bind(scope.id())
    .fetch_one(&state.db_pool)
    .await?;

    if without_status > 0 {
        counts.push(StatusTaskCount {
            status_id: None,
            status_name: None,
            status_color: None,
            status_icon: None,
            status_is_final: None,
            count: without_status,
        });
    }

    Ok(counts)
}
