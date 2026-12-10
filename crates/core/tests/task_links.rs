// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    database::query::{col, Insert, Select},
    entities::tasks::{
        create_task, ensure_task_access, link_task, set_task_assignee, CreateTaskAssociationData,
        CreateTaskData, TaskCollaborators,
    },
    utils::error::LateriteError,
};
use laterite_testing::{error_code, TestApp};
use serde_json::json;
use uuid::Uuid;

async fn task_in(app: &TestApp, project_id: Uuid) -> Uuid {
    let task_id = Insert::new("tasks", &app.state)
        .set("task_name", "Task".to_string())
        .set("task_creator_id", app.user().await)
        .entity_column("task_id")
        .returning("task_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a task row")
        .0;

    Insert::new("task_associations", &app.state)
        .set("task_association_task_id", task_id)
        .set("task_association_type", "project")
        .set("task_association_associated_id", project_id)
        .execute()
        .await
        .expect("a task association row");

    task_id
}

async fn collaborator(app: &TestApp, project_id: Uuid, user_id: Uuid) {
    Insert::new("project_associations", &app.state)
        .set("project_association_associated_id", user_id)
        .set("project_association_project_id", project_id)
        .set("project_association_type", "user")
        .execute()
        .await
        .expect("a project collaborator row");
}

/// A collaborator of the project holding `permissions` in it through a role.
async fn member(app: &TestApp, project_id: Uuid, permissions: &[&str]) -> Uuid {
    let user_id = app.user().await;
    let role_id = Insert::new("roles", &app.state)
        .set("role_name", Uuid::new_v4().to_string())
        .set("role_association_type", "project".to_string())
        .returning("role_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a role row")
        .0;

    for permission in permissions {
        Insert::new("role_permissions", &app.state)
            .set("role_id", role_id)
            .set("permission", permission.to_string())
            .execute()
            .await
            .expect("a role permission row");
    }

    Insert::new("user_roles", &app.state)
        .set("role_user_id", user_id)
        .set("role_id", role_id)
        .set("role_associated_id", project_id)
        .execute()
        .await
        .expect("a user role row");
    collaborator(app, project_id, user_id).await;

    user_id
}

/// Grants `permission` to the user, on `resource` or everywhere when it is `None`.
async fn grant(app: &TestApp, user_id: Uuid, permission: &str, resource: Option<Uuid>) {
    Insert::new("user_permissions", &app.state)
        .set("user_id", user_id)
        .set("permission", permission.to_string())
        .set("resource_id", resource)
        .execute()
        .await
        .expect("a permission row");
}

/// The kinds of link the task has with `associated_id`.
async fn links(app: &TestApp, task_id: Uuid, associated_id: Uuid) -> Vec<Option<String>> {
    let mut kinds: Vec<Option<String>> = Select::new("task_associations", &app.state)
        .column("task_association_type")
        .filter(col("task_association_task_id").eq(task_id))
        .filter(col("task_association_associated_id").eq(associated_id))
        .fetch_all::<(Option<String>,)>()
        .await
        .unwrap()
        .into_iter()
        .map(|(kind,)| kind)
        .collect();

    kinds.sort();
    kinds
}

async fn link_count(app: &TestApp, task_id: Uuid) -> usize {
    Select::new("task_associations", &app.state)
        .column("task_association_id")
        .filter(col("task_association_task_id").eq(task_id))
        .fetch_all::<(i32,)>()
        .await
        .unwrap()
        .len()
}

async fn link(
    app: &TestApp,
    user_id: Uuid,
    task_id: Uuid,
    linked_to: Uuid,
    kind: Option<&str>,
) -> Result<(), LateriteError> {
    link_task(
        &app.state,
        &user_id,
        &CreateTaskAssociationData {
            task_association_associated_id: linked_to,
            task_association_task_id: task_id,
            task_association_order_key: None,
            task_association_section_id: None,
            task_association_type: kind.map(str::to_string),
        },
    )
    .await
}

async fn add_collaborator(
    app: &TestApp,
    user_id: Uuid,
    task_id: Uuid,
    added: Uuid,
) -> Result<(), LateriteError> {
    TaskCollaborators::new(task_id, user_id, vec![added])
        .activity_log()
        .ensure_permission()
        .create(&app.state)
        .await
}

fn kinds(kinds: &[&str]) -> Vec<Option<String>> {
    kinds.iter().map(|kind| Some(kind.to_string())).collect()
}

#[tokio::test]
async fn linking_a_task_takes_the_permission_to_update_it() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let task = task_in(&app, project).await;
    let own_project = app.project().await;
    let admin_elsewhere = member(
        &app,
        own_project,
        &["tasks:read", "tasks:create", "tasks:update"],
    )
    .await;

    let refused = link(&app, admin_elsewhere, task, own_project, Some("project")).await;

    assert_eq!(error_code(refused), "insufficient-permissions");
    assert!(links(&app, task, own_project).await.is_empty());

    let unknown = link(&app, admin_elsewhere, Uuid::new_v4(), own_project, Some("project")).await;
    assert_eq!(error_code(unknown), "task-not-found");
}

