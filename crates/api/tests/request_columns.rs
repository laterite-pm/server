// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod common;

use actix_web::http::StatusCode;
use common::{encoded, Api};
use laterite_core::{
    database::query::{col, Insert, Update},
    entities::tasks::set_task_assignee,
};
use serde_json::{json, Value};
use uuid::Uuid;

const HASH: &str = "the-password-hash-of-the-admin";

/// What a request could send where a column is expected.
const NOT_A_COLUMN: [&str; 3] = [
    "password",
    "*",
    "task_name || (SELECT password FROM lt_users LIMIT 1) AS task_name",
];

struct World {
    api: Api,
    token: String,
    admin: Uuid,
    project: Uuid,
    task: Uuid,
}

/// An admin with a password, who is a collaborator of a project and the
/// assignee of the one task in it.
async fn world() -> World {
    let api = Api::new().await;
    let state = &api.app.state;
    let (admin, token) = api.admin().await;
    let project = api.app.project().await;

    Update::new("users", state)
        .set("password", HASH.to_string())
        .filter(col("user_id").eq(admin))
        .execute()
        .await
        .expect("a password on the admin");
    Insert::new("project_associations", state)
        .set("project_association_associated_id", admin)
        .set("project_association_project_id", project)
        .set("project_association_type", "user")
        .execute()
        .await
        .expect("a project collaborator row");

    let (task,) = Insert::new("tasks", state)
        .set("task_name", "Task".to_string())
        .set("task_creator_id", admin)
        .entity_column("task_id")
        .returning("task_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a task row");
    Insert::new("task_associations", state)
        .set("task_association_task_id", task)
        .set("task_association_type", "project")
        .set("task_association_associated_id", project)
        .set("task_association_order_key", "a0")
        .execute()
        .await
        .expect("a task association row");
    set_task_assignee(state, &task, &admin, &admin)
        .await
        .expect("an assignee");

    World {
        api,
        token,
        admin,
        project,
        task,
    }
}

/// The list requests of the client, with the columns and the order it asks for.
fn client_requests(world: &World) -> Vec<(&'static str, String)> {
    let World {
        admin,
        project,
        task,
        ..
    } = world;
    let project_columns = "project_id,project_name,project_description,project_color,project_icon";
    let user_columns = "first_name,last_name,user_id,user_status,user_last_login";
    let every_user_column = "user_id,email,first_name,last_name,user_status,user_created,\
                             user_last_login,email_verified,user_avatar_file_id";
    let comment_columns = "comment_id,comment_associated_id,comment_parent_id,comment_user_id,\
                           comment_body,comment_created,comment_edited,comment_trashed";
    let subtask_columns = "task_id,task_name,task_description,task_due_start,task_due_end,\
                           task_closed,task_creator_id,task_created";
    let tasks = "/internal/tasks?columns=task_id,task_name,task_due_start,task_due_end";
    let collaborators = format!("/internal/projects/{project}/collaborators");
    let collaborator_columns = "search=&columns=user_id,first_name,last_name,email";

    vec![
        (
            "pins",
            "/internal/pins?pin_type=project&columns=pin_id,pin_associated_id,pin_order_key"
                .to_string(),
        ),
        (
            "pages",
            format!(
                "/internal/pages?association_type=project&associated_id={project}\
                 &columns=page_id,page_title,page_icon,page_type,page_meta,page_order_key"
            ),
        ),
        (
            "upcoming tasks",
            format!("{tasks}&closed=false&order_by=task_due_start,task_id&order=asc"),
        ),
        (
            "completed tasks",
            format!("{tasks}&closed=true&order_by=task_closed,task_id&order=desc"),
        ),
        (
            "tasks of a project",
            format!(
                "{tasks}&associated_id={project}&association_type=project\
                 &order_by=task_due_start,task_id"
            ),
        ),
        (
            "task",
            format!(
                "/internal/tasks/{task}\
                 ?columns=task_id,task_description,task_name,task_due_start,task_due_end"
            ),
        ),
        (
            "subtasks",
            format!("/internal/tasks/{task}/subtasks?columns={subtask_columns}"),
        ),
        (
            "collaborators of a task",
            format!("/internal/tasks/{task}/collaborators?columns=first_name,last_name,user_id"),
        ),
        (
            "projects",
            format!(
                "/internal/projects/query?search=&columns={project_columns},project_visibility\
                 &order_by=project_name"
            ),
        ),
        (
            "project",
            format!(
                "/internal/projects/{project}/query?columns={project_columns},project_status,\
                 project_description_title,project_archived,project_trashed&include_pages=true"
            ),
        ),
        (
            "collaborators of a project",
            format!("{collaborators}?{collaborator_columns}&order_by=first_name&order=asc"),
        ),
        (
            "indirect collaborators of a project",
            format!("{collaborators}/indirect?{collaborator_columns}&order_by=email&order=desc"),
        ),
        (
            "users",
            format!(
                "/internal/users?search=&columns={user_columns}&include_invited=true\
                 &limit=20&offset=0&order_by=user_last_login&order=desc"
            ),
        ),
        (
            "users without the invited",
            format!("/internal/users?search=&columns={user_columns}&order_by=first_name"),
        ),
        (
            "users with every column",
            format!("/internal/users?columns={every_user_column}&order_by=email"),
        ),
        (
            "user",
            format!(
                "/internal/users/{admin}/query\
                 ?columns=email,first_name,last_name,user_status,user_created,user_last_login"
            ),
        ),
        (
            "user with every column",
            format!("/internal/users/{admin}/query?columns={every_user_column}"),
        ),
        (
            "user as others see them",
            format!(
                "/internal/users/{admin}/display?columns=email,first_name,last_name,user_created"
            ),
        ),
        (
            "comments",
            format!(
                "/internal/comments?associated_id={task}&association_type=task\
                 &columns={comment_columns}&order_by=comment_created,comment_id"
            ),
        ),
        (
            "activity",
            format!(
                "/internal/activity?entity=task&entity_id={task}\
                 &columns=log_id,log_meta,log_action,log_date,log_user_id\
                 &order_by=log_date,log_id&order=desc"
            ),
        ),
        (
            "statuses",
            format!(
                "/internal/statuses?status_type=task&association_type=project\
                 &associated_id={project}&search=\
                 &columns=status_id,status_name,status_icon,status_color,status_is_final"
            ),
        ),
        (
            "files",
            format!(
                "/internal/files?associated_id={task}&order_by=file_created&order=desc\
                 &limit=20&offset=0"
            ),
        ),
        (
            "directories",
            format!(
                "/internal/files/directories?associated_id={project}\
                 &order_by=directory_name&order=asc"
            ),
        ),
        (
            "notes",
            format!(
                "/internal/files/notes?associated_id={project}&association_type=project\
                 &order_by=file_created&order=desc"
            ),
        ),
    ]
}

