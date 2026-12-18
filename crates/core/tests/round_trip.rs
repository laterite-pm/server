// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use laterite_core::{
    actor::{Actor, SystemActor},
    database::query::{col, Insert, Update},
    export::export_project,
    import::{import_project, ProjectImport},
};
use laterite_testing::TestApp;
use serde_json::{json, Value};
use uuid::Uuid;

/// Entities with an id of their own need a row in `lt_resources` before their own.
async fn resource(app: &TestApp, resource_id: Uuid, resource_type: &'static str) {
    Insert::new("resources", &app.state)
        .set("resource_id", resource_id)
        .set("resource_type", resource_type)
        .execute()
        .await
        .expect("a resource row");
}

/// A status for every project, or for `project` only.
async fn status(app: &TestApp, project: Option<Uuid>, name: &str) -> Uuid {
    Insert::new("status", &app.state)
        .set("status_name", name.to_string())
        .set("status_color", "#808080")
        .set("status_type", "task")
        .set("status_association_type", project.map(|_| "project".to_string()))
        .set("status_associated_id", project)
        .returning("status_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a status row")
        .0
}

async fn field(app: &TestApp, project_id: Uuid, kind: &'static str, name: &str) -> Uuid {
    Insert::new("fields", &app.state)
        .set("field_name", name.to_string())
        .set("field_type", kind)
        .set("field_association_type", "project")
        .set("field_associated_id", project_id)
        .returning("field_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a field row")
        .0
}

async fn option(app: &TestApp, field_id: Uuid, name: &str, order_key: &str) -> Uuid {
    Insert::new("field_options", &app.state)
        .set("option_field_id", field_id)
        .set("option_name", name.to_string())
        .set("option_order_key", order_key.to_string())
        .returning("option_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("an option row")
        .0
}

async fn section(app: &TestApp, project_id: Uuid, name: &str, order_key: &str) -> Uuid {
    let section_id = Uuid::new_v4();

    resource(app, section_id, "task_section").await;
    Insert::new("task_sections", &app.state)
        .set("section_id", section_id)
        .set("section_name", name.to_string())
        .set("section_order_key", order_key.to_string())
        .set("section_associated_id", project_id)
        .execute()
        .await
        .expect("a section row");

    section_id
}

/// Where a task sits: at the top of the project, or below `parent`.
struct Place<'a> {
    parent: Option<Uuid>,
    section: Option<Uuid>,
    status: Option<Uuid>,
    order_key: &'a str,
}

impl<'a> Place<'a> {
    fn top(section: Uuid, status: Uuid, order_key: &'a str) -> Self {
        Self {
            parent: None,
            section: Some(section),
            status: Some(status),
            order_key,
        }
    }

    fn under(parent: Uuid, status: Uuid, order_key: &'a str) -> Self {
        Self {
            parent: Some(parent),
            section: None,
            status: Some(status),
            order_key,
        }
    }
}

/// A task made by `creator`. Returns it and the association that places it.
async fn task(
    app: &TestApp,
    project_id: Uuid,
    creator: Uuid,
    name: &str,
    place: Place<'_>,
) -> (Uuid, i32) {
    let task_id = Uuid::new_v4();

    resource(app, task_id, "task").await;
    Insert::new("tasks", &app.state)
        .set("task_id", task_id)
        .set("task_name", name.to_string())
        .set("task_creator_id", creator)
        .execute()
        .await
        .expect("a task row");

    let association = Insert::new("task_associations", &app.state)
        .set("task_association_task_id", task_id)
        .set("task_association_associated_id", place.parent.unwrap_or(project_id))
        .set(
            "task_association_type",
            if place.parent.is_some() { "task" } else { "project" },
        )
        .set("task_association_section_id", place.section)
        .set("task_association_status", place.status)
        .set("task_association_order_key", place.order_key.to_string())
        .returning("task_association_id")
        .fetch_one::<(i32,)>()
        .await
        .expect("a task association row");

    (task_id, association.0)
}

/// Makes `user` the task's assignee, or a collaborator on it.
async fn on_task(app: &TestApp, task_id: Uuid, kind: &'static str, user_id: Uuid) {
    Insert::new("task_associations", &app.state)
        .set("task_association_task_id", task_id)
        .set("task_association_associated_id", user_id)
        .set("task_association_type", kind)
        .execute()
        .await
        .expect("a user on the task");
}

struct Comment {
    author: Uuid,
    parent: Option<Uuid>,
    created: DateTime<Utc>,
    edited: Option<DateTime<Utc>>,
    body: Value,
}

