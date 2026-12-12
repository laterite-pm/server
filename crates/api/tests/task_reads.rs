// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod common;

use actix_web::http::StatusCode;
use common::Api;
use laterite_core::database::query::Insert;
use uuid::Uuid;

fn task_ids(response: &serde_json::Value) -> Vec<String> {
    let mut ids: Vec<String> = response
        .as_array()
        .expect("a JSON array of tasks")
        .iter()
        .filter_map(|row| row["task_id"].as_str().map(str::to_string))
        .collect();
    ids.sort();
    ids
}

#[actix_web::test]
async fn listing_tasks_for_another_user_or_an_inaccessible_resource_is_refused() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let project_task = api.app.task_in(project).await;

    let owner = api.app.user().await;
    let owned_task = api.app.task("Owned", owner).await;
    api.app
        .associate(owned_task, owner, "assignee", None, None)
        .await;

    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;
    let owner_token = api.token(owner).await;

    let forbidden = [
        format!("/internal/tasks?associated_id={owner}&columns=task_id"),
        format!("/internal/tasks?associated_id={owner}&association_type=assignee&columns=task_id"),
        format!("/internal/tasks?associated_id={owner}&association_type=user&columns=task_id"),
        format!("/internal/tasks?associated_id={project}&association_type=project&columns=task_id"),
        format!("/internal/tasks?associated_id={project_task}&association_type=task&columns=task_id"),
    ];

    for uri in forbidden {
        let (status, refused) = api.get(&outsider_token, &uri).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {refused}");
        assert_eq!(refused["error"], "insufficient-permissions", "{uri}");
    }

    let (status, bad) = api
        .get(
            &outsider_token,
            "/internal/tasks?association_type=bogus&columns=task_id",
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    assert_eq!(bad["error"], "invalid-association-type");

    let (status, own_tasks) = api
        .get(
            &owner_token,
            "/internal/tasks?association_type=assignee&columns=task_id",
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{own_tasks}");
    assert_eq!(task_ids(&own_tasks), vec![owned_task.to_string()]);
}

#[actix_web::test]
async fn a_project_collaborator_without_tasks_read_only_sees_tasks_they_collaborate_on() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let visible_task = api.app.task_in(project).await;
    let hidden_task = api.app.task_in(project).await;

    let member = api.app.user().await;
    api.app.collaborator(project, member).await;
    api.app
        .associate(visible_task, member, "user", None, None)
        .await;
    let member_token = api.token(member).await;

    let reader_role = api
        .app
        .role(&Uuid::new_v4().to_string(), Some("project"), None, &["tasks:read"])
        .await;
    let reader = api.app.member(project, reader_role).await;
    let reader_token = api.token(reader).await;

    let uri = format!(
        "/internal/tasks?associated_id={project}&association_type=project&columns=task_id"
    );

    let (status, member_tasks) = api.get(&member_token, &uri).await;
    assert_eq!(status, StatusCode::OK, "{member_tasks}");
    assert_eq!(task_ids(&member_tasks), vec![visible_task.to_string()]);

    let (status, reader_tasks) = api.get(&reader_token, &uri).await;
    assert_eq!(status, StatusCode::OK, "{reader_tasks}");
    let mut expected = vec![visible_task.to_string(), hidden_task.to_string()];
    expected.sort();
    assert_eq!(task_ids(&reader_tasks), expected);
}

#[actix_web::test]
async fn grouped_task_list_routes_refuse_outsiders_and_allow_authorized_callers() {
    let api = Api::new().await;
    let project = api.app.project().await;
    let section = api.app.section(project, "Backlog").await;
    let field_id = Insert::new("fields", &api.app.state)
        .set("field_name", "Priority")
        .set("field_type", "select")
        .set("field_association_type", "project")
        .set("field_associated_id", project)
        .returning("field_id")
        .fetch_one::<(Uuid,)>()
        .await
        .unwrap()
        .0;

    let owner = api.app.user().await;
    let owner_section = api.app.section(owner, "Inbox").await;
    let owner_token = api.token(owner).await;

    let outsider = api.app.user().await;
    api.app.grant(outsider, "fields:read", None).await;
    let outsider_token = api.token(outsider).await;

    let member = api.app.user().await;
    api.app.collaborator(project, member).await;
    api.app.grant(member, "fields:read", Some(project)).await;
    let member_token = api.token(member).await;

    let project_routes = [
        format!("/internal/tasks/group/section/associated/project/{project}"),
        format!("/internal/tasks/group/section/associated/project/{project}/{section}"),
        format!("/internal/tasks/group/status/associated/project/{project}"),
        format!("/internal/tasks/group/status/associated/project/{project}/none"),
        format!("/internal/tasks/group/due/associated/project/{project}"),
        format!("/internal/tasks/group/due/associated/project/{project}/overdue"),
        format!("/internal/tasks/group/assignee/associated/project/{project}"),
        format!("/internal/tasks/group/assignee/associated/project/{project}/none"),
        format!("/internal/tasks/group/field/{field_id}/associated/project/{project}"),
        format!("/internal/tasks/group/field/{field_id}/associated/project/{project}/none"),
    ];

    for uri in &project_routes {
        let (status, refused) = api.get(&outsider_token, uri).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {refused}");
        assert_eq!(refused["error"], "insufficient-permissions", "{uri}");

        let (status, answer) = api.get(&member_token, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {answer}");
    }

    let assignee_routes = [
        format!("/internal/tasks/group/section/associated/assignee/{owner}"),
        format!("/internal/tasks/group/section/associated/assignee/{owner}/{owner_section}"),
        format!("/internal/tasks/group/status/associated/assignee/{owner}"),
        format!("/internal/tasks/group/status/associated/assignee/{owner}/none"),
        format!("/internal/tasks/group/due/associated/assignee/{owner}"),
        format!("/internal/tasks/group/due/associated/assignee/{owner}/overdue"),
        format!("/internal/tasks/group/assignee/associated/assignee/{owner}"),
        format!("/internal/tasks/group/assignee/associated/assignee/{owner}/{owner}"),
    ];

    for uri in &assignee_routes {
        let (status, refused) = api.get(&outsider_token, uri).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {refused}");
        assert_eq!(refused["error"], "insufficient-permissions", "{uri}");

        let (status, answer) = api.get(&owner_token, uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {answer}");
    }
}