/// The request with the value of one of its query parameters replaced, when
/// it has that parameter.
fn with(uri: &str, parameter: &str, value: &str) -> Option<String> {
    let start = uri.find(&format!("{parameter}="))? + parameter.len() + 1;
    let end = uri[start..].find('&').map_or(uri.len(), |at| start + at);

    Some(format!("{}{}{}", &uri[..start], encoded(value), &uri[end..]))
}

fn refused((status, body): &(StatusCode, Value)) -> bool {
    *status == StatusCode::BAD_REQUEST && body["error"] == "invalid-column"
}

#[actix_web::test]
async fn the_lists_the_client_asks_for_are_answered_without_a_password_in_them() {
    let world = world().await;
    let mut wrong = Vec::new();

    for (what, uri) in client_requests(&world) {
        let (status, body) = world.api.get(&world.token, &uri).await;

        if status != StatusCode::OK || body.to_string().contains(HASH) {
            wrong.push(format!("{what} answers {status}: {body}"));
        }
    }

    assert!(wrong.is_empty(), "{wrong:#?}");

    let assignee = format!("/internal/tasks/{}/assignee/query", world.task);
    let columns = json!({ "columns": ["user_id", "first_name", "last_name"] });
    let (status, body) = world.api.post(&world.token, &assignee, columns).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["user_id"], json!(world.admin));
}

#[actix_web::test]
async fn a_column_a_route_does_not_list_is_refused() {
    let world = world().await;
    let mut asked = 0;
    let mut accepted = Vec::new();

    for (what, uri) in client_requests(&world) {
        for not_a_column in NOT_A_COLUMN {
            for parameter in ["columns", "order_by"] {
                let Some(uri) = with(&uri, parameter, not_a_column) else {
                    continue;
                };
                let answer = world.api.get(&world.token, &uri).await;

                if !refused(&answer) {
                    accepted.push(format!("{what} takes '{not_a_column}' as {parameter}"));
                }
                asked += 1;
            }
        }
    }

    let assignee = format!("/internal/tasks/{}/assignee/query", world.task);
    for not_a_column in NOT_A_COLUMN {
        let columns = json!({ "columns": ["user_id", not_a_column] });
        let answer = world.api.post(&world.token, &assignee, columns).await;

        if !refused(&answer) {
            accepted.push(format!("assignee takes '{not_a_column}' as columns"));
        }
    }

    assert!(accepted.is_empty(), "{accepted:#?}");
    // 21 of the requests name columns and 14 an order, each sent three times.
    assert_eq!(asked, 105);
}

#[actix_web::test]
async fn a_column_next_to_allowed_ones_is_refused_as_well() {
    let world = world().await;
    let uri = format!(
        "/internal/tasks/{}/collaborators?columns=first_name,password,user_id",
        world.task
    );

    assert!(refused(&world.api.get(&world.token, &uri).await));
}
