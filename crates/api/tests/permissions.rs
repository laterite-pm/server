// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Who gets through the API: a client without a token, a signed-in user
//! without what a route takes, and one who holds it. It covers the routes
//! that need no body, an empty one, or a form with nothing in it.

mod common;

use actix_web::{
    http::{Method, StatusCode},
    test,
};
use common::Api;
use laterite_core::database::query::{col, Insert, Update};
use serde_json::{json, Value};
use uuid::Uuid;

/// What a request sends. These routes need no more than these three.
#[derive(Clone)]
enum Body {
    None,
    Json(Value),
    /// A multipart form with a single field, which no route reads.
    EmptyForm,
}

/// A request to a route that takes a named permission.
struct Route {
    /// What the request asks for, to name it when it fails.
    what: &'static str,
    method: Method,
    uri: String,
    body: Body,
    /// Any one of these lets the request through.
    permissions: &'static [&'static str],
}

impl Route {
    fn new(
        what: &'static str,
        method: Method,
        uri: String,
        permissions: &'static [&'static str],
    ) -> Route {
        Route {
            what,
            method,
            uri,
            body: Body::None,
            permissions,
        }
    }

    fn request(&self) -> test::TestRequest {
        let request = test::TestRequest::default()
            .method(self.method.clone())
            .uri(&self.uri);

        match &self.body {
            Body::None => request,
            Body::Json(body) => request.set_json(body),
            Body::EmptyForm => request
                .insert_header((
                    "Content-Type",
                    "multipart/form-data; boundary=empty",
                ))
                .set_payload(
                    "--empty\r\nContent-Disposition: form-data; name=\"nothing\"\r\n\
                     \r\n\r\n--empty--\r\n",
                ),
        }
    }
}

/// The task or the project a request is about.
#[derive(Clone, Copy)]
enum Resource {
    Task(Uuid),
    Project(Uuid),
}

impl Resource {
    /// The permission that opens it, and the id to hold it on.
    fn read(self) -> (&'static str, Uuid) {
        match self {
            Resource::Task(task) => ("tasks:read", task),
            Resource::Project(project) => ("projects:read", project),
        }
    }
}

/// A request to a route that takes access to what it names instead of a
/// permission: the user may read it, or is a collaborator on it.
struct Access {
    what: &'static str,
    resource: Resource,
    uri: String,
}

impl Access {
    fn request(&self) -> test::TestRequest {
        test::TestRequest::get().uri(&self.uri)
    }
}

