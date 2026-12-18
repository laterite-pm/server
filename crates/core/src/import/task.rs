// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{
    insert_resource,
    project::{
        find_status, insert_field, insert_field_option, insert_section, insert_status,
        TemplateField, TemplateFieldOption, TemplateSection, TemplateStatus,
    },
    remap_keys,
};
use crate::{
    actor::Actor,
    database::query::{col, or, Insert, Order, Select},
    entities::{
        activity::{ActivityLogEntity, CreateActivityLogData},
        fields::{validate_field_config, Field, FieldType},
        projects::{ensure_project_access, project_exists},
        tasks::field_value_rows,
        users::{ensure_permissions, has_permissions},
    },
    export::{resolve_value, Schedule, TemplateDate, FORMAT_VERSION},
    utils::{error::LateriteError, order::generate_key_between},
    AppState,
};

#[derive(Deserialize)]
struct TemplateUser {
    user_id: Uuid,
    email: String,
}

#[derive(Deserialize)]
struct TemplateComment {
    key: Uuid,
    parent: Option<Uuid>,
    author: Option<TemplateUser>,
    created: DateTime<Utc>,
    edited: Option<DateTime<Utc>>,
    body: Value,
}

#[derive(Deserialize)]
pub struct TemplateTask {
    key: Uuid,
    name: String,
    description: Option<Value>,
    due_start: Option<TemplateDate>,
    due_end: Option<TemplateDate>,
    closed: Option<DateTime<Utc>>,
    section: Option<Uuid>,
    status: Option<Uuid>,
    order_key: Option<String>,
    /// The values the task holds for the fields, keyed by the key of the field.
    #[serde(default)]
    fields: Map<String, Value>,
    assignee: Option<TemplateUser>,
    /// The importing actor takes its place when it is missing or matches no
    /// user of this instance.
    creator: Option<TemplateUser>,
    collaborators: Vec<TemplateUser>,
    comments: Vec<TemplateComment>,
    subtasks: Vec<TemplateTask>,
}

#[derive(Deserialize)]
pub struct TaskImport {
    format_version: u32,
    statuses: Vec<TemplateStatus>,
    /// Missing from documents exported before fields were part of them.
    #[serde(default)]
    fields: Vec<TemplateField>,
    sections: Vec<TemplateSection>,
    task: TemplateTask,
}

/// A field of the project the tasks are imported into, with the ids its
/// options have there.
pub(super) struct ImportedField {
    pub(super) field: Field,
    pub(super) options: HashSet<Uuid>,
}

pub(super) fn assign_task_keys(tasks: &[TemplateTask], keys: &mut HashMap<Uuid, Uuid>) {
    let mut pending: Vec<&TemplateTask> = tasks.iter().collect();
    while let Some(task) = pending.pop() {
        keys.insert(task.key, Uuid::new_v4());
        for comment in &task.comments {
            keys.insert(comment.key, Uuid::new_v4());
        }
        pending.extend(&task.subtasks);
    }
}

/// Maps exported user ids to users of this instance, by id first and by email
/// otherwise. Users matching neither are left out.
async fn resolve_users(
    state: &AppState,
    tasks: &[TemplateTask],
) -> Result<HashMap<Uuid, Uuid>, LateriteError> {
    let mut users: Vec<&TemplateUser> = Vec::new();
    let mut pending: Vec<&TemplateTask> = tasks.iter().collect();
    while let Some(task) = pending.pop() {
        users.extend(&task.assignee);
        users.extend(&task.creator);
        users.extend(&task.collaborators);
        users.extend(task.comments.iter().filter_map(|c| c.author.as_ref()));
        pending.extend(&task.subtasks);
    }

    // An empty list would build an invalid `IN ()`.
    if users.is_empty() {
        return Ok(HashMap::new());
    }

    let user_ids: Vec<Uuid> = users.iter().map(|user| user.user_id).collect();
    let emails: Vec<String> = users.iter().map(|user| user.email.clone()).collect();

    let rows = Select::new("users", state)
        .columns(["user_id", "email"])
        .filter_group(or(&[
            col("user_id").in_values(&user_ids),
            col("email").in_values(&emails),
        ]))
        .limit(100_000)
        .fetch_all::<(Uuid, String)>()
        .await?;

    let existing: HashSet<Uuid> = rows.iter().map(|(user_id, _)| *user_id).collect();
    let by_email: HashMap<&str, Uuid> = rows
        .iter()
        .map(|(user_id, email)| (email.as_str(), *user_id))
        .collect();

    Ok(users
        .into_iter()
        .filter_map(|user| {
            let resolved = match existing.contains(&user.user_id) {
                true => Some(user.user_id),
                false => by_email.get(user.email.as_str()).copied(),
            };

            resolved.map(|user_id| (user.user_id, user_id))
        })
        .collect())
}

