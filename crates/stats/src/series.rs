// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::prelude::FromRow;

use laterite_core::{utils::error::LateriteError, AppState};

use crate::StatsScope;

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatsMetric {
    /// Tasks still open at the end of each day.
    Open,
    /// Tasks closed during each day.
    Completed,
    /// Tasks still open at the end of each day whose due date passed before that day.
    Overdue,
    /// Actions logged during each day: performed by the user, or on the project.
    Activity,
}

#[derive(Serialize, FromRow, Debug)]
pub struct TaskStatsPoint {
    pub day: DateTime<Utc>,
    pub value: i64,
}

/// One value per 24 hours starting at `from`, for every day that starts before
/// `to`. Task metrics never count trashed tasks.
pub async fn get_task_series(
    state: &AppState,
    scope: StatsScope,
    metric: TaskStatsMetric,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<Vec<TaskStatsPoint>, LateriteError> {
    let prefix = &state.config.database.table_prefix;

    let association = format!(
        "LEFT JOIN {prefix}_task_associations a \
            ON a.task_association_associated_id = $3 \
            AND a.task_association_type = '{}'",
        scope.task_association_type()
    );

    let (joins, counted) = match metric {
        TaskStatsMetric::Open => (
            format!(
                "{association} \
                LEFT JOIN {prefix}_tasks t \
                    ON t.task_id = a.task_association_task_id \
                    AND t.task_created < d.day + interval '24 hours' \
                    AND (t.task_closed IS NULL OR t.task_closed >= d.day + interval '24 hours') \
                    AND (t.task_trashed IS NULL OR t.task_trashed >= d.day + interval '24 hours')"
            ),
            "t.task_id",
        ),
        TaskStatsMetric::Completed => (
            format!(
                "{association} \
                LEFT JOIN {prefix}_tasks t \
                    ON t.task_id = a.task_association_task_id \
                    AND t.task_closed >= d.day \
                    AND t.task_closed < d.day + interval '24 hours' \
                    AND t.task_trashed IS NULL"
            ),
            "t.task_id",
        ),
        TaskStatsMetric::Overdue => (
            format!(
                "{association} \
                LEFT JOIN {prefix}_tasks t \
                    ON t.task_id = a.task_association_task_id \
                    AND COALESCE(t.task_due_end, t.task_due_start) < d.day \
                    AND (t.task_closed IS NULL OR t.task_closed >= d.day + interval '24 hours') \
                    AND (t.task_trashed IS NULL OR t.task_trashed >= d.day + interval '24 hours')"
            ),
            "t.task_id",
        ),
        TaskStatsMetric::Activity => {
            let column = match scope {
                StatsScope::User(_) => "l.log_user_id",
                StatsScope::Project(_) => "l.log_associated_id",
            };

            (
                format!(
                    "LEFT JOIN {prefix}_activity_log l \
                        ON {column} = $3 \
                        AND l.log_date >= d.day \
                        AND l.log_date < d.day + interval '24 hours'"
                ),
                "l.log_id",
            )
        }
    };

    let points = sqlx::query_as::<_, TaskStatsPoint>(&format!(
        "SELECT d.day, COUNT({counted}) AS value \
        FROM generate_series($1::timestamptz, $2::timestamptz, interval '24 hours') AS d(day) \
        {joins} \
        WHERE d.day < $2 \
        GROUP BY d.day \
        ORDER BY d.day"
    ))
    .bind(from)
    .bind(to)
    .bind(scope.id())
    .fetch_all(&state.db_pool)
    .await?;

    Ok(points)
}
