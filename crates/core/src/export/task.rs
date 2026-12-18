// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{json, Map, Value};
use sqlx::FromRow;
use uuid::Uuid;

use super::{
    date::{visit_date, visit_value, TemplateDate, Visit},
    project::{export_fields, TemplateField, TemplateSection, TemplateStatus},
    FORMAT_VERSION,
};
use crate::{
    actor::Actor,
    database::query::{col, Select},
    entities::tasks::{ensure_task_access, get_task_field_values},
    utils::error::LateriteError,
    AppState,
};

#[derive(Serialize, FromRow)]
pub struct TemplateTask {
    key: Uuid,
    #[serde(skip)]
    parent: Option<Uuid>,
    #[serde(skip)]
    association_id: i32,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    due_start: Option<TemplateDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    due_end: Option<TemplateDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    closed: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    section: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    order_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    assignee: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    creator: Option<Value>,
    /// The values the task holds for the fields, keyed by the key of the field.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Map::is_empty")]
    fields: Map<String, Value>,
    collaborators: Value,
    comments: Value,
    #[sqlx(skip)]
    subtasks: Vec<TemplateTask>,
}

#[derive(Serialize)]
pub struct TaskExport {
    format_version: u32,
    statuses: Vec<TemplateStatus>,
    fields: Vec<TemplateField>,
    sections: Vec<TemplateSection>,
    task: TemplateTask,
}

pub(super) enum TaskRoot {
    /// `collaborator` limits the top-level tasks to the ones that user collaborates on.
    Project {
        project_id: Uuid,
        collaborator: Option<Uuid>,
    },
    Task {
        task_id: Uuid,
        associated_id: Uuid,
    },
}

/// A trashed task is left out together with everything below it. Without
/// `with_fields` the tasks come without their field values.
pub(super) async fn export_tasks(
    state: &AppState,
    root: TaskRoot,
    with_fields: bool,
) -> Result<Vec<TemplateTask>, LateriteError> {
    let prefix = &state.config.database.table_prefix;

    let (anchor_filter, root_id, filter_id) = match root {
        TaskRoot::Project {
            project_id,
            collaborator,
        } => (
            format!(
                "a.task_association_associated_id = $1 \
                AND a.task_association_type = 'project' \
                AND ($2::uuid IS NULL OR EXISTS ( \
                    SELECT 1 FROM {prefix}_task_associations c \
                    WHERE c.task_association_task_id = a.task_association_task_id \
                        AND c.task_association_type = 'user' \
                        AND c.task_association_associated_id = $2))"
            ),
            project_id,
            collaborator,
        ),
        // A collaborator row links the same task and user as the assignee row,
        // but holds no section, status or order.
        TaskRoot::Task {
            task_id,
            associated_id,
        } => (
            "a.task_association_task_id = $1 \
            AND a.task_association_associated_id = $2 \
            AND a.task_association_type <> 'user'"
                .to_string(),
            task_id,
            Some(associated_id),
        ),
    };

    let rows = sqlx::query_as::<_, TemplateTask>(&format!(
        "WITH RECURSIVE tree(task_id, parent, section, status, order_key, association_id) AS ( \
            SELECT a.task_association_task_id, NULL::uuid, \
                a.task_association_section_id, a.task_association_status, \
                a.task_association_order_key::text, a.task_association_id \
            FROM {prefix}_task_associations a \
            WHERE {anchor_filter} \
            UNION ALL \
            SELECT a.task_association_task_id, a.task_association_associated_id, \
                a.task_association_section_id, a.task_association_status, \
                a.task_association_order_key::text, a.task_association_id \
            FROM {prefix}_task_associations a \
            JOIN tree ON a.task_association_associated_id = tree.task_id \
            WHERE a.task_association_type = 'task' \
        ) \
        SELECT t.task_id AS key, tree.parent, tree.association_id, \
            t.task_name AS name, t.task_description AS description, \
            t.task_due_start AS due_start, t.task_due_end AS due_end, \
            t.task_closed AS closed, \
            tree.section, tree.status, tree.order_key, \
            (SELECT jsonb_build_object('user_id', u.user_id, 'email', u.email) \
                FROM {prefix}_task_associations ua \
                JOIN {prefix}_users u ON u.user_id = ua.task_association_associated_id \
                WHERE ua.task_association_task_id = t.task_id \
                    AND ua.task_association_type = 'assignee') AS assignee, \
            (SELECT jsonb_build_object('user_id', u.user_id, 'email', u.email) \
                FROM {prefix}_users u \
                WHERE u.user_id = t.task_creator_id) AS creator, \
            (SELECT COALESCE( \
                    jsonb_agg(jsonb_build_object('user_id', u.user_id, 'email', u.email)), \
                    '[]'::jsonb) \
                FROM {prefix}_task_associations ua \
                JOIN {prefix}_users u ON u.user_id = ua.task_association_associated_id \
                WHERE ua.task_association_task_id = t.task_id \
                    AND ua.task_association_type = 'user') AS collaborators, \
            (SELECT COALESCE( \
                    jsonb_agg( \
                        jsonb_strip_nulls(jsonb_build_object( \
                            'key', c.comment_id, \
                            'parent', p.comment_id, \
                            'author', CASE WHEN u.user_id IS NOT NULL THEN \
                                jsonb_build_object('user_id', u.user_id, 'email', u.email) END, \
                            'created', c.comment_created, \
                            'edited', c.comment_edited)) \
                        || jsonb_build_object('body', c.comment_body) \
                        ORDER BY c.comment_created), \
                    '[]'::jsonb) \
                FROM {prefix}_comments c \
                LEFT JOIN {prefix}_users u ON u.user_id = c.comment_user_id \
                LEFT JOIN {prefix}_comments p \
                    ON p.comment_id = c.comment_parent_id \
                    AND p.comment_trashed IS NULL \
                WHERE c.comment_associated_id = t.task_id \
                    AND c.comment_association_type = 'task' \
                    AND c.comment_trashed IS NULL) AS comments \
        FROM tree \
        JOIN {prefix}_tasks t \
            ON t.task_id = tree.task_id \
            AND t.task_trashed IS NULL \
        ORDER BY tree.order_key COLLATE \"C\""
    ))
    .bind(root_id)
    .bind(filter_id)
    .fetch_all(&state.db_pool)
    .await?;

    let mut values = match with_fields {
        true => {
            let association_ids: Vec<i32> = rows.iter().map(|task| task.association_id).collect();
            get_task_field_values(state, &association_ids).await?
        }
        false => HashMap::new(),
    };

    let mut subtasks: HashMap<Uuid, Vec<TemplateTask>> = HashMap::new();
    let mut tasks = Vec::new();
    for mut task in rows {
        task.fields = values.remove(&task.association_id).unwrap_or_default();

        match task.parent {
            Some(parent) => subtasks.entry(parent).or_default().push(task),
            None => tasks.push(task),
        }
    }

    Ok(nest_subtasks(tasks, &mut subtasks))
}