/// The section and last order key of the assignee's own task list. The section
/// is created when the user has none yet.
async fn assignee_list(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    assignee_id: Uuid,
) -> Result<(Uuid, Option<String>), LateriteError> {
    let section = Select::new("task_sections", state)
        .column("section_id")
        .filter(col("section_associated_id").eq(assignee_id))
        .order_by(vec!["section_order_key".to_string()])
        .collate("C".to_string())
        .fetch_one_with::<_, (Uuid,)>(&mut **tx)
        .await;

    let section_id = match section {
        Ok((section_id,)) => section_id,
        Err(e) if e.error == "row-not-found" => {
            let section_id = Uuid::new_v4();
            insert_resource(tx, state, section_id, "task_section").await?;

            Insert::new("task_sections", state)
                .set("section_id", section_id)
                .set("section_name", "recently-assigned".to_string())
                .set("section_order_key", generate_key_between(None, None)?)
                .set("section_associated_id", assignee_id)
                .execute_with(&mut **tx)
                .await?;

            section_id
        }
        Err(e) => return Err(e),
    };

    // Order keys only sort correctly byte-wise, hence COLLATE "C"
    let last_key = match Select::new("task_associations", state)
        .column("task_association_order_key")
        .filter(col("task_association_associated_id").eq(assignee_id))
        .filter(col("task_association_type").eq("assignee"))
        .filter(col("task_association_order_key").is_not_null())
        .order_by(vec!["task_association_order_key".to_string()])
        .order(Order::Desc)
        .collate("C".to_string())
        .fetch_one_with::<_, (String,)>(&mut **tx)
        .await
    {
        Ok((order_key,)) => Some(order_key),
        Err(e) if e.error == "row-not-found" => None,
        Err(e) => return Err(e),
    };

    Ok((section_id, last_key))
}

