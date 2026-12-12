// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod common;

use actix_web::{http::StatusCode, test};
use common::Api;
use serde_json::{json, Value};
use uuid::Uuid;

fn comment_payload(task_id: Uuid, mention: Option<Uuid>) -> Value {
    let child = match mention {
        Some(user_id) => json!({
            "type": "mention",
            "userId": user_id.to_string(),
            "displayName": "User",
        }),
        None => json!({ "type": "text", "text": "Hello" }),
    };

    json!({
        "comment_association_type": "task",
        "comment_associated_id": task_id,
        "comment_body": {
            "root": {
                "type": "root",
                "children": [{
                    "type": "paragraph",
                    "children": [child],
                }],
            }
        }
    })
}

#[actix_web::test]
async fn creating_a_comment_enforces_auth_permissions_and_task_existence() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let task = api.app.task_in(project).await;
    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;

    let role = api
        .app
        .role(
            "Commenter",
            Some("project"),
            None,
            &["tasks:read", "tasks:comment"],
        )
        .await;
    let commenter = api.app.member(project, role).await;
    let commenter_token = api.token(commenter).await;

    let global_without_access = api.app.user().await;
    api.app
        .grant(global_without_access, "tasks:comment", None)
        .await;
    let global_without_access_token = api.token(global_without_access).await;

    let (status, _) = api
        .unsigned(
            test::TestRequest::post()
                .uri("/internal/comments/create")
                .set_json(comment_payload(task, None)),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    for token in [&outsider_token, &global_without_access_token] {
        let (status, refused) = api
            .post(
                token,
                "/internal/comments/create",
                comment_payload(task, None),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(refused["error"], "insufficient-permissions");
    }

    let (status, refused_mention) = api
        .post(
            &commenter_token,
            "/internal/comments/create",
            comment_payload(task, Some(outsider)),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused_mention}");
    assert_eq!(refused_mention["error"], "insufficient-permissions");

    let (status, missing) = api
        .post(
            &commenter_token,
            "/internal/comments/create",
            comment_payload(Uuid::new_v4(), None),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "task-not-found");

    let (status, created) = api
        .post(
            &commenter_token,
            "/internal/comments/create",
            comment_payload(task, None),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert!(created["comment_id"].as_str().is_some());
}

#[actix_web::test]
async fn subtask_collaborators_endpoint_inherits_parent_collaborators_without_leaking_upwards() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let parent = api.app.task_in(project).await;
    let subtask = api.app.task("Subtask", api.app.user().await).await;
    api.app.associate(subtask, parent, "task", None, None).await;

    let parent_collaborator = api.app.user().await;
    let subtask_collaborator = api.app.user().await;
    api.app
        .associate(parent, parent_collaborator, "user", None, None)
        .await;
    api.app
        .associate(subtask, subtask_collaborator, "user", None, None)
        .await;

    let parent_token = api.token(parent_collaborator).await;
    let subtask_token = api.token(subtask_collaborator).await;

    let (status, subtask_list) = api
        .get(
            &subtask_token,
            &format!("/internal/tasks/{subtask}/collaborators?columns=user_id"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{subtask_list}");
    let subtask_rows = subtask_list.as_array().unwrap();
    assert_eq!(subtask_rows.len(), 2);
    assert!(subtask_rows
        .iter()
        .any(|r| r["user_id"] == parent_collaborator.to_string() && r["inherited"] == true));
    assert!(subtask_rows
        .iter()
        .any(|r| r["user_id"] == subtask_collaborator.to_string() && r["inherited"] == false));

    let (status, parent_list) = api
        .get(
            &parent_token,
            &format!("/internal/tasks/{parent}/collaborators?columns=user_id"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{parent_list}");
    let parent_rows = parent_list.as_array().unwrap();
    assert_eq!(parent_rows.len(), 1);
    assert_eq!(parent_rows[0]["user_id"], parent_collaborator.to_string());
    assert_eq!(parent_rows[0]["inherited"], false);

    let (status, refused) = api
        .get(
            &subtask_token,
            &format!("/internal/tasks/{parent}/collaborators?columns=user_id"),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
}
