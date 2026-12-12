// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    actor::Actor,
    entities::users::{has_permissions, set_user_roles, UserRole},
    utils::error::LateriteError,
};
use laterite_testing::{error_code, TestApp};
use uuid::Uuid;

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
    let admin_role = app.role("Admin", Some("project"), None, &["users:grant-permissions"]).await;
    let admin = app.member(project, admin_role).await;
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

    assert_eq!(app.roles_of(admin).await, held);
    assert!(may_grant(&app, admin, &[project]).await);
    assert!(!may_grant(&app, admin, &[]).await);
    assert!(!may_grant(&app, admin, &[other_project]).await);
}

#[tokio::test]
async fn roles_set_within_a_project_replace_only_the_ones_held_there() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let other_project = app.project().await;
    let admin_role = app.role("Admin", Some("project"), None, &["users:grant-permissions"]).await;
    let editor = app.role("Editor", Some("project"), None, &["tasks:update"]).await;
    let viewer = app.role("Viewer", Some("project"), None, &["tasks:read"]).await;
    let admin = app.member(project, admin_role).await;
    let user_id = app.member(project, editor).await;

    app.holds(user_id, editor, None).await;
    app.holds(user_id, viewer, Some(other_project)).await;

    set_roles(&app, admin, user_id, &[(viewer, Some(project))], Some(project))
        .await
        .unwrap();

    assert_eq!(
        app.roles_of(user_id).await,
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
    let admin_role = app.role("Admin", Some("project"), None, &["users:grant-permissions"]).await;
    let project_admin = app.member(project, admin_role).await;
    let admin_everywhere = app.user().await;
    let user_id = app.user().await;

    app.holds(admin_everywhere, admin_role, None).await;

    let refused = set_roles(&app, project_admin, user_id, &[(admin_role, None)], None).await;
    assert_eq!(error_code(refused), "insufficient-permissions");
    assert!(app.roles_of(user_id).await.is_empty());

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
        app.roles_of(user_id).await,
        sorted(vec![(admin_role, None), (admin_role, Some(project))])
    );
}

#[tokio::test]
async fn a_role_made_for_one_project_is_refused_in_another() {
    let app = TestApp::new().await;
    let project = app.project().await;
    let other_project = app.project().await;
    let admin_role = app.role("Admin", Some("project"), None, &["users:grant-permissions"]).await;
    let of_other_project = app
        .role(
            "Reviewer",
            Some("project"),
            Some(other_project),
            &["tasks:read"],
        )
        .await;
    let admin = app.member(project, admin_role).await;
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
    assert!(app.roles_of(user_id).await.is_empty());
}