/// The routes that take a named permission, each on rows of its own.
async fn routes(api: &Api) -> Vec<Route> {
    let app = &api.app;
    let project = app.project().await;
    let user = app.user().await;
    let to_block = app.user().await;
    let invited = app.user().await;
    let blocked = user_with_status(api, "blocked").await;
    let pending = user_with_status(api, "pending").await;
    let editor = app.role("Editor", None, None, &["tasks:read"]).await;
    let status = status(api, project, "To do").await;
    let client = field(api, project, "text", "Client").await;
    let sizes = field(api, project, "select", "Size").await;
    let large = option(api, sizes, "Large").await;

    vec![
        Route::new(
            "the settings",
            Method::GET,
            "/internal/settings".to_string(),
            &["settings:read"],
        ),
        Route {
            body: Body::Json(json!({})),
            ..Route::new(
                "the settings updated",
                Method::PUT,
                "/internal/settings/update".to_string(),
                &["settings:update"],
            )
        },
        Route {
            body: Body::EmptyForm,
            ..Route::new(
                "the organisation updated",
                Method::PUT,
                "/internal/settings/organisation/update".to_string(),
                &["settings:update-organisation"],
            )
        },
        Route::new(
            "the roles",
            Method::GET,
            "/internal/roles".to_string(),
            &["roles:read"],
        ),
        Route::new(
            "the permissions of a role",
            Method::GET,
            format!("/internal/roles/permissions?role_id={editor}"),
            &["roles:read"],
        ),
        Route {
            body: Body::Json(json!({})),
            ..Route::new(
                "a role updated",
                Method::PUT,
                format!("/internal/roles/{editor}/update"),
                &["roles:update"],
            )
        },
        Route {
            body: Body::Json(json!({ "role_name": "Reviewer", "permissions": [] })),
            ..Route::new(
                "a role created",
                Method::POST,
                "/internal/roles/create".to_string(),
                &["roles:create"],
            )
        },
        Route::new(
            "the statuses of a project",
            Method::GET,
            format!(
                "/internal/statuses?status_type=task&association_type=project\
                 &associated_id={project}&search=&columns=status_id"
            ),
            &["fields:read"],
        ),
        Route::new(
            "a status deleted",
            Method::DELETE,
            format!("/internal/statuses/{status}"),
            &["fields:delete"],
        ),
        Route::new(
            "the users",
            Method::GET,
            "/internal/users?search=&columns=user_id,first_name,last_name,email&order_by=first_name"
                .to_string(),
            &["users:read"],
        ),
        Route::new(
            "a user",
            Method::GET,
            format!("/internal/users/{user}/query?columns=email,first_name,last_name"),
            &["users:read"],
        ),
        Route::new(
            "the risk of a user",
            Method::GET,
            format!("/internal/users/{user}/risk"),
            &["users:read-risk"],
        ),
        Route::new(
            "the permissions of a user",
            Method::GET,
            format!("/internal/users/{user}/permissions"),
            &["users:read-permissions"],
        ),
        Route::new(
            "the roles of a user",
            Method::GET,
            format!("/internal/users/{user}/roles"),
            &["roles:read"],
        ),
        Route {
            body: Body::Json(json!([])),
            ..Route::new(
                "the roles of a user set",
                Method::PUT,
                format!("/internal/users/{user}/roles"),
                &["users:grant-permissions"],
            )
        },
        Route::new(
            "a user blocked",
            Method::POST,
            format!("/internal/users/{to_block}/block"),
            &["users:block"],
        ),
        Route::new(
            "a user unblocked",
            Method::POST,
            format!("/internal/users/{blocked}/unblock"),
            &["users:block"],
        ),
        Route::new(
            "a user approved",
            Method::POST,
            format!("/internal/users/{pending}/approve"),
            &["users:create"],
        ),
        Route {
            body: Body::Json(json!([{ "permission": "tasks:read" }])),
            ..Route::new(
                "permissions granted to a user",
                Method::POST,
                format!("/internal/users/{user}/permissions/grant"),
                &["users:grant-permissions"],
            )
        },
        Route {
            body: Body::Json(json!([{ "permission": "tasks:read" }])),
            ..Route::new(
                "permissions revoked from a user",
                Method::POST,
                format!("/internal/users/{user}/permissions/revoke"),
                &["users:revoke-permissions"],
            )
        },
        Route {
            body: Body::Json(json!({
                "invite_association_type": "project",
                "invite_associated_id": project,
                "invite_user_ids": [invited],
                "invite_role_ids": [],
            })),
            ..Route::new(
                "invites sent",
                Method::POST,
                "/internal/invites/create".to_string(),
                &["projects:manage-collaborators"],
            )
        },
        Route::new(
            "the delete summary of a project",
            Method::GET,
            format!("/internal/projects/{project}/delete-summary"),
            &["projects:delete"],
        ),
        Route::new(
            "the collaborators of a project",
            Method::GET,
            format!(
                "/internal/projects/{project}/collaborators\
                 ?search=&columns=user_id,first_name,last_name,email&order_by=first_name&order=asc"
            ),
            &["projects:view-collaborators", "projects:manage-collaborators"],
        ),
        Route::new(
            "the indirect collaborators of a project",
            Method::GET,
            format!(
                "/internal/projects/{project}/collaborators/indirect\
                 ?search=&columns=user_id,first_name,last_name,email&order_by=email&order=desc"
            ),
            &["projects:view-collaborators", "projects:manage-collaborators"],
        ),
        Route::new(
            "the fields of a project",
            Method::GET,
            format!("/internal/projects/{project}/fields"),
            &["fields:read"],
        ),
        Route::new(
            "a field deleted",
            Method::DELETE,
            format!("/internal/projects/{project}/fields/{client}"),
            &["fields:delete"],
        ),
        Route::new(
            "an option of a field deleted",
            Method::DELETE,
            format!("/internal/projects/{project}/fields/{sizes}/options/{large}"),
            &["fields:update"],
        ),
        Route::new(
            "a project archived",
            Method::PATCH,
            format!("/internal/projects/{project}/archive"),
            &["projects:update"],
        ),
        Route::new(
            "a project unarchived",
            Method::PATCH,
            format!("/internal/projects/{project}/unarchive"),
            &["projects:update"],
        ),
        Route::new(
            "a project trashed",
            Method::PATCH,
            format!("/internal/projects/{project}/trash"),
            &["projects:delete"],
        ),
        Route::new(
            "a project restored",
            Method::PATCH,
            format!("/internal/projects/{project}/restore"),
            &["projects:delete"],
        ),
        Route::new(
            "the directories of a project",
            Method::GET,
            format!(
                "/internal/files/directories?associated_id={project}\
                 &order_by=directory_name&order=asc"
            ),
            &["files:read"],
        ),
    ]
}