async fn comment(app: &TestApp, task_id: Uuid, comment: Comment) -> Uuid {
    let comment_id = Uuid::new_v4();

    resource(app, comment_id, "comment").await;
    Insert::new("comments", &app.state)
        .set("comment_id", comment_id)
        .set("comment_associated_id", task_id)
        .set("comment_association_type", "task")
        .set("comment_parent_id", comment.parent)
        .set("comment_user_id", comment.author)
        .set("comment_body", comment.body)
        .set("comment_created", comment.created)
        .set("comment_edited", comment.edited)
        .execute()
        .await
        .expect("a comment row");

    comment_id
}

/// Makes the task pick `option`, the value of a select or tags field.
async fn picks(app: &TestApp, field_id: Uuid, association: i32, option: Uuid) {
    Insert::new("field_values", &app.state)
        .set("field_value_field_id", field_id)
        .set("field_value_task_association_id", association)
        .set("field_value_option_id", option)
        .execute()
        .await
        .expect("a field value row");
}

fn moment(timestamp: &str) -> DateTime<Utc> {
    timestamp.parse().unwrap()
}

/// A document holding one paragraph, as the editor stores it.
fn text(content: &str) -> Value {
    json!({ "root": { "children": [
        { "type": "paragraph", "children": [{ "type": "text", "text": content }] },
    ] } })
}

/// A document pointing at another task by its id.
fn pointing_at(task_id: Uuid) -> Value {
    json!({ "root": { "children": [{ "type": "task", "taskId": task_id }] } })
}

/// A project holding one of everything an export carries. Returns its id.
async fn full_project(app: &TestApp) -> Uuid {
    let state = &app.state;
    let ada = app.user().await;
    let grace = app.user().await;
    let project_id = app.project().await;

    let to_do = status(app, None, "To do").await;
    let in_review = status(app, Some(project_id), "In review").await;

    let priority = field(app, project_id, "select", "Priority").await;
    let high = option(app, priority, "High", "a1").await;
    option(app, priority, "Low", "a2").await;
    let notes = field(app, project_id, "text", "Notes").await;
    let labels = field(app, project_id, "tags", "Labels").await;
    let urgent = option(app, labels, "Urgent", "a1").await;
    let later = option(app, labels, "Later", "a2").await;

    let backlog = section(app, project_id, "Backlog", "a0").await;
    let this_week = section(app, project_id, "This week", "a1").await;

    let (plan, plan_at) = task(
        app,
        project_id,
        ada,
        "Write the plan",
        Place::top(backlog, to_do, "a1"),
    )
    .await;
    let (outline, _) = task(
        app,
        project_id,
        ada,
        "Draft the outline",
        Place::under(plan, in_review, "a1"),
    )
    .await;
    let (ship, ship_at) = task(
        app,
        project_id,
        ada,
        "Ship it",
        Place::top(this_week, in_review, "a2"),
    )
    .await;

    for (task_id, who) in [(plan, ada), (plan, grace), (ship, grace)] {
        on_task(app, task_id, "user", who).await;
    }
    on_task(app, plan, "assignee", ada).await;
    on_task(app, ship, "assignee", grace).await;

    let first = comment(
        app,
        plan,
        Comment {
            author: ada,
            parent: None,
            created: moment("2026-01-02T03:04:05Z"),
            edited: None,
            body: text("Who takes this?"),
        },
    )
    .await;
    comment(
        app,
        plan,
        Comment {
            author: grace,
            parent: Some(first),
            created: moment("2026-01-03T03:04:05Z"),
            edited: Some(moment("2026-01-04T03:04:05Z")),
            body: pointing_at(outline),
        },
    )
    .await;

    picks(app, priority, plan_at, high).await;
    picks(app, labels, ship_at, urgent).await;
    picks(app, labels, ship_at, later).await;

    Insert::new("field_values", state)
        .set("field_value_field_id", notes)
        .set("field_value_task_association_id", plan_at)
        .set("field_value_text", "Ask Grace first")
        .execute()
        .await
        .expect("a field value row");

    Update::new("tasks", state)
        .set("task_description", pointing_at(plan))
        .set("task_due_start", moment("2026-02-01T00:00:00Z"))
        .set("task_due_end", moment("2026-02-03T00:00:00Z"))
        .filter(col("task_id").eq(outline))
        .execute()
        .await
        .expect("the outline's details");

    Update::new("tasks", state)
        .set("task_closed", moment("2026-03-01T00:00:00Z"))
        .filter(col("task_id").eq(ship))
        .execute()
        .await
        .expect("the shipped task's details");

    Insert::new("pages", state)
        .set("page_title", "Board")
        .set("page_type", "list")
        .set("page_meta", json!({ "task": plan, "sort": format!("field.{priority}") }))
        .set("page_order_key", "a1")
        .set("page_visibility", 1)
        .set("page_association_type", "project")
        .set("page_associated_id", project_id)
        .set("page_user_id", ada)
        .execute()
        .await
        .expect("a page row");

    Update::new("projects", state)
        .set("project_name", "Laterite")
        .set("project_description", pointing_at(plan))
        .set("project_description_title", "About")
        .set("project_color", "#4a90d9")
        .set("project_status", Some(to_do))
        .set("project_due", moment("2026-04-01T00:00:00Z"))
        .filter(col("project_id").eq(project_id))
        .execute()
        .await
        .expect("the project's details");

    project_id
}

