// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::prelude::FromRow;
use uuid::Uuid;

use crate::{entities::users::has_permissions, utils::error::LateriteError, AppState};

#[derive(Serialize, FromRow, Debug)]
pub struct ActivityFeedEntry {
    pub log_id: i64,
    pub log_entity: String,
    pub log_action: String,
    pub log_entity_id: Uuid,
    pub log_meta: Option<serde_json::Value>,
    pub log_date: DateTime<Utc>,
    pub log_user_id: Uuid,
    /// The task the entry is about, for task and comment entries.
    pub task_id: Option<Uuid>,
    pub task_name: Option<String>,
    /// The project the entry belongs to: the entity itself, or the task's first project.
    pub project_id: Option<Uuid>,
    pub project_name: Option<String>,
    pub project_icon: Option<String>,
    pub project_color: Option<String>,
}

/// Lists task, comment and project activity the user may see, newest first.
///
/// An entry is visible when the user reads everything through global
/// `tasks:read` and `projects:read` grants, is a member of the entry's project,
/// is assigned to or collaborates on its task, or holds one of those read
/// permissions scoped to the task or project, directly or through a role.
pub async fn get_activity_feed(
    state: &AppState,
    user_id: &Uuid,
    limit: i64,
    offset: i64,
) -> Result<Vec<ActivityFeedEntry>, LateriteError> {
    let reads_everything = has_permissions(*user_id, &[], &["tasks:read"], state).await?
        && has_permissions(*user_id, &[], &["projects:read"], state).await?;

    // The user's visible tasks and projects are gathered once up front so the
    // visibility check is a hash lookup per row. Correlated EXISTS subqueries
    // joined with OR can't become semi-joins and would run per candidate row.
    let entries = sqlx::query_as::<_, ActivityFeedEntry>(
        "WITH visible AS ( \
            SELECT pa.project_association_project_id AS resource_id \
            FROM lt_project_associations pa \
            WHERE pa.project_association_associated_id = $1 \
            AND pa.project_association_type = 'user' \
            UNION \
            SELECT ua.task_association_task_id \
            FROM lt_task_associations ua \
            WHERE ua.task_association_associated_id = $1 \
            AND ua.task_association_type IN ('user', 'assignee') \
            UNION \
            SELECT up.resource_id \
            FROM lt_user_permissions up \
            WHERE up.user_id = $1 \
            AND up.permission IN ('tasks:read', 'projects:read') \
            UNION \
            SELECT ur.role_associated_id \
            FROM lt_user_roles ur \
            JOIN lt_role_permissions rp ON rp.role_id = ur.role_id \
            LEFT JOIN lt_projects rpr ON rpr.project_id = ur.role_associated_id \
            LEFT JOIN lt_project_associations rpa \
                ON rpa.project_association_project_id = ur.role_associated_id \
                AND rpa.project_association_associated_id = ur.role_user_id \
                AND rpa.project_association_type = 'user' \
            WHERE ur.role_user_id = $1 \
            AND rp.permission IN ('tasks:read', 'projects:read') \
            AND (rpr.project_id IS NULL OR rpa.project_association_id IS NOT NULL) \
        ) \
        SELECT l.log_id, l.log_entity, l.log_action, l.log_entity_id, l.log_meta, l.log_date, l.log_user_id, \
            t.task_id, t.task_name, p.project_id, p.project_name, p.project_icon, p.project_color \
        FROM lt_activity_log l \
        LEFT JOIN lt_comments c \
            ON l.log_entity = 'comment' AND c.comment_id = l.log_entity_id \
        LEFT JOIN lt_tasks t \
            ON t.task_id = CASE l.log_entity \
                WHEN 'task' THEN l.log_entity_id \
                WHEN 'comment' THEN c.comment_associated_id \
            END \
        LEFT JOIN LATERAL ( \
            SELECT ta.task_association_associated_id AS project_id \
            FROM lt_task_associations ta \
            WHERE ta.task_association_task_id = t.task_id \
            AND ta.task_association_type = 'project' \
            ORDER BY ta.task_association_order_key COLLATE \"C\" \
            LIMIT 1 \
        ) task_project ON TRUE \
        LEFT JOIN lt_projects p \
            ON p.project_id = CASE l.log_entity \
                WHEN 'project' THEN l.log_entity_id \
                ELSE task_project.project_id \
            END \
        WHERE l.log_entity IN ('task', 'comment', 'project') \
        AND ( \
            $2::boolean \
            OR t.task_id IN (SELECT resource_id FROM visible) \
            OR p.project_id IN (SELECT resource_id FROM visible) \
        ) \
        ORDER BY l.log_date DESC, l.log_id DESC \
        LIMIT $3 OFFSET $4",
    )
    .bind(user_id)
    .bind(reads_everything)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.db_pool)
    .await?;

    Ok(entries)
}
