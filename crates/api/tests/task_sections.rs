// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod common;

use actix_web::{http::StatusCode, test};
use common::Api;
use serde_json::json;
use uuid::Uuid;

#[actix_web::test]
async fn task_section_routes_enforce_list_permissions() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let section = api.app.section(project, "To do").await;

    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;
    let own_section = api.app.section(outsider, "Inbox").await;

    let other = api.app.user().await;
    let other_section = api.app.section(other, "Inbox").await;

    let reader_role = api
        .app
        .role("Reader", Some("project"), None, &["tasks:read"])
        .await;
    let reader = api.app.member(project, reader_role).await;
    let reader_token = api.token(reader).await;

    let editor_role = api
        .app
        .role("Editor", Some("project"), None, &["tasks:update"])
        .await;
    let editor = api.app.member(project, editor_role).await;
    let editor_token = api.token(editor).await;

    // Outsiders may not write any list's sections, and a project collaborator
    // without `tasks:update` may not write the project's. Both order keys
    // empty would otherwise answer 204 without the check running first.
    for token in [&outsider_token, &reader_token] {
        let forbidden = [
            test::TestRequest::post()
                .uri("/internal/tasks/sections/create")
                .set_json(json!({ "section_name": "New", "section_associated_id": project })),
            test::TestRequest::post()
                .uri("/internal/tasks/sections/create")
                .set_json(json!({ "section_name": "New", "section_associated_id": other })),
            test::TestRequest::put()
                .uri(&format!("/internal/tasks/sections/{section}/update"))
                .set_json(json!({ "section_name": "Hijacked" })),
            test::TestRequest::patch()
                .uri(&format!("/internal/tasks/sections/{section}/set-order"))
                .set_json(json!({ "previous_order_key": null, "next_order_key": null })),
            test::TestRequest::put()
                .uri(&format!("/internal/tasks/sections/{other_section}/update"))
                .set_json(json!({ "section_name": "Hijacked" })),
            test::TestRequest::patch()
                .uri(&format!("/internal/tasks/sections/{other_section}/set-order"))
                .set_json(json!({ "previous_order_key": null, "next_order_key": null })),
        ];

        for request in forbidden {
            let (status, body) = api.send(token, request).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
            assert_eq!(body["error"], "insufficient-permissions");
        }
    }

    // An editor manages the project's sections.
    let (status, created) = api
        .post(
            &editor_token,
            "/internal/tasks/sections/create",
            json!({ "section_name": "Done", "section_associated_id": project }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert!(created["section_id"].as_str().is_some());

    let (status, body) = api
        .send(
            &editor_token,
            test::TestRequest::put()
                .uri(&format!("/internal/tasks/sections/{section}/update"))
                .set_json(json!({ "section_name": "In progress" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (status, body) = api
        .send(
            &editor_token,
            test::TestRequest::patch()
                .uri(&format!("/internal/tasks/sections/{section}/set-order"))
                .set_json(json!({ "previous_order_key": "a0" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    // Every user manages the sections of their own list.
    let (status, created) = api
        .post(
            &outsider_token,
            "/internal/tasks/sections/create",
            json!({ "section_name": "Soon", "section_associated_id": outsider }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{created}");

    let (status, body) = api
        .send(
            &outsider_token,
            test::TestRequest::put()
                .uri(&format!("/internal/tasks/sections/{own_section}/update"))
                .set_json(json!({ "section_name": "Renamed" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (status, body) = api
        .send(
            &outsider_token,
            test::TestRequest::patch()
                .uri(&format!("/internal/tasks/sections/{own_section}/set-order"))
                .set_json(json!({ "next_order_key": "a1" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    // A section that does not exist answers 404, not 500.
    let missing = Uuid::new_v4();
    let not_found = [
        test::TestRequest::put()
            .uri(&format!("/internal/tasks/sections/{missing}/update"))
            .set_json(json!({ "section_name": "X" })),
        test::TestRequest::patch()
            .uri(&format!("/internal/tasks/sections/{missing}/set-order"))
            .set_json(json!({ "previous_order_key": "a0" })),
    ];

    for request in not_found {
        let (status, body) = api.send(&editor_token, request).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body["error"], "task-section-not-found");
    }
}
