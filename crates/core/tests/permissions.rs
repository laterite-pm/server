// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    actor::SystemActor,
    database::query::{col, Delete, Insert},
    entities::{
        tasks::get_task_permission_associated_ids,
        users::{ensure_permissions, get_user_permissions, has_permissions, ScopedPermission},
    },
};
use laterite_testing::{error_code, TestApp};
use uuid::Uuid;

async fn project(app: &TestApp) -> Uuid {
    Insert::new("projects", &app.state)
        .set("project_name", "Project")
        .entity_column("project_id")
        .returning("project_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a project row")
        .0
}

async fn task_in(app: &TestApp, project_id: Uuid) -> Uuid {
    let task_id = Insert::new("tasks", &app.state)
        .set("task_name", "Task")
        .set("task_creator_id", app.user().await)
        .entity_column("task_id")
        .returning("task_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a task row")
        .0;

    associate(&app, task_id, "project", project_id).await;

    task_id
}

/// Links the task to `associated`, a project or a user, as `kind` says.
async fn associate(app: &TestApp, task_id: Uuid, kind: &'static str, associated: Uuid) {
    Insert::new("task_associations", &app.state)
        .set("task_association_task_id", task_id)
        .set("task_association_type", kind)
        .set("task_association_associated_id", associated)
        .execute()
        .await
        .expect("a task association row");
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

/// A role with `permissions`, for every project or only for `project`.
async fn role(app: &TestApp, name: &str, project: Option<Uuid>, permissions: &[&str]) -> Uuid {
    let role_id = Insert::new("roles", &app.state)
        .set("role_name", name.to_string())
        .set("role_association_type", project.map(|_| "project".to_string()))
        .set("role_associated_id", project)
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

    role_id
}

async fn holds(app: &TestApp, user_id: Uuid, role_id: Uuid, project: Option<Uuid>) {
    Insert::new("user_roles", &app.state)
        .set("role_user_id", user_id)
        .set("role_id", role_id)
        .set("role_associated_id", project)
        .execute()
        .await
        .expect("a user role row");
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

async fn may(app: &TestApp, user_id: Uuid, resources: &[Uuid], permission: &str) -> bool {
    has_permissions(user_id, resources, &[permission], &app.state)
        .await
        .expect("the permission check")
}

fn scoped(permission: &str, resource_id: Option<Uuid>) -> ScopedPermission {
    ScopedPermission {
        permission: permission.to_string(),
        resource_id,
        role_id: None,
    }
}

#[tokio::test]
async fn a_user_without_a_grant_is_refused() {
    let app = TestApp::new().await;
    let user_id = app.user().await;

    assert!(!may(&app, user_id, &[], "tasks:read").await);

    let refused = ensure_permissions(user_id, &[], &["tasks:read"], &app.state).await;

    assert_eq!(error_code(refused), "insufficient-permissions");
}

#[tokio::test]
async fn a_permission_counts_held_directly_or_through_a_role() {
    let app = TestApp::new().await;
    let project_id = project(&app).await;
    let direct = app.user().await;
    let through_role = app.user().await;
    let writer = role(&app, "Writer", None, &["tasks:update"]).await;

    grant(&app, direct, "tasks:update", None).await;
    holds(&app, through_role, writer, None).await;

    for user_id in [direct, through_role] {
        assert!(may(&app, user_id, &[], "tasks:update").await, "{user_id}");
        assert!(may(&app, user_id, &[project_id], "tasks:update").await, "{user_id}");
    }
}

#[tokio::test]
async fn one_of_the_required_permissions_is_enough() {
    let app = TestApp::new().await;
    let user_id = app.user().await;

    grant(&app, user_id, "tasks:update", None).await;

    let enough = has_permissions(
        user_id,
        &[],
        &["tasks:read", "tasks:update"],
        &app.state,
    )
    .await
    .unwrap();

    assert!(enough);
}

#[tokio::test]
async fn a_grant_counts_on_its_resource_and_everywhere_when_global() {
    let app = TestApp::new().await;
    let project_id = project(&app).await;
    let other_project_id = project(&app).await;
    let in_project = app.user().await;
    let everywhere = app.user().await;

    grant(&app, in_project, "tasks:read", Some(project_id)).await;
    grant(&app, everywhere, "tasks:read", None).await;

    assert!(may(&app, in_project, &[project_id], "tasks:read").await);
    assert!(!may(&app, in_project, &[other_project_id], "tasks:read").await);
    assert!(!may(&app, in_project, &[], "tasks:read").await);

    assert!(may(&app, everywhere, &[], "tasks:read").await);
    assert!(may(&app, everywhere, &[other_project_id], "tasks:read").await);
}

#[tokio::test]
async fn a_project_role_stops_counting_once_the_user_is_no_longer_a_collaborator() {
    let app = TestApp::new().await;
    let project_id = project(&app).await;
    let user_id = app.user().await;
    let writer = role(&app, "Writer", None, &["tasks:update"]).await;

    collaborator(&app, project_id, user_id).await;
    holds(&app, user_id, writer, Some(project_id)).await;

    assert!(may(&app, user_id, &[project_id], "tasks:update").await);

    Delete::new("project_associations", &app.state)
        .filter(col("project_association_project_id").eq(project_id))
        .filter(col("project_association_type").eq("user"))
        .filter(col("project_association_associated_id").eq(user_id))
        .execute()
        .await
        .unwrap();

    assert!(!may(&app, user_id, &[project_id], "tasks:update").await);
}

#[tokio::test]
async fn a_role_bound_to_an_association_only_counts_for_that_association() {
    let app = TestApp::new().await;
    let project_id = project(&app).await;
    let other_project_id = project(&app).await;
    let user_id = app.user().await;
    let writer = role(&app, "Writer", Some(project_id), &["tasks:update"]).await;

    collaborator(&app, project_id, user_id).await;
    collaborator(&app, other_project_id, user_id).await;
    holds(&app, user_id, writer, Some(other_project_id)).await;

    assert!(!may(&app, user_id, &[other_project_id], "tasks:update").await);

    holds(&app, user_id, writer, Some(project_id)).await;

    assert!(may(&app, user_id, &[project_id], "tasks:update").await);
}

#[tokio::test]
async fn a_global_grant_absorbs_the_scoped_one() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let project_id = project(&app).await;
    let task_id = task_in(&app, project_id).await;

    grant(&app, user_id, "tasks:read", None).await;
    grant(&app, user_id, "tasks:read", Some(project_id)).await;
    grant(&app, user_id, "tasks:update", Some(project_id)).await;

    let listed = get_user_permissions(user_id, Some(task_id), &app.state)
        .await
        .unwrap();

    assert_eq!(
        listed,
        [
            scoped("tasks:read", None),
            scoped("tasks:update", Some(project_id)),
        ]
    );
}

#[tokio::test]
async fn task_permissions_are_inherited_through_the_project() {
    let app = TestApp::new().await;
    let project_id = project(&app).await;
    let other_project_id = project(&app).await;
    let task_id = task_in(&app, project_id).await;
    let other_task_id = task_in(&app, other_project_id).await;
    let user_id = app.user().await;

    grant(&app, user_id, "tasks:read", Some(project_id)).await;

    let of_task = get_task_permission_associated_ids(&app.state, task_id)
        .await
        .unwrap();
    let of_other_task = get_task_permission_associated_ids(&app.state, other_task_id)
        .await
        .unwrap();

    assert!(may(&app, user_id, &of_task, "tasks:read").await);
    assert!(!may(&app, user_id, &of_other_task, "tasks:read").await);
}

#[tokio::test]
async fn a_task_takes_a_permission_granted_on_itself_or_on_a_user_it_is_associated_with() {
    let app = TestApp::new().await;
    let project_id = project(&app).await;
    let task_id = task_in(&app, project_id).await;
    let assignee = app.user().await;
    let on_task = app.user().await;
    let on_user = app.user().await;

    associate(&app, task_id, "user", assignee).await;
    grant(&app, on_task, "tasks:read", Some(task_id)).await;
    grant(&app, on_user, "tasks:read", Some(assignee)).await;

    let of_task = get_task_permission_associated_ids(&app.state, task_id)
        .await
        .unwrap();

    assert!(may(&app, on_task, &of_task, "tasks:read").await);
    assert!(may(&app, on_user, &of_task, "tasks:read").await);
}

#[tokio::test]
async fn a_system_actor_has_every_permission() {
    let app = TestApp::new().await;

    for system in [SystemActor::Cli, SystemActor::Cron] {
        assert!(may(&app, system.sentinel_uuid(), &[], "users:grant-permissions").await);
    }
}
