// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::entities::roles::get_role_permissions;
use laterite_testing::{error_code, TestApp};
use uuid::Uuid;

#[tokio::test]
async fn a_bound_role_is_checked_against_its_own_scope() {
    let app = TestApp::new().await;
    let project_a = app.project().await;
    let project_b = app.project().await;

    let reader_role = app
        .role("Reader", Some("project"), Some(project_a), &["roles:read"])
        .await;
    let reader_a = app.member(project_a, reader_role).await;
    let role_a = app
        .role(
            "Project A Editor",
            Some("project"),
            Some(project_a),
            &["tasks:update", "tasks:read"],
        )
        .await;
    let role_b = app
        .role(
            "Project B Editor",
            Some("project"),
            Some(project_b),
            &["tasks:delete"],
        )
        .await;

    let perms = get_role_permissions(&app.state, &role_a, None, &reader_a)
        .await
        .expect("project A reader reads project A role");
    assert_eq!(perms, vec!["tasks:read", "tasks:update"]);

    let refused = get_role_permissions(&app.state, &role_b, Some(project_a), &reader_a).await;
    assert_eq!(error_code(refused), "insufficient-permissions");

    let global_reader = app.user().await;
    app.grant(global_reader, "roles:read", None).await;
    let perms = get_role_permissions(&app.state, &role_b, None, &global_reader)
        .await
        .expect("global reader reads project B role");
    assert_eq!(perms, vec!["tasks:delete"]);
}

#[tokio::test]
async fn a_global_role_and_a_missing_role_require_global_roles_read() {
    let app = TestApp::new().await;
    let project_a = app.project().await;

    let reader_role = app
        .role("Reader", Some("project"), Some(project_a), &["roles:read"])
        .await;
    let reader_a = app.member(project_a, reader_role).await;
    let global_role = app
        .role("Org Admin", None, None, &["users:block", "roles:read"])
        .await;
    let missing = Uuid::new_v4();

    let refused_global =
        get_role_permissions(&app.state, &global_role, Some(project_a), &reader_a).await;
    assert_eq!(error_code(refused_global), "insufficient-permissions");

    let refused_missing =
        get_role_permissions(&app.state, &missing, Some(project_a), &reader_a).await;
    assert_eq!(error_code(refused_missing), "insufficient-permissions");

    let global_reader = app.user().await;
    app.grant(global_reader, "roles:read", None).await;

    let perms = get_role_permissions(&app.state, &global_role, None, &global_reader)
        .await
        .expect("global reader reads global role");
    assert_eq!(perms, vec!["roles:read", "users:block"]);

    let not_found = get_role_permissions(&app.state, &missing, None, &global_reader).await;
    assert_eq!(error_code(not_found), "role-not-found");
}

#[tokio::test]
async fn an_unbound_project_role_accepts_a_scoped_roles_read_grant() {
    let app = TestApp::new().await;
    let project_a = app.project().await;
    let project_b = app.project().await;

    let reader_role = app
        .role("Reader", Some("project"), Some(project_a), &["roles:read"])
        .await;
    let reader_a = app.member(project_a, reader_role).await;
    let shared_role = app
        .role("Shared Editor", Some("project"), None, &["tasks:update"])
        .await;

    let perms = get_role_permissions(&app.state, &shared_role, Some(project_a), &reader_a)
        .await
        .expect("project A reader reads shared project role");
    assert_eq!(perms, vec!["tasks:update"]);

    for scope in [None, Some(project_b)] {
        let refused = get_role_permissions(&app.state, &shared_role, scope, &reader_a).await;
        assert_eq!(error_code(refused), "insufficient-permissions", "{scope:?}");
    }

    let outsider = app.user().await;
    let refused = get_role_permissions(&app.state, &shared_role, Some(project_a), &outsider).await;
    assert_eq!(error_code(refused), "insufficient-permissions");
}
