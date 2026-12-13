// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::UserId};
use actix_web::{
    get,
    web::{self, Data},
    HttpResponse,
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use laterite_core::{entities::users::ensure_permissions, utils::error::LateriteError, AppState};

#[derive(Deserialize)]
struct ProjectParams {
    project_id: Uuid,
}

#[derive(Serialize, FromRow)]
struct ProjectDeleteSummary {
    open_tasks: i64,
    done_tasks: i64,
    collaborators: i64,
    files: i64,
    storage_size: i64,
    planner_events: i64,
}

/// What gets lost when the project is deleted: its untrashed tasks split by
/// final status, its direct collaborators, the files on the project or on
/// its tasks together with their recorded storage size, and the planner
/// events scheduled for its tasks or put on its own planner.
#[get("delete-summary")]
pub async fn get_project_delete_summary(
    state: Data<AppState>,
    user_id: UserId,
    path: web::Path<ProjectParams>,
) -> Result<HttpResponse, LateriteApiError> {
    if let Err(e) =
        ensure_permissions(*user_id, &[path.project_id], &["projects:delete"], &state).await
    {
        return Ok(e.error_response());
    }

    let prefix = &state.config.database.table_prefix;

    let summary = sqlx::query_as::<_, ProjectDeleteSummary>(&format!(
        "WITH project_tasks AS ( \
            SELECT t.task_id, s.status_is_final \
            FROM {prefix}_task_associations a \
            JOIN {prefix}_tasks t \
                ON t.task_id = a.task_association_task_id \
                AND t.task_trashed IS NULL \
            LEFT JOIN {prefix}_status s ON s.status_id = a.task_association_status \
            WHERE a.task_association_associated_id = $1 \
                AND a.task_association_type = 'project' \
        ) \
        SELECT \
            (SELECT COUNT(*) FROM project_tasks WHERE status_is_final IS NOT TRUE) AS open_tasks, \
            (SELECT COUNT(*) FROM project_tasks WHERE status_is_final) AS done_tasks, \
            (SELECT COUNT(*) FROM {prefix}_project_associations \
                WHERE project_association_project_id = $1 \
                AND project_association_type = 'user') AS collaborators, \
            (SELECT COUNT(DISTINCT fa.file_association_file_id) \
                FROM {prefix}_file_associations fa \
                JOIN {prefix}_files f \
                    ON f.file_id = fa.file_association_file_id \
                    AND f.file_trashed IS NULL \
                WHERE fa.file_association_associated_id = $1 \
                    OR fa.file_association_associated_id IN (SELECT task_id FROM project_tasks)) AS files, \
            (SELECT COALESCE(SUM(storage_stat_total_size), 0)::BIGINT \
                FROM {prefix}_storage_stats \
                WHERE storage_stat_associated_id = $1 \
                    OR storage_stat_associated_id IN (SELECT task_id FROM project_tasks)) AS storage_size, \
            (SELECT COUNT(*) FROM {prefix}_planner_events \
                WHERE (event_resource_type = 'task' \
                    AND event_resource_id IN (SELECT task_id FROM project_tasks)) \
                    OR event_id IN (SELECT event_association_event_id \
                        FROM {prefix}_event_associations \
                        WHERE event_association_associated_id = $1 \
                            AND event_association_type = 'project')) AS planner_events"
    ))
    .bind(path.project_id)
    .fetch_one(&state.db_pool)
    .await;

    Ok(match summary {
        Ok(d) => HttpResponse::Ok().json(d),
        Err(e) => HttpResponse::InternalServerError().json(LateriteError {
            message: format!("Failed to load project delete summary: {e}"),
            error: "project-delete-summary-error".to_string(),
        }),
    })
}