/// Inserts the tasks as top-level tasks of the project, with everything below
/// them. `keys` must hold every task and comment (see `assign_task_keys`) next
/// to the sections and statuses the tasks may point at; a reference
/// to a key it doesn't hold is dropped. `fields` holds the fields the tasks
/// may have a value for, by their id in the project. A value for another
/// field, or one that doesn't fit the field, is dropped as well. Relative
/// dates count from `schedule`, and fail the import without one.
///
/// Every task gets a single `import` activity log entry. Nothing else is logged
/// for it and nobody is notified. With `with_project` the entry holds the id
/// of the project the task was imported along with. Returns the number of
/// tasks inserted.
#[allow(clippy::too_many_arguments)]
pub(super) async fn insert_tasks(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    project_id: Uuid,
    tasks: Vec<TemplateTask>,
    keys: &HashMap<Uuid, Uuid>,
    fields: &HashMap<Uuid, ImportedField>,
    schedule: Option<Schedule>,
    with_project: bool,
    actor: Actor,
) -> Result<usize, LateriteError> {
    let mut task_count = 0;
    let users = resolve_users(state, &tasks).await?;
    let mut assignee_lists: HashMap<Uuid, (Uuid, Option<String>)> = HashMap::new();

    let mut pending: Vec<(TemplateTask, Option<Uuid>)> =
        tasks.into_iter().map(|task| (task, None)).collect();

    while let Some((mut task, parent)) = pending.pop() {
        let task_id = keys[&task.key];

        if let Some(description) = task.description.as_mut() {
            remap_keys(description, keys);
        }

        insert_resource(tx, state, task_id, "task").await?;

        Insert::new("tasks", state)
            .set("task_id", task_id)
            .set("task_name", task.name)
            .set("task_description", task.description)
            .set(
                "task_due_start",
                task.due_start
                    .map(|due| due.resolve(schedule.as_ref()))
                    .transpose()?,
            )
            .set(
                "task_due_end",
                task.due_end
                    .map(|due| due.resolve(schedule.as_ref()))
                    .transpose()?,
            )
            .set("task_closed", task.closed)
            .set(
                "task_creator_id",
                task.creator
                    .as_ref()
                    .and_then(|user| users.get(&user.user_id).copied())
                    .unwrap_or(actor.as_uuid()),
            )
            .execute_with(&mut **tx)
            .await?;

        let (associated_id, association_type) = match parent {
            Some(parent) => (parent, "task"),
            None => (project_id, "project"),
        };
        let status = task.status.and_then(|key| keys.get(&key).copied());

        let (association_id,) = Insert::new("task_associations", state)
            .set("task_association_task_id", task_id)
            .set("task_association_associated_id", associated_id)
            .set("task_association_type", association_type)
            .set(
                "task_association_section_id",
                task.section.and_then(|key| keys.get(&key).copied()),
            )
            .set("task_association_status", status)
            .set("task_association_status_date", status.map(|_| Utc::now()))
            .set("task_association_order_key", task.order_key)
            .returning("task_association_id")
            .fetch_one_with::<_, (i32,)>(&mut **tx)
            .await?;

        for (field_key, mut value) in task.fields {
            let Some((field_id, imported)) = Uuid::parse_str(&field_key)
                .ok()
                .and_then(|key| keys.get(&key))
                .and_then(|field_id| Some((*field_id, fields.get(field_id)?)))
            else {
                continue;
            };

            // Only the value of a select or tags field holds keys. The text of
            // another field is left as it is, even when it reads like one.
            if imported.field.field_type.has_options() {
                remap_keys(&mut value, keys);
            }

            if imported.field.field_type == FieldType::Date {
                resolve_value(&mut value, schedule.as_ref())?;
            }

            // A tag the project has no option for is dropped on its own.
            if let Value::Array(tags) = &mut value {
                tags.retain(|tag| {
                    tag.as_str()
                        .and_then(|tag| Uuid::parse_str(tag).ok())
                        .is_some_and(|tag| imported.options.contains(&tag))
                });
            }

            let Some((rows, option_ids)) =
                field_value_rows(state, &imported.field, field_id, association_id, &value)
            else {
                continue;
            };

            if !option_ids.iter().all(|id| imported.options.contains(id)) {
                continue;
            }

            for row in rows {
                row.execute_with(&mut **tx).await?;
            }
        }

        CreateActivityLogData {
            log_entity: ActivityLogEntity::Task,
            log_action: "import".to_string(),
            log_entity_id: task_id,
            log_associated_id: Some(associated_id),
            log_meta: with_project.then(|| json!({ "project_id": project_id })),
            log_user_id: actor,
        }
        .insert_with(&mut **tx, state)
        .await?;
        task_count += 1;

        let assignee = task
            .assignee
            .as_ref()
            .and_then(|user| users.get(&user.user_id).copied());

        // An assignee always collaborates on the task as well. Two exported users
        // can resolve to the same one, and a duplicate would abort the transaction.
        let collaborators: HashSet<Uuid> = task
            .collaborators
            .iter()
            .filter_map(|user| users.get(&user.user_id).copied())
            .chain(assignee)
            .collect();

        for collaborator in collaborators {
            Insert::new("task_associations", state)
                .set("task_association_task_id", task_id)
                .set("task_association_associated_id", collaborator)
                .set("task_association_type", "user")
                .execute_with(&mut **tx)
                .await?;
        }

        if let Some(assignee) = assignee {
            let (section_id, last_key) = match assignee_lists.remove(&assignee) {
                Some(list) => list,
                None => assignee_list(tx, state, assignee).await?,
            };
            let order_key = generate_key_between(last_key.as_deref(), None)?;

            Insert::new("task_associations", state)
                .set("task_association_task_id", task_id)
                .set("task_association_associated_id", assignee)
                .set("task_association_type", "assignee")
                .set("task_association_section_id", section_id)
                .set("task_association_order_key", order_key.clone())
                .execute_with(&mut **tx)
                .await?;

            assignee_lists.insert(assignee, (section_id, Some(order_key)));
        }

        // A parent that isn't inserted yet can't be referenced.
        let mut inserted: HashSet<Uuid> = HashSet::new();
        for mut comment in task.comments {
            let comment_id = keys[&comment.key];
            remap_keys(&mut comment.body, keys);

            insert_resource(tx, state, comment_id, "comment").await?;

            Insert::new("comments", state)
                .set("comment_id", comment_id)
                .set("comment_associated_id", task_id)
                .set("comment_association_type", "task")
                .set(
                    "comment_parent_id",
                    comment
                        .parent
                        .and_then(|key| keys.get(&key).copied())
                        .filter(|parent| inserted.contains(parent)),
                )
                .set(
                    "comment_user_id",
                    comment
                        .author
                        .as_ref()
                        .and_then(|user| users.get(&user.user_id).copied()),
                )
                .set("comment_body", comment.body)
                .set("comment_created", comment.created)
                .set("comment_edited", comment.edited)
                .execute_with(&mut **tx)
                .await?;

            inserted.insert(comment_id);
        }

        pending.extend(
            task.subtasks
                .into_iter()
                .map(|subtask| (subtask, Some(task_id))),
        );
    }

    Ok(task_count)
}

