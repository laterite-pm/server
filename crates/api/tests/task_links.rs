// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod common;

use actix_web::http::StatusCode;
use common::Api;
use laterite_core::database::query::{col, Insert, Select};
use serde_json::{json, Value};
use uuid::Uuid;

async fn task_in(api: &Api, project: Uuid) -> Uuid {
    let state = &api.app.state;
    let (task,) = Insert::new("tasks", state)
        .set("task_name", "Task".to_string())
        .set("task_creator_id", api.app.user().await)
        .entity_column("task_id")
        .returning("task_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a task row");

    Insert::new("task_associations", state)
        .set("task_association_task_id", task)
        .set("task_association_type", "project")
        .set("task_association_associated_id", project)
        .execute()
        .await
        .expect("a task association row");

    task
}

/// The three requests that link `task` to `user_id` or, for an association, to
/// `linked_to` as `kind`.
fn links(
    task: Uuid,
    user_id: Uuid,
    linked_to: Uuid,
    kind: &str,
) -> [(&'static str, String, Value); 3] {
    [
        (
            "association",
            format!("/internal/tasks/{task}/associations/create"),
            json!({ "task_association_type": kind, "task_association_associated_id": linked_to }),
        ),
        (
            "collaborators",
            format!("/internal/tasks/{task}/collaborators/create"),
            json!({ "user_ids": [user_id] }),
        ),
        (
            "assignee",
            format!("/internal/tasks/{task}/assignee/set"),
            json!({ "user_id": user_id }),
        ),
    ]
}

async fn link_count(api: &Api, task: Uuid) -> usize {
    Select::new("task_associations", &api.app.state)
        .column("task_association_id")
        .filter(col("task_association_task_id").eq(task))
        .fetch_all::<(i32,)>()
        .await
        .unwrap()
        .len()
}

#[actix_web::test]
async fn the_routes_that_link_a_task_refuse_a_user_who_may_not_update_it() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let task = task_in(&api, project).await;
    let outsider = api.app.user().await;
    let token = api.token(outsider).await;

    for kind in ["user", "project"] {
        for (what, uri, body) in links(task, outsider, outsider, kind) {
            let (status, refused) = api.post(&token, &uri, body).await;

            assert_eq!(status, StatusCode::FORBIDDEN, "{what}: {refused}");
            assert_eq!(refused["error"], "insufficient-permissions", "{what}");
        }
    }

    assert_eq!(link_count(&api, task).await, 1);

    let (status, _) = api
        .get(&token, &format!("/internal/tasks/{task}?columns=task_id"))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[actix_web::test]
async fn the_routes_that_link_a_task_work_for_a_user_who_may_update_it() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let other_project = api.app.project().await;
    let task = task_in(&api, project).await;
    let (admin, token) = api.admin().await;
    let colleague = api.app.user().await;

    for (what, uri, body) in links(task, colleague, other_project, "project") {
        let (status, answer) = api.post(&token, &uri, body).await;

        assert_eq!(status, StatusCode::NO_CONTENT, "{what}: {answer}");
    }

    // The project, the other project, the colleague as assignee and as collaborator.
    assert_eq!(link_count(&api, task).await, 4);

    let [(_, association, as_user), ..] = links(task, colleague, admin, "user");
    let (status, refused) = api.post(&token, &association, as_user).await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(refused["error"], "invalid-association-type");

    for (what, uri, body) in links(Uuid::new_v4(), colleague, other_project, "project") {
        let (status, missing) = api.post(&token, &uri, body).await;

        assert_eq!(status, StatusCode::NOT_FOUND, "{what}: {missing}");
        assert_eq!(missing["error"], "task-not-found", "{what}");
    }
}