#[tokio::test]
async fn a_task_is_linked_to_a_project_the_user_can_open_and_create_tasks_in() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let task = task_in(&app, project).await;
    let target = app.project().await;
    let editor = member(&app, project, &["tasks:update"]).await;
    let reader_of_target = member(&app, project, &["tasks:update"]).await;

    collaborator(&app, target, reader_of_target).await;

    let without_anything = link(&app, editor, task, target, Some("project")).await;
    assert_eq!(error_code(without_anything), "insufficient-permissions");

    let without_create = link(&app, reader_of_target, task, target, Some("project")).await;
    assert_eq!(error_code(without_create), "insufficient-permissions");

    grant(&app, editor, "tasks:create", Some(target)).await;
    let without_access = link(&app, editor, task, target, Some("project")).await;
    assert_eq!(error_code(without_access), "insufficient-permissions");

    assert!(links(&app, task, target).await.is_empty());

    collaborator(&app, target, editor).await;
    link(&app, editor, task, target, Some("project"))
        .await
        .unwrap();

    assert_eq!(links(&app, task, target).await, kinds(&["project"]));

    let unknown = link(&app, editor, task, Uuid::new_v4(), Some("project")).await;
    assert_eq!(error_code(unknown), "project-not-found");
}

#[tokio::test]
async fn a_task_becomes_a_subtask_of_a_task_the_user_can_open_and_add_to() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let task = task_in(&app, project).await;
    let parent_project = app.project().await;
    let parent = task_in(&app, parent_project).await;
    let editor = member(&app, project, &["tasks:update"]).await;
    let may_create = member(&app, project, &["tasks:update"]).await;
    let may_read = member(&app, project, &["tasks:update"]).await;

    grant(&app, may_create, "tasks:create", Some(parent_project)).await;
    grant(&app, may_read, "tasks:read", Some(parent_project)).await;

    for user_id in [editor, may_create, may_read] {
        let refused = link(&app, user_id, task, parent, Some("task")).await;
        assert_eq!(error_code(refused), "insufficient-permissions", "{user_id}");
    }

    assert!(links(&app, task, parent).await.is_empty());

    grant(&app, editor, "tasks:read", Some(parent_project)).await;
    grant(&app, editor, "tasks:create", Some(parent_project)).await;
    link(&app, editor, task, parent, Some("task"))
        .await
        .unwrap();

    assert_eq!(links(&app, task, parent).await, kinds(&["task"]));

    let unknown = link(&app, editor, task, Uuid::new_v4(), Some("task")).await;
    assert_eq!(error_code(unknown), "task-not-found");

    // The parent can't in turn go under its own subtask.
    grant(&app, editor, "tasks:update", Some(parent_project)).await;
    let cycle = link(&app, editor, parent, task, Some("task")).await;
    assert_eq!(error_code(cycle), "task-cycle");
}

#[tokio::test]
async fn only_a_project_or_a_parent_task_can_be_linked() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let task = task_in(&app, project).await;
    let user_id = app.user().await;

    for permission in ["tasks:read", "tasks:create", "tasks:update"] {
        grant(&app, user_id, permission, None).await;
    }

    for kind in [Some("user"), Some("assignee"), Some("file"), None] {
        let refused = link(&app, user_id, task, user_id, kind).await;
        assert_eq!(error_code(refused), "invalid-association-type", "{kind:?}");
    }

    assert_eq!(link_count(&app, task).await, 1);
}

#[tokio::test]
async fn adding_a_collaborator_takes_the_permission_to_update_the_task() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let task = task_in(&app, project).await;
    let outsider = app.user().await;
    let editor = member(&app, project, &["tasks:update"]).await;
    let added = app.user().await;

    let refused = add_collaborator(&app, outsider, task, outsider).await;

    assert_eq!(error_code(refused), "insufficient-permissions");
    assert!(links(&app, task, outsider).await.is_empty());
    assert_eq!(
        error_code(ensure_task_access(&app.state, Some(task), outsider).await),
        "insufficient-permissions"
    );

    add_collaborator(&app, editor, task, added).await.unwrap();

    assert_eq!(links(&app, task, added).await, kinds(&["user"]));
    ensure_task_access(&app.state, Some(task), added)
        .await
        .unwrap();

    let unknown = add_collaborator(&app, editor, Uuid::new_v4(), added).await;
    assert_eq!(error_code(unknown), "task-not-found");
}

#[tokio::test]
async fn setting_the_assignee_takes_the_permission_to_update_the_task() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let task = task_in(&app, project).await;
    let outsider = app.user().await;
    let editor = member(&app, project, &["tasks:update"]).await;
    let assignee = app.user().await;

    let refused = set_task_assignee(&app.state, &task, &outsider, &outsider).await;

    assert_eq!(error_code(refused), "insufficient-permissions");
    assert!(links(&app, task, outsider).await.is_empty());

    set_task_assignee(&app.state, &task, &editor, &assignee)
        .await
        .unwrap();

    assert_eq!(links(&app, task, assignee).await, kinds(&["assignee", "user"]));

    let unknown = set_task_assignee(&app.state, &Uuid::new_v4(), &editor, &assignee).await;
    assert_eq!(error_code(unknown), "task-not-found");
}

#[tokio::test]
async fn a_new_task_gets_its_creator_as_collaborator_without_any_grant() {
    let app = TestApp::new().await;
    let creator = app.user().await;
    let data: CreateTaskData = serde_json::from_value(json!({ "task_name": "Mine" })).unwrap();

    let task = create_task(&app.state, &data, creator).await.unwrap();

    assert_eq!(links(&app, task, creator).await, kinds(&["user"]));
}
