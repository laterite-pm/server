// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

use super::{
    date::{visit_date, Schedule, TemplateDate, Visit},
    task::{export_tasks, strip_tasks, visit_task_dates, TaskRoot, TemplateTask},
    FORMAT_VERSION,
};
use crate::{
    actor::Actor,
    entities::{projects::ensure_project_access, users::has_permissions},
    utils::error::LateriteError,
    AppState,
};

#[derive(Serialize, FromRow)]
struct TemplateProject {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    visibility: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    due: Option<TemplateDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    created: Option<DateTime<Utc>>,
}

#[derive(Serialize, FromRow)]
pub(super) struct TemplateStatus {
    key: Uuid,
    name: String,
    color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    is_final: bool,
    global: bool,
}

#[derive(Serialize, FromRow)]
pub(super) struct TemplateSection {
    key: Uuid,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    order_key: String,
}

/// `options` holds the options of a select or tags field as `key`, `name`,
/// `color`, `icon` and `order_key`.
#[derive(Serialize, FromRow)]
pub(super) struct TemplateField {
    key: Uuid,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    config: Option<Value>,
    options: Value,
}

/// The fields matching `filter`, a condition on the fields table aliased `f`
/// that takes the ids as `$1`.
pub(super) async fn export_fields(
    state: &AppState,
    filter: &str,
    ids: &[Uuid],
) -> Result<Vec<TemplateField>, LateriteError> {
    let prefix = &state.config.database.table_prefix;

    Ok(sqlx::query_as::<_, TemplateField>(&format!(
        "SELECT f.field_id AS key, f.field_name AS name, f.field_type AS kind, \
            f.field_config AS config, \
            (SELECT COALESCE( \
                    jsonb_agg( \
                        jsonb_strip_nulls(jsonb_build_object( \
                            'key', o.option_id, \
                            'name', o.option_name, \
                            'color', o.option_color, \
                            'icon', o.option_icon, \
                            'order_key', o.option_order_key)) \
                        ORDER BY o.option_order_key COLLATE \"C\"), \
                    '[]'::jsonb) \
                FROM {prefix}_field_options o \
                WHERE o.option_field_id = f.field_id) AS options \
        FROM {prefix}_fields f \
        WHERE {filter} \
        ORDER BY f.field_created"
    ))
    .bind(ids)
    .fetch_all(&state.db_pool)
    .await?)
}

#[derive(Serialize, FromRow)]
struct TemplatePage {
    key: Uuid,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    meta: Option<Value>,
    order_key: String,
}

#[derive(Serialize)]
pub struct ProjectExport {
    format_version: u32,
    project: TemplateProject,
    statuses: Vec<TemplateStatus>,
    fields: Vec<TemplateField>,
    sections: Vec<TemplateSection>,
    pages: Vec<TemplatePage>,
    tasks: Vec<TemplateTask>,
}

impl ProjectExport {
    /// Turns the export into a template. Comments, users and the dates the
    /// project was created and its tasks were closed are dropped. Every other
    /// date becomes relative to the earliest one, which is day 0, with days
    /// and times as they are in `timezone`.
    pub fn into_template(mut self, timezone: Tz) -> ProjectExport {
        self.project.created = None;
        strip_tasks(&mut self.tasks);

        let date_fields: HashSet<String> = self
            .fields
            .iter()
            .filter(|field| field.kind == "date")
            .map(|field| field.key.to_string())
            .collect();

        let mut earliest: Option<DateTime<Utc>> = None;
        self.visit_dates(&date_fields, &mut |at| {
            earliest = Some(earliest.map_or(at, |earliest| earliest.min(at)));
            None
        });

        if let Some(earliest) = earliest {
            let schedule = Schedule {
                start: earliest.with_timezone(&timezone).date_naive(),
                timezone,
            };

            self.visit_dates(&date_fields, &mut |at| {
                Some(TemplateDate::relative(at, &schedule))
            });
        }

        self
    }

    fn visit_dates(&mut self, date_fields: &HashSet<String>, visit: Visit) {
        visit_date(&mut self.project.due, visit);
        visit_task_dates(&mut self.tasks, date_fields, visit);
    }
}

/// Missing read permissions narrow the export instead of failing it.
pub async fn export_project(
    state: &AppState,
    project_id: Uuid,
    actor: Actor,
) -> Result<ProjectExport, LateriteError> {
    let user_id = actor.as_uuid();
    ensure_project_access(state, project_id, user_id).await?;

    let prefix = &state.config.database.table_prefix;
    let read_fields = has_permissions(user_id, &[project_id], &["fields:read"], state).await?;

    let project = sqlx::query_as::<_, TemplateProject>(&format!(
        "SELECT project_name AS name, project_description AS description, \
            project_description_title AS description_title, project_color AS color, \
            project_icon AS icon, project_visibility AS visibility, \
            project_status AS status, project_due AS due, project_created AS created \
        FROM {prefix}_projects \
        WHERE project_id = $1 AND project_trashed IS NULL"
    ))
    .bind(project_id)
    .fetch_one(&state.db_pool)
    .await
    .map_err(|e| match e {
        sqlx::Error::RowNotFound => LateriteError {
            message: format!("Project with ID '{}' does not exist", project_id),
            error: "project-not-found".to_string(),
        },
        e => e.into(),
    })?;

    let statuses = sqlx::query_as::<_, TemplateStatus>(&format!(
        "SELECT status_id AS key, status_name AS name, status_color AS color, \
            status_icon AS icon, status_type AS kind, status_is_final AS is_final, \
            status_associated_id IS NULL AS global \
        FROM {prefix}_status \
        WHERE status_associated_id IS NULL OR ($2 AND status_associated_id = $1) \
        ORDER BY status_name"
    ))
    .bind(project_id)
    .bind(read_fields)
    .fetch_all(&state.db_pool)
    .await?;

    let fields = match read_fields {
        true => {
            export_fields(
                state,
                "f.field_association_type = 'project' AND f.field_associated_id = ANY($1)",
                &[project_id],
            )
            .await?
        }
        false => Vec::new(),
    };

    let sections = sqlx::query_as::<_, TemplateSection>(&format!(
        "SELECT section_id AS key, section_name AS name, section_color AS color, \
            section_order_key AS order_key \
        FROM {prefix}_task_sections \
        WHERE section_associated_id = $1 \
        ORDER BY section_order_key COLLATE \"C\""
    ))
    .bind(project_id)
    .fetch_all(&state.db_pool)
    .await?;

    let pages = sqlx::query_as::<_, TemplatePage>(&format!(
        "SELECT page_id AS key, page_title AS title, page_icon AS icon, \
            page_type AS kind, page_meta AS meta, page_order_key AS order_key \
        FROM {prefix}_pages \
        WHERE page_association_type = 'project' \
            AND page_associated_id = $1 \
            AND page_visibility = 1 \
        ORDER BY page_order_key COLLATE \"C\""
    ))
    .bind(project_id)
    .fetch_all(&state.db_pool)
    .await?;

    let collaborator = (!has_permissions(user_id, &[project_id], &["tasks:read"], state).await?)
        .then_some(user_id);

    Ok(ProjectExport {
        format_version: FORMAT_VERSION,
        project,
        statuses,
        fields,
        sections,
        pages,
        tasks: export_tasks(
            state,
            TaskRoot::Project {
                project_id,
                collaborator,
            },
            read_fields,
        )
        .await?,
    })
}