/// The export of the project as the import reads it.
async fn document(app: &TestApp, project_id: Uuid, actor: Actor) -> Value {
    serde_json::to_value(export_project(&app.state, project_id, actor).await.unwrap()).unwrap()
}

/// Sorts what the export leaves to the database where an import keeps the ids:
/// the fields of the project, and the collaborators of a task.
fn in_stable_order(key: &str, value: &Value) -> Value {
    match value {
        Value::Array(items) => {
            let mut items: Vec<Value> =
                items.iter().map(|item| in_stable_order("", item)).collect();

            match key {
                "fields" => items.sort_by_cached_key(|field| field["name"].to_string()),
                "collaborators" => items.sort_by_cached_key(|user| user["user_id"].to_string()),
                _ => {}
            }

            Value::Array(items)
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), in_stable_order(key, value)))
                .collect(),
        ),
        _ => value.clone(),
    }
}

fn count(id: &str, ids: &mut HashMap<String, usize>) -> usize {
    let next = ids.len() + 1;

    *ids.entry(id.to_string()).or_insert(next)
}

fn numbered_text(text: &str, ids: &mut HashMap<String, usize>) -> String {
    let (prefix, id) = text.split_once("field.").unwrap_or(("", text));

    if Uuid::parse_str(id).is_ok() {
        format!("{prefix}{}", count(id, ids))
    } else {
        text.to_string()
    }
}

fn numbered(value: &Value, ids: &mut HashMap<String, usize>) -> Value {
    match value {
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| numbered(item, ids)).collect())
        }
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();

            entries.sort_by(|(a, _), (b, _)| a.cmp(b));

            let mut entries: Vec<(String, Value)> = entries
                .into_iter()
                .map(|(key, value)| (numbered_text(key, ids), numbered(value, ids)))
                .collect();

            entries.sort_by(|(a, _), (b, _)| a.cmp(b));

            Value::Object(entries.into_iter().collect())
        }
        Value::String(text) => Value::String(numbered_text(text, ids)),
        _ => value.clone(),
    }
}

/// Sorts the tags a task holds. They are stored as rows, in whatever order
/// the database returns them.
fn tags_sorted(key: &str, value: &Value) -> Value {
    match value {
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| tags_sorted("", item)).collect())
        }
        Value::Object(map) if key == "fields" => Value::Object(
            map.iter()
                .map(|(field, value)| match value {
                    Value::Array(tags) => {
                        let mut tags = tags.clone();

                        tags.sort_by_cached_key(Value::to_string);

                        (field.clone(), Value::Array(tags))
                    }
                    _ => (field.clone(), value.clone()),
                })
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), tags_sorted(key, value)))
                .collect(),
        ),
        _ => value.clone(),
    }
}

/// The document with every id replaced by a number, in order of first appearance,
/// so two exports of the same project compare equal once their ids differ.
fn apart_from_ids(document: &Value) -> String {
    let document = in_stable_order("", document);
    let document = numbered(&document, &mut HashMap::new());

    serde_json::to_string_pretty(&tags_sorted("", &document)).unwrap()
}

#[tokio::test]
async fn a_project_comes_back_from_an_export_and_an_import_apart_from_its_ids() {
    let app = TestApp::new().await;
    let project_id = full_project(&app).await;
    let cli = Actor::System(SystemActor::Cli);

    let before = document(&app, project_id, cli).await;
    let data = serde_json::from_value::<ProjectImport>(before.clone()).unwrap();
    let copy = import_project(&app.state, data, "Laterite".to_string(), None, cli)
        .await
        .unwrap();
    let after = document(&app, copy, cli).await;

    assert_eq!(apart_from_ids(&before), apart_from_ids(&after));
}
