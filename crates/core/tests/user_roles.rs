// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    actor::Actor,
    database::query::{col, Insert, Select},
    entities::users::{has_permissions, set_user_roles, UserRole},
    utils::error::LateriteError,
};
use laterite_testing::{error_code, TestApp};
use uuid::Uuid;

/// A role with `permissions`, for every project or only for `project`.
async fn role(app: &TestApp, name: &str, project: Option<Uuid>, permissions: &[&str]) -> Uuid {
    let role_id = Insert::new("roles", &app.state)
        .set("role_name", name.to_string())
        .set("role_association_type", "project".to_string())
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

/// A collaborator of the project who holds `role_id` in it.
async fn member(app: &TestApp, project_id: Uuid, role_id: Uuid) -> Uuid {
    let user_id = app.user().await;

    Insert::new("project_associations", &app.state)
        .set("project_association_associated_id", user_id)
        .set("project_association_project_id", project_id)
        .set("project_association_type", "user")
        .execute()
        .await
        .expect("a project collaborator row");
    holds(app, user_id, role_id, Some(project_id)).await;

    user_id
}

/// Every role the user holds, with the project it is held in.
async fn roles_of(app: &TestApp, user_id: Uuid) -> Vec<(Uuid, Option<Uuid>)> {
    let mut roles = Select::new("user_roles", &app.state)
        .columns(["role_id", "role_associated_id"])
        .filter(col("role_user_id").eq(user_id))
        .fetch_all::<(Uuid, Option<Uuid>)>()
        .await
        .unwrap();

    roles.sort();
    roles
}

fn sorted(mut roles: Vec<(Uuid, Option<Uuid>)>) -> Vec<(Uuid, Option<Uuid>)> {
    roles.sort();
    roles
}

/// Sets the roles of `user_id` as `acting`, within `project` when there is one.
async fn set_roles(
    app: &TestApp,
    acting: Uuid,
    user_id: Uuid,
    roles: &[(Uuid, Option<Uuid>)],
    project: Option<Uuid>,
) -> Result<(), LateriteError> {
    let roles: Vec<UserRole> = roles
        .iter()
        .map(|(role_id, role_associated_id)| UserRole {
            role_id: *role_id,
            role_associated_id: *role_associated_id,
        })
        .collect();

    set_user_roles(
        &app.state,
        &user_id,
        &roles,
        Actor::user(acting).unwrap(),
        project,
        false,
    )
    .await
}

async fn may_grant(app: &TestApp, user_id: Uuid, resources: &[Uuid]) -> bool {
    has_permissions(user_id, resources, &["users:grant-permissions"], &app.state)
        .await
        .expect("the permission check")
}

#[tokio::test]
async fn a_role_is_only_set_within_the_project_the_request_names() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let other_project = app.project().await;
    let admin_role = role(&app, "Admin", None, &["users:grant-permissions"]).await;
    let admin = member(&app, project, admin_role).await;
    let held = vec![(admin_role, Some(project))];

    for scope in [None, Some(other_project)] {
        let alone = set_roles(&app, admin, admin, &[(admin_role, scope)], Some(project)).await;
        assert_eq!(error_code(alone), "role-not-applicable", "{scope:?}");

        let next_to_a_valid_one = set_roles(
            &app,
            admin,
            admin,
            &[(admin_role, Some(project)), (admin_role, scope)],
            Some(project),
        )
        .await;
        assert_eq!(error_code(next_to_a_valid_one), "role-not-applicable", "{scope:?}");
    }

    assert_eq!(roles_of(&app, admin).await, held);
    assert!(may_grant(&app, admin, &[project]).await);
    assert!(!may_grant(&app, admin, &[]).await);
    assert!(!may_grant(&app, admin, &[other_project]).await);
}

#[tokio::test]
async fn roles_set_within_a_project_replace_only_the_ones_held_there() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let other_project = app.project().await;
    let admin_role = role(&app, "Admin", None, &["users:grant-permissions"]).await;
    let editor = role(&app, "Editor", None, &["tasks:update"]).await;
    let viewer = role(&app, "Viewer", None, &["tasks:read"]).await;
    let admin = member(&app, project, admin_role).await;
    let user_id = member(&app, project, editor).await;

    holds(&app, user_id, editor, None).await;
    holds(&app, user_id, viewer, Some(other_project)).await;

    set_roles(&app, admin, user_id, &[(viewer, Some(project))], Some(project))
        .await
        .unwrap();

    assert_eq!(
        roles_of(&app, user_id).await,
        sorted(vec![
            (editor, None),
            (viewer, Some(other_project)),
            (viewer, Some(project)),
        ])
    );
}

#[tokio::test]
async fn setting_roles_without_naming_a_project_takes_the_permission_everywhere() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let admin_role = role(&app, "Admin", None, &["users:grant-permissions"]).await;
    let project_admin = member(&app, project, admin_role).await;
    let admin_everywhere = app.user().await;
    let user_id = app.user().await;

    holds(&app, admin_everywhere, admin_role, None).await;

    let refused = set_roles(&app, project_admin, user_id, &[(admin_role, None)], None).await;
    assert_eq!(error_code(refused), "insufficient-permissions");
    assert!(roles_of(&app, user_id).await.is_empty());

    set_roles(
        &app,
        admin_everywhere,
        user_id,
        &[(admin_role, None), (admin_role, Some(project))],
        None,
    )
    .await
    .unwrap();

    assert_eq!(
        roles_of(&app, user_id).await,
        sorted(vec![(admin_role, None), (admin_role, Some(project))])
    );
}

#[tokio::test]
async fn a_role_made_for_one_project_is_refused_in_another() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let other_project = app.project().await;
    let admin_role = role(&app, "Admin", None, &["users:grant-permissions"]).await;
    let of_other_project = role(&app, "Reviewer", Some(other_project), &["tasks:read"]).await;
    let admin = member(&app, project, admin_role).await;
    let user_id = app.user().await;

    let refused = set_roles(
        &app,
        admin,
        user_id,
        &[(of_other_project, Some(project))],
        Some(project),
    )
    .await;

    assert_eq!(error_code(refused), "role-not-applicable");
    assert!(roles_of(&app, user_id).await.is_empty());
}
