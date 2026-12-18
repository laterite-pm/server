// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{
    insert_resource, remap_keys,
    task::{assign_task_keys, insert_tasks, ImportedField, TemplateTask},
};
use crate::{
    actor::Actor,
    database::query::{col, or, Insert, Select},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        fields::{validate_field_config, Field, FieldType},
        projects::ensure_visibility_allowed,
        settings::ensure_project_creator_role,
        status::StatusType,
        users::ensure_permissions,
    },
    export::{Schedule, TemplateDate, FORMAT_VERSION},
    utils::error::LateriteError,
    AppState,
};

#[derive(Deserialize)]
struct TemplateProject {
    name: String,
    description: Option<Value>,
    description_title: Option<String>,
    color: Option<String>,
    icon: Option<String>,
    visibility: i32,
    status: Option<Uuid>,
    due: Option<TemplateDate>,
    /// Left out of a template, which is created at the time of the import.
    created: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
pub(super) struct TemplateStatus {
    pub(super) key: Uuid,
    pub(super) name: String,
    color: String,
    icon: Option<String>,
    #[serde(rename = "type")]
    kind: StatusType,
    is_final: bool,
    global: bool,
}

#[derive(Deserialize)]
pub(super) struct TemplateSection {
    pub(super) key: Uuid,
    pub(super) name: String,
    color: Option<String>,
    pub(super) order_key: String,
}

#[derive(Deserialize)]
pub(super) struct TemplateFieldOption {
    pub(super) key: Uuid,
    pub(super) name: String,
    color: Option<String>,
    icon: Option<String>,
    pub(super) order_key: String,
}

#[derive(Deserialize)]
pub(super) struct TemplateField {
    pub(super) key: Uuid,
    pub(super) name: String,
    #[serde(rename = "type")]
    pub(super) kind: FieldType,
    pub(super) config: Option<Value>,
    #[serde(default)]
    pub(super) options: Vec<TemplateFieldOption>,
}

#[derive(Deserialize)]
struct TemplatePage {
    key: Uuid,
    title: String,
    icon: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    meta: Option<Value>,
    order_key: String,
}

#[derive(Deserialize)]
pub struct ProjectImport {
    format_version: u32,
    project: TemplateProject,
    statuses: Vec<TemplateStatus>,
    /// Missing from documents exported before fields were part of them.
    #[serde(default)]
    fields: Vec<TemplateField>,
    sections: Vec<TemplateSection>,
    pages: Vec<TemplatePage>,
    tasks: Vec<TemplateTask>,
}

/// The status a template status stands for: the one with the same id, otherwise
/// one with the same name. Only global statuses and those of `project_id` qualify.
pub(super) async fn find_status(
    state: &AppState,
    status: &TemplateStatus,
    project_id: Option<Uuid>,
) -> Result<Option<Uuid>, LateriteError> {
    let select = Select::new("status", state)
        .column("status_id")
        .filter(col("status_type").eq(status.kind.as_str()))
        .filter_group(or(&[
            col("status_id").eq(status.key),
            col("status_name").eq(status.name.clone()),
        ]))
        .limit(100_000);

    let select = match project_id {
        Some(project_id) => select.filter_group(or(&[
            col("status_associated_id").is_null(),
            col("status_associated_id").eq(project_id),
        ])),
        None => select.filter(col("status_associated_id").is_null()),
    };

    let matches = select.fetch_all::<(Uuid,)>().await?;

    Ok(matches
        .iter()
        .find(|(status_id,)| *status_id == status.key)
        .or(matches.first())
        .map(|(status_id,)| *status_id))
}

pub(super) async fn insert_status(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    status_id: Uuid,
    project_id: Uuid,
    status: &TemplateStatus,
) -> Result<(), LateriteError> {
    Insert::new("status", state)
        .set("status_id", status_id)
        .set("status_name", status.name.clone())
        .set("status_color", status.color.clone())
        .set("status_icon", status.icon.clone())
        .set("status_type", status.kind.as_str())
        .set("status_is_final", status.is_final)
        .set("status_association_type", "project".to_string())
        .set("status_associated_id", project_id)
        .execute_with(&mut **tx)
        .await
}

pub(super) async fn insert_field(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    field_id: Uuid,
    project_id: Uuid,
    field: &TemplateField,
) -> Result<(), LateriteError> {
    Insert::new("fields", state)
        .set("field_id", field_id)
        .set("field_name", field.name.clone())
        .set("field_type", field.kind.as_str().to_string())
        .set("field_config", field.config.clone())
        .set("field_association_type", "project".to_string())
        .set("field_associated_id", project_id)
        .execute_with(&mut **tx)
        .await
}

pub(super) async fn insert_field_option(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    option_id: Uuid,
    field_id: Uuid,
    option: &TemplateFieldOption,
    order_key: &str,
) -> Result<(), LateriteError> {
    Insert::new("field_options", state)
        .set("option_id", option_id)
        .set("option_field_id", field_id)
        .set("option_name", option.name.clone())
        .set("option_color", option.color.clone())
        .set("option_icon", option.icon.clone())
        .set("option_order_key", order_key.to_string())
        .execute_with(&mut **tx)
        .await
}

pub(super) async fn insert_section(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    section_id: Uuid,
    project_id: Uuid,
    section: &TemplateSection,
    order_key: &str,
) -> Result<(), LateriteError> {
    insert_resource(tx, state, section_id, "task_section").await?;

    Insert::new("task_sections", state)
        .set("section_id", section_id)
        .set("section_name", section.name.clone())
        .set("section_color", section.color.clone())
        .set("section_order_key", order_key.to_string())
        .set("section_associated_id", project_id)
        .execute_with(&mut **tx)
        .await
}

/// Creates a new project from the document and returns its id. Global statuses
/// are matched to the ones of this instance, everything else is created anew,
/// the fields with their options included.
/// A user becomes the creator of the project; a system actor leaves it without one.
/// `name` replaces the name in the document. Relative dates count from
/// `schedule`, and a document holding them fails without one.
pub async fn import_project(
    state: &AppState,
    data: ProjectImport,
    name: String,
    schedule: Option<Schedule>,
    actor: Actor,
) -> Result<Uuid, LateriteError> {
    if data.format_version != FORMAT_VERSION {
        return Err(LateriteError {
            message: format!(
                "Format version '{}' is not supported, expected '{}'",
                data.format_version, FORMAT_VERSION
            ),
            error: "unsupported-format-version".to_string(),
        });
    }

    if name.trim().is_empty() {
        return Err(LateriteError {
            message: "A new name is required when importing a project".to_string(),
            error: "missing-project-name".to_string(),
        });
    }

    ensure_permissions(actor.as_uuid(), &[], &["projects:create"], state).await?;
    ensure_visibility_allowed(state, Some(data.project.visibility))?;

    // Resolved before the transaction so a project can never exist without its
    // creator holding the role.
    let creator = match actor {
        Actor::User(user_id) => {
            Some((user_id.as_uuid(), ensure_project_creator_role(state).await?))
        }
        Actor::System(_) => None,
    };

    let project_id = Uuid::new_v4();
    let mut keys: HashMap<Uuid, Uuid> = HashMap::new();

    // A global status this instance doesn't have becomes a status of the project.
    let mut new_statuses = Vec::new();
    for status in data.statuses {
        let existing = match status.global {
            true => find_status(state, &status, None).await?,
            false => None,
        };

        match existing {
            Some(status_id) => {
                keys.insert(status.key, status_id);
            }
            None => {
                keys.insert(status.key, Uuid::new_v4());
                new_statuses.push(status);
            }
        }
    }

    let mut fields: HashMap<Uuid, ImportedField> = HashMap::new();
    for field in &data.fields {
        if let Some(config) = &field.config {
            validate_field_config(field.kind, config)?;
        }

        let field_id = Uuid::new_v4();
        keys.insert(field.key, field_id);

        let mut options = HashSet::new();
        for option in &field.options {
            let option_id = Uuid::new_v4();
            keys.insert(option.key, option_id);
            options.insert(option_id);
        }

        fields.insert(
            field_id,
            ImportedField {
                field: Field {
                    field_name: field.name.clone(),
                    field_type: field.kind,
                    field_config: field.config.clone(),
                },
                options,
            },
        );
    }

    for key in data
        .sections
        .iter()
        .map(|section| section.key)
        .chain(data.pages.iter().map(|page| page.key))
    {
        keys.insert(key, Uuid::new_v4());
    }
    assign_task_keys(&data.tasks, &mut keys);

    let mut project = data.project;
    project.name = name;
    if let Some(description) = project.description.as_mut() {
        remap_keys(description, &keys);
    }
    let project_name = project.name.clone();
    let project_status = project.status.and_then(|key| keys.get(&key).copied());
    let project_due = project
        .due
        .map(|due| due.resolve(schedule.as_ref()))
        .transpose()?;

    let mut tx = state.db_pool.begin().await?;

    insert_resource(&mut tx, state, project_id, "project").await?;

    // The project row references its status, so new statuses must exist before
    // it; they only need the project's resource row.
    for status in &new_statuses {
        insert_status(&mut tx, state, keys[&status.key], project_id, status).await?;
    }

    Insert::new("projects", state)
        .set("project_id", project_id)
        .set("project_name", project.name)
        .set("project_description", project.description)
        .set("project_description_title", project.description_title)
        .set("project_color", project.color)
        .set("project_icon", project.icon)
        .set("project_visibility", project.visibility)
        .set("project_status", project_status)
        .set("project_status_date", project_status.map(|_| Utc::now()))
        .set("project_due", project_due)
        .set("project_created", project.created.unwrap_or_else(Utc::now))
        .execute_with(&mut *tx)
        .await?;

    if let Some((user_id, creator_role_id)) = creator {
        Insert::new("user_roles", state)
            .set("role_user_id", user_id)
            .set("role_id", creator_role_id)
            .set("role_associated_id", project_id)
            .execute_with(&mut *tx)
            .await?;

        Insert::new("project_associations", state)
            .set("project_association_associated_id", user_id)
            .set("project_association_project_id", project_id)
            .set("project_association_type", Some(String::from("user")))
            .execute_with(&mut *tx)
            .await?;
    }

    for field in &data.fields {
        insert_field(&mut tx, state, keys[&field.key], project_id, field).await?;

        for option in &field.options {
            insert_field_option(
                &mut tx,
                state,
                keys[&option.key],
                keys[&field.key],
                option,
                &option.order_key,
            )
            .await?;
        }
    }

    for section in &data.sections {
        insert_section(
            &mut tx,
            state,
            keys[&section.key],
            project_id,
            section,
            &section.order_key,
        )
        .await?;
    }

    for mut page in data.pages {
        if let Some(meta) = page.meta.as_mut() {
            remap_keys(meta, &keys);
        }

        // Only pages with visibility 1 are exported.
        Insert::new("pages", state)
            .set("page_id", keys[&page.key])
            .set("page_title", page.title)
            .set("page_icon", page.icon)
            .set("page_type", page.kind)
            .set("page_meta", page.meta)
            .set("page_order_key", page.order_key)
            .set("page_visibility", 1)
            .set("page_association_type", "project".to_string())
            .set("page_associated_id", project_id)
            .set("page_user_id", creator.map(|(user_id, _)| user_id))
            .execute_with(&mut *tx)
            .await?;
    }

    let task_count = insert_tasks(
        &mut tx,
        state,
        project_id,
        data.tasks,
        &keys,
        &fields,
        schedule,
        true,
        actor,
    )
    .await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Project,
        log_action: "import".to_string(),
        log_entity_id: project_id,
        log_associated_id: None,
        log_meta: None,
        log_user_id: actor,
    }
    .insert_with(&mut *tx, state)
    .await?;

    // The import itself, kept apart from the entries of what it created.
    CreateActivityLogData {
        log_entity: ActivityLogEntity::User,
        log_action: "import-project".to_string(),
        log_entity_id: actor.as_uuid(),
        log_associated_id: Some(project_id),
        log_meta: Some(json!({
            "project_id": project_id,
            "project_name": project_name,
            "task_count": task_count,
        })),
        log_user_id: actor,
    }
    .insert_with(&mut *tx, state)
    .await?;

    tx.commit().await?;

    Ok(project_id)
}