/// The routes that take access to the task or the project they name.
async fn access(api: &Api) -> Vec<Access> {
    let project = api.app.project().await;
    let task = api.app.task_in(project).await;

    vec![
        Access {
            what: "a task",
            resource: Resource::Task(task),
            uri: format!("/internal/tasks/{task}?columns=task_id,task_name"),
        },
        Access {
            what: "the subtasks of a task",
            resource: Resource::Task(task),
            uri: format!("/internal/tasks/{task}/subtasks?columns=task_id,task_name"),
        },
        Access {
            what: "the collaborators of a task",
            resource: Resource::Task(task),
            uri: format!("/internal/tasks/{task}/collaborators?columns=user_id"),
        },
        Access {
            what: "the projects of a task",
            resource: Resource::Task(task),
            uri: format!("/internal/tasks/{task}/associations/projects"),
        },
        Access {
            what: "the comments of a task",
            resource: Resource::Task(task),
            uri: format!(
                "/internal/comments?associated_id={task}&association_type=task&columns=comment_id"
            ),
        },
        Access {
            what: "the activity of a task",
            resource: Resource::Task(task),
            uri: format!("/internal/activity?entity=task&entity_id={task}&columns=log_id"),
        },
        Access {
            what: "a project",
            resource: Resource::Project(project),
            uri: format!("/internal/projects/{project}/query?columns=project_id,project_name"),
        },
        Access {
            what: "the overview of a project",
            resource: Resource::Project(project),
            uri: format!("/internal/projects/{project}/overview"),
        },
        Access {
            what: "the activity of a project",
            resource: Resource::Project(project),
            uri: format!("/internal/activity?entity=project&entity_id={project}&columns=log_id"),
        },
    ]
}

/// A user whose account is `pending`, `blocked` or `active`.
async fn user_with_status(api: &Api, status: &str) -> Uuid {
    let user_id = api.app.user().await;

    Update::new("users", &api.app.state)
        .set("user_status", status.to_string())
        .filter(col("user_id").eq(user_id))
        .execute()
        .await
        .expect("the status of the user");

    user_id
}

async fn status(api: &Api, project: Uuid, name: &str) -> Uuid {
    Insert::new("status", &api.app.state)
        .set("status_name", name.to_string())
        .set("status_color", "#808080")
        .set("status_type", "task")
        .set("status_association_type", "project".to_string())
        .set("status_associated_id", project)
        .returning("status_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a status row")
        .0
}

async fn field(api: &Api, project: Uuid, kind: &'static str, name: &str) -> Uuid {
    Insert::new("fields", &api.app.state)
        .set("field_name", name.to_string())
        .set("field_type", kind)
        .set("field_association_type", "project")
        .set("field_associated_id", project)
        .returning("field_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a field row")
        .0
}

