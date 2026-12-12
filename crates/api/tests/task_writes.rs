// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod common;

use actix_web::{http::StatusCode, test};
use common::Api;
use laterite_core::database::query::Insert;
use serde_json::json;
use uuid::Uuid;

#[actix_web::test]
async fn creating_a_task_enforces_permissions_and_association_rules() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let parent = api.app.task_in(project).await;
    let other_user = api.app.user().await;

    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;

    let creator_role = api
        .app
        .role("Creator", Some("project"), None, &["tasks:read", "tasks:create"])
        .await;
    let member = api.app.member(project, creator_role).await;
    let member_token = api.token(member).await;

    let forbidden = [
        json!({ "task_name": "Standalone" }),
        json!({ "task_name": "In project", "associated_id": project, "association_type": "project" }),
        json!({ "task_name": "Subtask", "associated_id": parent, "association_type": "task" }),
        json!({ "task_name": "For other", "associated_id": other_user, "association_type": "assignee" }),
        json!({ "task_name": "For self", "associated_id": outsider, "association_type": "assignee" }),
    ];

    for body in forbidden {
        let (status, refused) = api.post(&outsider_token, "/internal/tasks/create", body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(refused["error"], "insufficient-permissions");
    }

    let (status, bad) = api
        .post(
            &member_token,
            "/internal/tasks/create",
            json!({ "task_name": "Bad", "associated_id": project, "association_type": "user" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    assert_eq!(bad["error"], "invalid-association-type");

    let (status, missing_project) = api
        .post(
            &member_token,
            "/internal/tasks/create",
            json!({ "task_name": "Missing", "associated_id": Uuid::new_v4(), "association_type": "project" }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing_project}");
    assert_eq!(missing_project["error"], "project-not-found");

    for body in [
        json!({ "task_name": "In project", "associated_id": project, "association_type": "project" }),
        json!({ "task_name": "Subtask", "associated_id": parent, "association_type": "task" }),
    ] {
        let (status, created) = api.post(&member_token, "/internal/tasks/create", body).await;
        assert_eq!(status, StatusCode::OK, "{created}");
        assert!(created["task_id"].as_str().is_some());
    }
}

#[actix_web::test]
async fn task_write_routes_enforce_permissions_and_map_order_errors_to_400() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let section = api.app.section(project, "To do").await;
    let task = api.app.task("Work", api.app.user().await).await;
    api.app
        .associate(task, project, "project", Some(section), Some("a0"))
        .await;
    let status_id = Insert::new("status", &api.app.state)
        .set("status_name", "Done")
        .set("status_color", "#808080")
        .set("status_type", "task")
        .set("status_association_type", "project")
        .set("status_associated_id", project)
        .returning("status_id")
        .fetch_one::<(Uuid,)>()
        .await
        .unwrap()
        .0;

    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;

    let editor_role = api
        .app
        .role("Editor", Some("project"), None, &["tasks:update"])
        .await;
    let editor = api.app.member(project, editor_role).await;
    let editor_token = api.token(editor).await;

    let deleter_role = api
        .app
        .role("Deleter", Some("project"), None, &["tasks:delete"])
        .await;
    let deleter = api.app.member(project, deleter_role).await;
    let deleter_token = api.token(deleter).await;

    // Outsider gets 403 on every write route (never 500).
    let outsider_requests = [
        test::TestRequest::patch()
            .uri(&format!("/internal/tasks/{task}/set-order"))
            .set_json(json!({ "associated_id": project, "next_order_key": "a0" })),
        test::TestRequest::patch()
            .uri(&format!("/internal/tasks/{task}/set-due"))
            .set_json(json!({ "task_due_start": "2026-12-20T00:00:00Z", "task_due_end": null })),
        test::TestRequest::put()
            .uri(&format!("/internal/tasks/{task}/update"))
            .set_json(json!({ "task_name": "Hijacked" })),
        test::TestRequest::patch().uri(&format!(
            "/internal/tasks/{task}/set-status?status_id={status_id}&associated_id={project}"
        )),
        test::TestRequest::patch().uri(&format!("/internal/tasks/{task}/trash")),
        test::TestRequest::patch().uri(&format!("/internal/tasks/{task}/restore")),
    ];

    for request in outsider_requests {
        let (status, refused) = api.send(&outsider_token, request).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(refused["error"], "insufficient-permissions");
    }

    // Invalid order keys answer 400 on both task and section set-order routes.
    let (status, bad_task_order) = api
        .send(
            &editor_token,
            test::TestRequest::patch()
                .uri(&format!("/internal/tasks/{task}/set-order"))
                .set_json(json!({ "associated_id": project, "previous_order_key": "a00" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad_task_order}");
    assert_eq!(bad_task_order["error"], "invalid-order");

    let (status, bad_section_order) = api
        .send(
            &editor_token,
            test::TestRequest::patch()
                .uri(&format!("/internal/tasks/sections/{section}/set-order"))
                .set_json(json!({ "previous_order_key": "a00", "next_order_key": null })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad_section_order}");
    assert_eq!(bad_section_order["error"], "invalid-order");

    // Authorized callers succeed.
    let (status, body) = api
        .send(
            &editor_token,
            test::TestRequest::patch()
                .uri(&format!("/internal/tasks/{task}/set-due"))
                .set_json(json!({ "task_due_start": "2026-12-20T00:00:00Z", "task_due_end": null })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (status, body) = api
        .send(
            &editor_token,
            test::TestRequest::patch()
                .uri(&format!("/internal/tasks/{task}/set-order"))
                .set_json(json!({ "associated_id": project, "next_order_key": "a0" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (status, body) = api
        .send(
            &deleter_token,
            test::TestRequest::patch().uri(&format!("/internal/tasks/{task}/trash")),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (status, body) = api
        .send(
            &deleter_token,
            test::TestRequest::patch().uri(&format!("/internal/tasks/{task}/restore")),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}