/// Adds the task to the project, at the end of its section, and returns its id.
/// Statuses, sections and fields are matched to the ones of the project by id
/// or name and created when there is no match, and so are the options of a
/// matched field. A field only matches one of the same type. Without the
/// permission to create a status, field or option, the tasks pointing at it
/// lose it instead.
pub async fn import_task(
    state: &AppState,
    data: TaskImport,
    project_id: Uuid,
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

    let user_id = actor.as_uuid();

    project_exists(state, &project_id).await?;
    ensure_project_access(state, project_id, user_id).await?;
    ensure_permissions(user_id, &[project_id], &["tasks:create"], state).await?;

    let mut keys: HashMap<Uuid, Uuid> = HashMap::new();

    // Statuses are created under the same permission as fields and their options.
    let create_fields =
        has_permissions(user_id, &[project_id], &["fields:create"], state).await?;
    let mut new_statuses = Vec::new();
    for status in data.statuses {
        match find_status(state, &status, Some(project_id)).await? {
            Some(status_id) => {
                keys.insert(status.key, status_id);
            }
            None if create_fields => {
                keys.insert(status.key, Uuid::new_v4());
                new_statuses.push(status);
            }
            None => {}
        }
    }

    let mut fields: HashMap<Uuid, ImportedField> = HashMap::new();
    let mut new_fields = Vec::new();
    let mut new_options: Vec<(Uuid, TemplateFieldOption, String)> = Vec::new();
    for field in data.fields {
        let matches = Select::new("fields", state)
            .columns(["field_id", "field_config"])
            .filter(col("field_association_type").eq("project"))
            .filter(col("field_associated_id").eq(project_id))
            .filter(col("field_type").eq(field.kind.as_str()))
            .filter_group(or(&[
                col("field_id").eq(field.key),
                col("field_name").eq(field.name.clone()),
            ]))
            .limit(100_000)
            .fetch_all::<(Uuid, Option<Value>)>()
            .await?;

        let existing = matches
            .iter()
            .find(|(field_id, _)| *field_id == field.key)
            .or(matches.first());

        match existing {
            // Values are stored the way the field of the project is set up,
            // whatever the config in the document says.
            Some((field_id, field_config)) => {
                keys.insert(field.key, *field_id);

                let existing_options = Select::new("field_options", state)
                    .columns(["option_id", "option_name", "option_order_key"])
                    .filter(col("option_field_id").eq(*field_id))
                    .order_by(vec!["option_order_key".to_string()])
                    .collate("C".to_string())
                    .limit(100_000)
                    .fetch_all::<(Uuid, String, String)>()
                    .await?;

                let mut options: HashSet<Uuid> =
                    existing_options.iter().map(|(id, _, _)| *id).collect();
                let mut last_key = existing_options.last().map(|(_, _, key)| key.clone());

                for option in field.options {
                    let existing_option = existing_options
                        .iter()
                        .find(|(id, _, _)| *id == option.key)
                        .or(existing_options
                            .iter()
                            .find(|(_, name, _)| *name == option.name));

                    match existing_option {
                        Some((option_id, _, _)) => {
                            keys.insert(option.key, *option_id);
                        }
                        // New options go after the existing ones, in exported order.
                        None if create_fields => {
                            let option_id = Uuid::new_v4();
                            let order_key = generate_key_between(last_key.as_deref(), None)?;

                            keys.insert(option.key, option_id);
                            options.insert(option_id);
                            last_key = Some(order_key.clone());
                            new_options.push((*field_id, option, order_key));
                        }
                        None => {}
                    }
                }

                fields.insert(
                    *field_id,
                    ImportedField {
                        field: Field {
                            field_name: field.name,
                            field_type: field.kind,
                            field_config: field_config.clone(),
                        },
                        options,
                    },
                );
            }
            None if create_fields => {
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
                new_fields.push(field);
            }
            None => {}
        }
    }

    let mut new_sections = Vec::new();
    for section in data.sections {
        let matches = Select::new("task_sections", state)
            .column("section_id")
            .filter(col("section_associated_id").eq(project_id))
            .filter_group(or(&[
                col("section_id").eq(section.key),
                col("section_name").eq(section.name.clone()),
            ]))
            .limit(100_000)
            .fetch_all::<(Uuid,)>()
            .await?;

        let existing = matches
            .iter()
            .find(|(section_id,)| *section_id == section.key)
            .or(matches.first());

        match existing {
            Some((section_id,)) => {
                keys.insert(section.key, *section_id);
            }
            None => {
                keys.insert(section.key, Uuid::new_v4());
                new_sections.push(section);
            }
        }
    }

    let mut task = data.task;
    assign_task_keys(std::slice::from_ref(&task), &mut keys);
    let task_id = keys[&task.key];
    let task_name = task.name.clone();

    // Same as a created task: its creator collaborates on it. Only the id is
    // needed to resolve a user of this instance.
    if let Actor::User(user_id) = actor {
        task.collaborators.push(TemplateUser {
            user_id: user_id.as_uuid(),
            email: String::new(),
        });
    }

    // The exported order key belongs to the list the task came from. Order keys
    // only sort correctly byte-wise, hence COLLATE "C"
    let last = Select::new("task_associations", state)
        .column("task_association_order_key")
        .filter(col("task_association_associated_id").eq(project_id))
        .filter(col("task_association_type").eq("project"))
        .filter(col("task_association_order_key").is_not_null())
        .order_by(vec!["task_association_order_key".to_string()])
        .order(Order::Desc)
        .collate("C".to_string());
    let last = match task.section.and_then(|key| keys.get(&key).copied()) {
        Some(section_id) => last.filter(col("task_association_section_id").eq(section_id)),
        None => last.filter(col("task_association_section_id").is_null()),
    };
    task.order_key = Some(match last.fetch_one::<(String,)>().await {
        Ok((order_key,)) => generate_key_between(Some(order_key.as_str()), None)?,
        Err(e) if e.error == "row-not-found" => generate_key_between(None, None)?,
        Err(e) => return Err(e),
    });

    // New sections go after the existing ones, in exported order.
    let mut section_key = match Select::new("task_sections", state)
        .column("section_order_key")
        .filter(col("section_associated_id").eq(project_id))
        .order_by(vec!["section_order_key".to_string()])
        .order(Order::Desc)
        .collate("C".to_string())
        .fetch_one::<(String,)>()
        .await
    {
        Ok((order_key,)) => Some(order_key),
        Err(e) if e.error == "row-not-found" => None,
        Err(e) => return Err(e),
    };

    let mut tx = state.db_pool.begin().await?;

    for status in &new_statuses {
        insert_status(&mut tx, state, keys[&status.key], project_id, status).await?;
    }

    for field in &new_fields {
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

    for (field_id, option, order_key) in &new_options {
        insert_field_option(&mut tx, state, keys[&option.key], *field_id, option, order_key)
            .await?;
    }

    for section in &new_sections {
        let order_key = generate_key_between(section_key.as_deref(), None)?;
        insert_section(
            &mut tx,
            state,
            keys[&section.key],
            project_id,
            section,
            &order_key,
        )
        .await?;
        section_key = Some(order_key);
    }

    let task_count = insert_tasks(
        &mut tx,
        state,
        project_id,
        vec![task],
        &keys,
        &fields,
        None,
        false,
        actor,
    )
    .await?;

    CreateActivityLogData {
        log_entity: ActivityLogEntity::Project,
        log_action: "import-task".to_string(),
        log_entity_id: project_id,
        log_associated_id: None,
        log_meta: Some(json!({
            "task_id": task_id,
            "task_name": task_name,
            "task_count": task_count,
        })),
        log_user_id: actor,
    }
    .insert_with(&mut *tx, state)
    .await?;

    tx.commit().await?;

    Ok(task_id)
}