async fn option(api: &Api, field: Uuid, name: &str) -> Uuid {
    Insert::new("field_options", &api.app.state)
        .set("option_field_id", field)
        .set("option_name", name.to_string())
        .set("option_order_key", "a0")
        .returning("option_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("an option row")
        .0
}

/// A token for a new user who holds exactly `permissions`: each on the
/// resource it names, or everywhere where that is `None`.
async fn user_with(api: &Api, permissions: &[(&str, Option<Uuid>)]) -> String {
    let user_id = api.app.user().await;

    for (permission, resource) in permissions {
        api.app.grant(user_id, permission, *resource).await;
    }

    api.token(user_id).await
}

/// A token for a new user who holds nothing.
async fn outsider(api: &Api) -> String {
    api.token(api.app.user().await).await
}

#[actix_web::test]
async fn without_a_token_every_route_that_needs_no_body_answers_401() {
    let api = Api::new().await;
    let mut requests = Vec::new();

    for route in routes(&api).await {
        requests.push((route.what, route.request()));
    }
    for route in access(&api).await {
        requests.push((route.what, route.request()));
    }
    requests.extend([
        (
            "the organisation settings",
            test::TestRequest::get().uri("/internal/settings/organisation"),
        ),
        (
            "a planner event",
            test::TestRequest::delete().uri(&format!(
                "/internal/planner/events/{}",
                Uuid::new_v4()
            )),
        ),
        (
            "the planners the caller may manage",
            test::TestRequest::get().uri("/internal/planner/shared"),
        ),
    ]);

    for (what, request) in requests {
        let (status, refused) = api.unsigned(request).await;

        assert_eq!(status, StatusCode::UNAUTHORIZED, "{what}: {refused}");
        assert_eq!(refused["error"], "missing-authorization-header", "{what}");
    }
}

#[actix_web::test]
async fn a_route_that_takes_a_permission_answers_403_to_a_user_without_it() {
    let api = Api::new().await;

    for route in routes(&api).await {
        // Every refusal is a risk event, and refusals on enough different
        // resources block a user.
        let token = outsider(&api).await;
        let (status, refused) = api.send(&token, route.request()).await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{}: {refused}", route.what);
        assert_eq!(refused["error"], "insufficient-permissions", "{}", route.what);
    }
}

#[actix_web::test]
async fn one_of_the_permissions_a_route_takes_is_enough_to_be_answered() {
    let api = Api::new().await;

    for route in routes(&api).await {
        for permission in route.permissions {
            let token = user_with(&api, &[(*permission, None)]).await;
            let (status, answer) = api.send(&token, route.request()).await;

            assert!(
                status.is_success(),
                "{} as {permission}: {status} {answer}",
                route.what
            );
        }
    }
}

#[actix_web::test]
async fn a_route_that_takes_access_to_a_task_or_a_project_refuses_an_outsider() {
    let api = Api::new().await;

    for route in access(&api).await {
        let token = outsider(&api).await;
        let (status, refused) = api.send(&token, route.request()).await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{}: {refused}", route.what);
        assert_eq!(refused["error"], "insufficient-permissions", "{}", route.what);
    }
}

#[actix_web::test]
async fn a_route_that_takes_access_to_a_task_or_a_project_is_answered_for_who_may_read_it() {
    let api = Api::new().await;

    for route in access(&api).await {
        let (permission, resource) = route.resource.read();
        let token = user_with(&api, &[(permission, Some(resource))]).await;
        let (status, answer) = api.send(&token, route.request()).await;

        assert!(status.is_success(), "{}: {status} {answer}", route.what);
    }
}

#[actix_web::test]
async fn a_collaborator_on_a_task_or_a_project_gets_in_without_any_grant() {
    let api = Api::new().await;

    for route in access(&api).await {
        let collaborator = api.app.user().await;

        match route.resource {
            Resource::Task(task) => {
                api.app
                    .associate(task, collaborator, "user", None, None)
                    .await
            }
            Resource::Project(project) => api.app.collaborator(project, collaborator).await,
        }

        let token = api.token(collaborator).await;
        let (status, answer) = api.send(&token, route.request()).await;

        assert!(status.is_success(), "{}: {status} {answer}", route.what);
    }
}

#[actix_web::test]
async fn a_file_an_image_and_the_notification_stream_need_a_token_in_the_query() {
    let api = Api::new().await;
    let id = Uuid::new_v4();

    // A browser fetching a file can't send a header, so these take the token
    // in the query instead.
    for (what, uri) in [
        ("a file", format!("/internal/files/{id}/download")),
        ("an image", format!("/internal/files/variants/{id}")),
        (
            "the notification stream",
            "/internal/notifications/stream".to_string(),
        ),
    ] {
        let with_a_token = format!("{uri}?token=not.a.token");
        let (status, refused) = api
            .unsigned(test::TestRequest::get().uri(&with_a_token))
            .await;

        assert_eq!(status, StatusCode::UNAUTHORIZED, "{what}: {refused}");

        let (status, _) = api.unsigned(test::TestRequest::get().uri(&uri)).await;

        assert!(status.is_client_error(), "{what}: {status}");
    }
}

#[actix_web::test]
async fn the_organisation_settings_are_answered_to_any_signed_in_user() {
    let api = Api::new().await;
    let token = outsider(&api).await;

    let (status, settings) = api
        .send(
            &token,
            test::TestRequest::get().uri("/internal/settings/organisation"),
        )
        .await;

    assert_eq!(status, StatusCode::OK, "{settings}");
    assert!(settings.get("default_theme").is_some(), "{settings}");
}

#[actix_web::test]
async fn what_the_sign_in_page_needs_is_answered_without_a_token() {
    let api = Api::new().await;

    let (status, providers) = api
        .unsigned(test::TestRequest::get().uri("/internal/auth/providers"))
        .await;

    assert_eq!(status, StatusCode::OK, "{providers}");

    let (status, organisation) = api
        .unsigned(test::TestRequest::get().uri("/api/public/organisation"))
        .await;

    assert_eq!(status, StatusCode::OK, "{organisation}");
    assert!(organisation.get("name").is_some(), "{organisation}");
    assert!(organisation.get("auth_photos").is_some(), "{organisation}");

    // Only the settings page reads the default theme, so it stays behind the token.
    assert!(organisation.get("default_theme").is_none(), "{organisation}");
}