fn nest_subtasks(
    tasks: Vec<TemplateTask>,
    subtasks: &mut HashMap<Uuid, Vec<TemplateTask>>,
) -> Vec<TemplateTask> {
    tasks
        .into_iter()
        .map(|mut task| {
            let children = subtasks.remove(&task.key).unwrap_or_default();
            task.subtasks = nest_subtasks(children, subtasks);
            task
        })
        .collect()
}

pub(super) fn strip_tasks(tasks: &mut [TemplateTask]) {
    for task in tasks {
        task.closed = None;
        task.assignee = None;
        task.creator = None;
        task.collaborators = json!([]);
        task.comments = json!([]);
        strip_tasks(&mut task.subtasks);
    }
}

/// `date_fields` holds the keys of the fields whose values are dates.
pub(super) fn visit_task_dates(
    tasks: &mut [TemplateTask],
    date_fields: &HashSet<String>,
    visit: Visit,
) {
    for task in tasks {
        visit_date(&mut task.due_start, visit);
        visit_date(&mut task.due_end, visit);

        for (field, value) in task.fields.iter_mut() {
            if date_fields.contains(field) {
                visit_value(value, visit);
            }
        }

        visit_task_dates(&mut task.subtasks, date_fields, visit);
    }
}

pub async fn export_task(
    state: &AppState,
    task_id: Uuid,
    associated_id: Uuid,
    actor: Actor,
) -> Result<TaskExport, LateriteError> {
    ensure_task_access(state, Some(task_id), actor.as_uuid()).await?;

    let associated = Select::new("task_associations", state)
        .filter(col("task_association_task_id").eq(task_id))
        .filter(col("task_association_associated_id").eq(associated_id))
        .filter(col("task_association_type").ne("user"))
        .exists()
        .await?;

    if !associated {
        return Err(LateriteError {
            message: format!(
                "Task '{}' is not associated with '{}'",
                task_id, associated_id
            ),
            error: "task-association-not-found".to_string(),
        });
    }

    let task = export_tasks(
        state,
        TaskRoot::Task {
            task_id,
            associated_id,
        },
        true,
    )
    .await?
    .pop()
    .ok_or_else(|| LateriteError {
        message: format!("Task with ID '{}' does not exist", task_id),
        error: "task-not-found".to_string(),
    })?;

    let mut status_ids = Vec::new();
    let mut section_ids = Vec::new();
    let mut field_ids: Vec<Uuid> = Vec::new();
    let mut pending = vec![&task];
    while let Some(current) = pending.pop() {
        status_ids.extend(current.status);
        section_ids.extend(current.section);
        field_ids.extend(
            current
                .fields
                .keys()
                .filter_map(|field_id| Uuid::parse_str(field_id).ok()),
        );
        pending.extend(&current.subtasks);
    }

    let prefix = &state.config.database.table_prefix;

    let statuses = sqlx::query_as::<_, TemplateStatus>(&format!(
        "SELECT status_id AS key, status_name AS name, status_color AS color, \
            status_icon AS icon, status_type AS kind, status_is_final AS is_final, \
            status_associated_id IS NULL AS global \
        FROM {prefix}_status \
        WHERE status_id = ANY($1) \
        ORDER BY status_name"
    ))
    .bind(&status_ids)
    .fetch_all(&state.db_pool)
    .await?;

    let sections = sqlx::query_as::<_, TemplateSection>(&format!(
        "SELECT section_id AS key, section_name AS name, section_color AS color, \
            section_order_key AS order_key \
        FROM {prefix}_task_sections \
        WHERE section_id = ANY($1) \
        ORDER BY section_order_key COLLATE \"C\""
    ))
    .bind(&section_ids)
    .fetch_all(&state.db_pool)
    .await?;

    let fields = export_fields(state, "f.field_id = ANY($1)", &field_ids).await?;

    Ok(TaskExport {
        format_version: FORMAT_VERSION,
        statuses,
        fields,
        sections,
        task,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task row for `key` below `parent`, as `export_tasks` gets it.
    fn task(key: u128, parent: Option<u128>) -> TemplateTask {
        TemplateTask {
            key: Uuid::from_u128(key),
            parent: parent.map(Uuid::from_u128),
            association_id: 0,
            name: String::new(),
            description: None,
            due_start: None,
            due_end: None,
            closed: None,
            section: None,
            status: None,
            order_key: None,
            assignee: None,
            creator: None,
            fields: Map::new(),
            collaborators: Value::Null,
            comments: Value::Null,
            subtasks: Vec::new(),
        }
    }

    /// Nests rows in the order the database gives them, the way `export_tasks` does.
    fn nest(rows: Vec<(u128, Option<u128>)>) -> Vec<TemplateTask> {
        let mut subtasks: HashMap<Uuid, Vec<TemplateTask>> = HashMap::new();
        let mut tasks = Vec::new();

        for (key, parent) in rows {
            let task = task(key, parent);

            match task.parent {
                Some(parent) => subtasks.entry(parent).or_default().push(task),
                None => tasks.push(task),
            }
        }

        nest_subtasks(tasks, &mut subtasks)
    }

    /// The keys of `tasks`, one per line and two spaces further in per level.
    fn outline(tasks: &[TemplateTask]) -> String {
        fn write(tasks: &[TemplateTask], depth: usize, out: &mut String) {
            for task in tasks {
                out.push_str(&"  ".repeat(depth));
                out.push_str(&task.key.as_u128().to_string());
                out.push('\n');
                write(&task.subtasks, depth + 1, out);
            }
        }

        let mut out = String::new();
        write(tasks, 0, &mut out);
        out.trim_end().to_string()
    }

    #[test]
    fn subtasks_are_nested_under_their_parent_at_any_depth() {
        let tasks = nest(vec![
            (1, None),
            (2, Some(1)),
            (3, Some(2)),
            (4, Some(3)),
            (5, Some(4)),
            (6, None),
            (7, Some(6)),
            (8, None),
        ]);

        assert_eq!(outline(&tasks), "1\n  2\n    3\n      4\n        5\n6\n  7\n8");
    }

    #[test]
    fn subtasks_keep_the_order_of_the_rows_under_their_parent() {
        // Rows come sorted by order key, so one parent's subtasks aren't next to each other.
        let tasks = nest(vec![
            (1, None),
            (6, None),
            (3, Some(1)),
            (7, None),
            (2, Some(1)),
            (5, Some(6)),
            (4, Some(6)),
        ]);

        assert_eq!(outline(&tasks), "1\n  3\n  2\n6\n  5\n  4\n7");
    }

    #[test]
    fn subtasks_whose_parent_is_not_in_the_export_are_left_out() {
        // A trashed task is left out of the rows, so its subtasks have no parent to go under.
        let tasks = nest(vec![
            (1, None),
            (2, Some(1)),
            (3, Some(9)),
            (4, Some(3)),
            (5, Some(9)),
        ]);

        assert_eq!(outline(&tasks), "1\n  2");
    }
}
