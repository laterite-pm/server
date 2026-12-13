// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod common;

use actix_web::{http::StatusCode, test};
use common::Api;
use laterite_core::{
    database::query::{col, Delete},
    entities::projects::delete_project,
};
use serde_json::{json, Value};
use uuid::Uuid;

const CREATE: &str = "/internal/planner/events/create";
const QUERY: &str = "/internal/planner/events/query";
const SHARE: &str = "/internal/planner/share";

/// An event on the planner of every user in `on`, linked to `task` when it
/// has one.
fn event(on: &[Uuid], task: Option<Uuid>) -> Value {
    json!({
        "event_name": "Focus",
        "event_start": "2026-06-01T09:00:00Z",
        "event_end": "2026-06-01T10:00:00Z",
        "associated_id": on,
        "association_type": "user",
        "resource_id": task,
        "resource_type": task.map(|_| "task"),
    })
}

/// Reads the planner that `association_type` and `associated_id` name, with
/// every column.
async fn planner_of_association(api: &Api, token: &str, body: Value) -> (StatusCode, Value) {
    let mut body = body;
    body["columns"] = json!(["event_id", "event_color"]);

    api.post(token, QUERY, body).await
}

/// An event on the planner of the project.
fn project_event(project: Uuid) -> Value {
    let mut event = event(&[project], None);
    event["association_type"] = json!("project");
    event
}

/// `column` of every row, sorted.
fn column_of(rows: &Value, column: &str) -> Vec<String> {
    let mut values: Vec<String> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row[column].as_str().unwrap().to_string())
        .collect();
    values.sort();
    values
}

fn created_event_ids(created: &[&Value]) -> Vec<String> {
    let mut ids: Vec<String> = created
        .iter()
        .map(|created| created["event_id"].as_str().unwrap().to_string())
        .collect();
    ids.sort();
    ids
}

async fn planner_of(api: &Api, token: &str) -> Value {
    let (status, events) = api
        .post(
            token,
            QUERY,
            json!({ "columns": ["event_id", "event_name"] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{events}");
    events
}

async fn project_planner(api: &Api, token: &str, project: Uuid) -> (StatusCode, Value) {
    api.post(
        token,
        QUERY,
        json!({ "columns": ["event_id"], "association_type": "project", "associated_id": project }),
    )
    .await
}

async fn delete_event(api: &Api, token: &str, created: &Value) -> (StatusCode, Value) {
    api.send(
        token,
        test::TestRequest::delete().uri(&format!(
            "/internal/planner/events/{}",
            created["event_id"].as_str().unwrap()
        )),
    )
    .await
}

async fn stop_sharing(api: &Api, token: &str, user_id: Uuid) -> (StatusCode, Value) {
    api.send(
        token,
        test::TestRequest::delete()
            .uri(SHARE)
            .set_json(json!({ "user_id": user_id })),
    )
    .await
}

/// Moves the event `created` an hour later, as the user of `token`.
async fn move_event(api: &Api, token: &str, created: &Value) -> (StatusCode, Value) {
    api.send(
        token,
        test::TestRequest::put()
            .uri(&format!(
                "/internal/planner/events/{}/update",
                created["event_id"].as_str().unwrap()
            ))
            .set_json(json!({
                "event_start": "2026-06-01T11:00:00Z",
                "event_end": "2026-06-01T12:00:00Z"
            })),
    )
    .await
}

#[actix_web::test]
async fn the_planner_query_shows_the_callers_events_and_hides_tasks_they_may_not_open() {
    let api = Api::new().await;
    let (_, admin_token) = api.admin().await;

    let project = api.app.project().await;
    let openable = api.app.task_in(project).await;
    let hidden = api.app.task_in(api.app.project().await).await;

    let owner = api.app.user().await;
    api.app.grant(owner, "tasks:read", Some(project)).await;
    let owner_token = api.token(owner).await;
    let other = api.app.user().await;

    let (status, own) = api.post(&admin_token, CREATE, event(&[owner], None)).await;
    assert_eq!(status, StatusCode::OK, "{own}");
    let (status, shown) = api
        .post(&admin_token, CREATE, event(&[owner], Some(openable)))
        .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    let (status, concealed) = api
        .post(&admin_token, CREATE, event(&[owner], Some(hidden)))
        .await;
    assert_eq!(status, StatusCode::OK, "{concealed}");
    let (status, theirs) = api.post(&admin_token, CREATE, event(&[other], None)).await;
    assert_eq!(status, StatusCode::OK, "{theirs}");

    let events = planner_of(&api, &owner_token).await;

    // The planner of someone else stays out of it
    assert_eq!(
        column_of(&events, "event_id"),
        created_event_ids(&[&own, &shown, &concealed])
    );

    let event_of = |created: &Value| {
        events
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["event_id"] == created["event_id"])
            .unwrap()
    };

    // A task the caller may open comes along, any other task does not
    assert_eq!(event_of(&shown)["task_id"], openable.to_string());
    assert_eq!(event_of(&shown)["task_name"], "Task");
    for hidden_field in ["task_id", "task_name"] {
        assert_eq!(event_of(&concealed)[hidden_field], Value::Null);
    }
}

#[actix_web::test]
async fn events_only_land_on_the_planner_of_the_caller_or_of_a_shared_one() {
    let api = Api::new().await;
    let (_, admin_token) = api.admin().await;

    let owner = api.app.user().await;
    let owner_token = api.token(owner).await;
    let manager = api.app.user().await;
    let manager_token = api.token(manager).await;
    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;

    // Anyone puts events on their own planner
    let (status, own) = api
        .post(&outsider_token, CREATE, event(&[outsider], None))
        .await;
    assert_eq!(status, StatusCode::OK, "{own}");

    let (status, refused) = api
        .post(&outsider_token, CREATE, event(&[owner], None))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    assert_eq!(refused["error"], "insufficient-permissions");

    // Sharing a planner is what lets someone else put events on it
    let (status, shared) = api
        .post(&owner_token, SHARE, json!({ "user_id": manager }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{shared}");

    let (status, managed) = api.get(&manager_token, "/internal/planner/shared").await;
    assert_eq!(status, StatusCode::OK, "{managed}");
    assert_eq!(column_of(&managed, "user_id"), vec![owner.to_string()]);

    // A shared planner can be read as well as changed
    let (status, theirs) = planner_of_association(
        &api,
        &manager_token,
        json!({ "association_type": "user", "associated_id": owner }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{theirs}");

    let (status, theirs) = api
        .post(&manager_token, CREATE, event(&[owner, manager], None))
        .await;
    assert_eq!(status, StatusCode::OK, "{theirs}");

    // Managing one planner is not managing the next
    let (status, refused) = api
        .post(&manager_token, CREATE, event(&[owner, outsider], None))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    // A grant held everywhere reaches every planner
    let (status, every) = api
        .post(
            &admin_token,
            CREATE,
            event(&[owner, manager, outsider], None),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{every}");

    // Only the owner stops a sharing. The manager's own request concerns
    // their planner, and leaves the owner's sharing alone.
    let (status, _) = stop_sharing(&api, &manager_token, manager).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, still) = api
        .post(&manager_token, CREATE, event(&[owner], None))
        .await;
    assert_eq!(status, StatusCode::OK, "{still}");

    let (status, stopped) = stop_sharing(&api, &owner_token, manager).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{stopped}");

    let (_, managed) = api.get(&manager_token, "/internal/planner/shared").await;
    assert_eq!(managed, json!([]));

    let (status, refused) = api
        .post(&manager_token, CREATE, event(&[owner], None))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, refused) = planner_of_association(
        &api,
        &manager_token,
        json!({ "association_type": "user", "associated_id": owner }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
}

#[actix_web::test]
async fn a_shared_planner_is_listed_for_every_permission_still_held_on_it() {
    let api = Api::new().await;
    let (_, admin_token) = api.admin().await;

    let owner = api.app.user().await;
    let owner_token = api.token(owner).await;
    let manager = api.app.user().await;
    let manager_token = api.token(manager).await;

    let (status, shared) = api
        .post(&owner_token, SHARE, json!({ "user_id": manager }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{shared}");

    let (status, existing) = api.post(&owner_token, CREATE, event(&[owner], None)).await;
    assert_eq!(status, StatusCode::OK, "{existing}");

    let (status, revoked) = api
        .post(
            &admin_token,
            &format!("/internal/users/{manager}/permissions/revoke?associated_id={owner}"),
            json!([{ "permission": "planner:create" }, { "permission": "planner:update" }]),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{revoked}");

    // Creating and changing are refused from now on, while reading and deleting still work
    let (status, refused) = api
        .post(&manager_token, CREATE, event(&[owner], None))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, refused) = move_event(&api, &manager_token, &existing).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, listed) = planner_of_association(
        &api,
        &manager_token,
        json!({ "association_type": "user", "associated_id": owner }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let (status, deleted) = delete_event(&api, &manager_token, &existing).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted}");

    // What is left of the sharing keeps the planner listed, for each
    // permission still held and not for the ones taken back.
    for (query, listed) in [
        ("", true),
        ("?permission=read", true),
        ("?permission=delete", true),
        ("?permission=create", false),
        ("?permission=update", false),
    ] {
        let (status, managed) = api
            .get(&manager_token, &format!("/internal/planner/shared{query}"))
            .await;
        assert_eq!(status, StatusCode::OK, "{managed}");
        assert_eq!(!managed.as_array().unwrap().is_empty(), listed, "{query}");
    }

    let (status, unknown) = api
        .get(&manager_token, "/internal/planner/shared?permission=manage")
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{unknown}");
    assert_eq!(unknown["error"], "unknown-permission");

    // Project grants stay out of the list, and more than ten permission rows
    // do not drop shared users.
    for _ in 0..3 {
        let project = api.app.project().await;
        for perm in [
            "planner:read",
            "planner:create",
            "planner:update",
            "planner:delete",
        ] {
            api.app.grant(manager, perm, Some(project)).await;
        }
    }
    let mut expected_owners = vec![owner.to_string()];
    for _ in 0..3 {
        let sharer = api.app.user().await;
        let sharer_token = api.token(sharer).await;
        let (status, ok) = api
            .post(&sharer_token, SHARE, json!({ "user_id": manager }))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{ok}");
        expected_owners.push(sharer.to_string());
    }
    expected_owners.sort();

    let (status, managed) = api.get(&manager_token, "/internal/planner/shared").await;
    assert_eq!(status, StatusCode::OK, "{managed}");
    assert_eq!(column_of(&managed, "user_id"), expected_owners);

    // Taking the sharing back removes what is left of it
    let (status, stopped) = stop_sharing(&api, &owner_token, manager).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{stopped}");

    let (_, managed) = api.get(&manager_token, "/internal/planner/shared").await;
    assert!(!column_of(&managed, "user_id").contains(&owner.to_string()));
    let (status, refused) = planner_of_association(
        &api,
        &manager_token,
        json!({ "association_type": "user", "associated_id": owner }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
}

#[actix_web::test]
async fn a_planner_page_is_added_only_by_who_may_read_the_planner() {
    let api = Api::new().await;

    let project = api.app.project().await;

    let builder_role = api
        .app
        .role(
            "Page builder",
            Some("project"),
            None,
            &["projects:create-pages", "projects:update-pages"],
        )
        .await;
    let builder = api.app.member(project, builder_role).await;
    let builder_token = api.token(builder).await;

    let new_page = |page_type: &str| {
        (
            "/internal/pages/create",
            json!({
                "association_type": "project",
                "associated_id": project,
                "page_title": "Planning",
                "page_type": page_type
            }),
        )
    };

    // Any other page is the builder's to add
    let (uri, body) = new_page("task-list");
    let (status, list) = api.post(&builder_token, uri, body).await;
    assert_eq!(status, StatusCode::OK, "{list}");

    // A planner page is not, and neither is turning a page into one
    let (uri, body) = new_page("planner");
    let (status, refused) = api.post(&builder_token, uri, body.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, refused) = api
        .send(
            &builder_token,
            test::TestRequest::put()
                .uri(&format!("/internal/pages/{}/update", list["page_id"].as_str().unwrap()))
                .set_json(json!({ "page_type": "planner" })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    // until the planner may be read
    api.app.grant(builder, "planner:read", Some(project)).await;
    let (status, planner) = api.post(&builder_token, uri, body).await;
    assert_eq!(status, StatusCode::OK, "{planner}");
    let (status, turned) = api
        .send(
            &builder_token,
            test::TestRequest::put()
                .uri(&format!("/internal/pages/{}/update", list["page_id"].as_str().unwrap()))
                .set_json(json!({ "page_type": "planner" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{turned}");
}

#[actix_web::test]
async fn events_refuse_a_task_or_user_the_caller_may_not_use() {
    let api = Api::new().await;
    let (admin, admin_token) = api.admin().await;

    let user = api.app.user().await;
    let user_token = api.token(user).await;
    let task = api.app.task_in(api.app.project().await).await;

    let mut other_association = event(&[user], None);
    other_association["association_type"] = json!("task");
    let mut other_resource = event(&[user], None);
    other_resource["resource_id"] = json!(task);
    other_resource["resource_type"] = json!("project");
    let mut half_link = event(&[user], None);
    half_link["resource_id"] = json!(task);

    for (body, error) in [
        (event(&[], None), "missing-associated-id"),
        (other_association, "invalid-association-type"),
        (other_resource, "invalid-resource-type"),
        (half_link, "incomplete-resource-link"),
    ] {
        let (status, refused) = api.post(&user_token, CREATE, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert_eq!(refused["error"], error);
    }

    // A task is linked only by someone who may open it. One that is not there
    // answers the same as one that may not be opened.
    for task in [task, Uuid::new_v4()] {
        let (status, refused) = api
            .post(&user_token, CREATE, event(&[user], Some(task)))
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(refused["error"], "insufficient-permissions");
    }
    let (status, missing) = api
        .post(&admin_token, CREATE, event(&[admin], Some(Uuid::new_v4())))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "task-not-found");

    // Likewise for a user: only someone who may manage them learns whether
    // they exist.
    let (status, refused) = api
        .post(&user_token, CREATE, event(&[Uuid::new_v4()], None))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, missing) = api
        .post(&admin_token, CREATE, event(&[Uuid::new_v4()], None))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "user-not-found");

    let (status, missing) = api
        .post(&user_token, SHARE, json!({ "user_id": Uuid::new_v4() }))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "user-not-found");

    let (status, own) = api
        .post(&user_token, SHARE, json!({ "user_id": user }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{own}");

    // Naming your own id as a project planner does not bypass project checks
    let (status, refused) = api.post(&user_token, CREATE, project_event(user)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, missing) = api.post(&admin_token, CREATE, project_event(admin)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "project-not-found");
    let (status, refused) = planner_of_association(
        &api,
        &user_token,
        json!({ "association_type": "project", "associated_id": user }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    // Every planner endpoint refuses an unsigned request
    for request in [
        test::TestRequest::post()
            .uri(QUERY)
            .set_json(json!({ "columns": ["event_id"] })),
        test::TestRequest::post()
            .uri(CREATE)
            .set_json(event(&[user], None)),
        test::TestRequest::put()
            .uri(&format!("/internal/planner/events/{}/update", Uuid::new_v4()))
            .set_json(json!({ "event_name": "Nope" })),
        test::TestRequest::post()
            .uri(SHARE)
            .set_json(json!({ "user_id": admin })),
        test::TestRequest::delete()
            .uri(SHARE)
            .set_json(json!({ "user_id": admin })),
        test::TestRequest::post()
            .uri(&format!("/internal/tasks/{task}/events/schedule"))
            .set_json(json!({ "user": [user], "event_name": "Nope", "events": [] })),
    ] {
        let (status, refused) = api.unsigned(request).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{refused}");
    }
}

// TODO: This is behaviour we might want to change.
#[actix_web::test]
async fn only_who_manages_every_planner_of_an_event_may_change_it() {
    let api = Api::new().await;
    let (_, admin_token) = api.admin().await;

    let owner = api.app.user().await;
    let owner_token = api.token(owner).await;
    let manager = api.app.user().await;
    let manager_token = api.token(manager).await;
    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;
    let colleague = api.app.user().await;

    let (status, own) = api.post(&owner_token, CREATE, event(&[owner], None)).await;
    assert_eq!(status, StatusCode::OK, "{own}");
    let (status, shared) = api
        .post(&admin_token, CREATE, event(&[owner, colleague], None))
        .await;
    assert_eq!(status, StatusCode::OK, "{shared}");

    let (status, refused) = move_event(&api, &outsider_token, &own).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    assert_eq!(refused["error"], "insufficient-permissions");

    let (status, moved) = move_event(&api, &owner_token, &own).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{moved}");

    // An event on two planners takes someone who manages both
    for token in [&owner_token, &outsider_token] {
        let (status, refused) = move_event(&api, token, &shared).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        let (status, refused) = delete_event(&api, token, &shared).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    }

    api.post(&owner_token, SHARE, json!({ "user_id": manager }))
        .await;

    // One planner of the shared event is not both
    let (status, refused) = move_event(&api, &manager_token, &shared).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, refused) = delete_event(&api, &manager_token, &shared).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    // Every planner an event sits on is checked, also past ten
    let mut many = vec![manager];
    for _ in 0..9 {
        let sharer = api.app.user().await;
        let sharer_token = api.token(sharer).await;
        api.post(&sharer_token, SHARE, json!({ "user_id": manager }))
            .await;
        many.push(sharer);
    }
    many.push(colleague);
    let (status, crowded) = api.post(&admin_token, CREATE, event(&many, None)).await;
    assert_eq!(status, StatusCode::OK, "{crowded}");
    let (status, refused) = move_event(&api, &manager_token, &crowded).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, refused) = delete_event(&api, &manager_token, &crowded).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    let (status, moved) = move_event(&api, &admin_token, &shared).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{moved}");
    let (status, deleted) = delete_event(&api, &admin_token, &shared).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted}");

    // An event on the shared planner alone is the manager's to change and delete
    let (status, moved) = move_event(&api, &manager_token, &own).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{moved}");
    let (status, deleted) = delete_event(&api, &manager_token, &own).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted}");

    let (status, own_again) = api.post(&owner_token, CREATE, event(&[owner], None)).await;
    assert_eq!(status, StatusCode::OK, "{own_again}");
    let (status, deleted) = delete_event(&api, &owner_token, &own_again).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted}");

    let (status, missing) =
        move_event(&api, &owner_token, &json!({ "event_id": Uuid::new_v4() })).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "event-not-found");
}

#[actix_web::test]
async fn scheduling_a_task_takes_an_openable_task_and_every_planner_involved() {
    let api = Api::new().await;
    let (admin, admin_token) = api.admin().await;

    let project = api.app.project().await;
    let task = api.app.task_in(project).await;

    let reader_role = api
        .app
        .role("Reader", Some("project"), None, &["tasks:read"])
        .await;
    let member = api.app.member(project, reader_role).await;
    let member_token = api.token(member).await;

    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;
    let colleague = api.app.user().await;
    let colleague_token = api.token(colleague).await;

    let schedule = |task: Uuid, on: &[Uuid]| {
        (
            format!("/internal/tasks/{task}/events/schedule"),
            json!({
                "user": on,
                "event_name": "Work",
                "events": [
                    { "start_time": "2026-06-02T09:00:00Z", "end_time": "2026-06-02T10:00:00Z" },
                    { "start_time": "2026-06-02T11:00:00Z", "end_time": "2026-06-02T12:00:00Z" }
                ]
            }),
        )
    };

    // The task has to be one the caller may open
    let (uri, body) = schedule(task, &[outsider]);
    let (status, refused) = api.post(&outsider_token, &uri, body).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    // Scheduling yourself takes no more than that
    let (uri, body) = schedule(task, &[member]);
    let (status, scheduled) = api.post(&member_token, &uri, body.clone()).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{scheduled}");

    // Anyone else has to have shared their planner
    let (_, body) = schedule(task, &[member, colleague]);
    let (status, refused) = api.post(&member_token, &uri, body.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    api.post(&colleague_token, SHARE, json!({ "user_id": member }))
        .await;
    let (status, scheduled) = api.post(&member_token, &uri, body).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{scheduled}");

    // Both find the slots on their planner: the member the two scheduled for
    // themselves and the two shared ones. The task comes along only for
    // whoever may open it.
    let cases = [
        (&member_token, json!("Task"), 4),
        (&colleague_token, Value::Null, 2),
    ];
    for (token, task_name, count) in cases {
        let events = planner_of(&api, token).await;
        assert_eq!(events.as_array().unwrap().len(), count);
        assert!(events
            .as_array()
            .unwrap()
            .iter()
            .all(|event| event["task_name"] == task_name));
    }

    let (_, body) = schedule(task, &[Uuid::new_v4()]);
    let (status, refused) = api.post(&member_token, &uri, body.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, missing) = api.post(&admin_token, &uri, body).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "user-not-found");

    let (uri, body) = schedule(task, &[]);
    let (status, none) = api.post(&member_token, &uri, body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{none}");
    assert_eq!(none["error"], "missing-associated-id");

    // A failing slot rolls back the whole batch so earlier slots are not left
    // behind.
    let (status, _) = api
        .post(
            &member_token,
            &uri,
            json!({
                "user": [member],
                "event_name": "Work",
                "events": [
                    { "start_time": "2026-06-03T09:00:00Z", "end_time": "2026-06-03T10:00:00Z" },
                    { "start_time": "2026-06-03T12:00:00Z", "end_time": "2026-06-03T11:00:00Z" }
                ]
            }),
        )
        .await;
    assert!(!status.is_success());
    assert_eq!(
        planner_of(&api, &member_token)
            .await
            .as_array()
            .unwrap()
            .len(),
        4
    );

    let (uri, body) = schedule(Uuid::new_v4(), &[admin]);
    let (status, missing) = api.post(&admin_token, &uri, body).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "task-not-found");
}

#[actix_web::test]
async fn each_planner_permission_of_a_project_lets_its_own_action_and_no_other() {
    let api = Api::new().await;
    let (_, admin_token) = api.admin().await;

    let project = api.app.project().await;
    let other_project = api.app.project().await;

    let organizer_role = api
        .app
        .role(
            "Organizer",
            Some("project"),
            None,
            &["planner:read", "planner:create", "planner:update", "planner:delete"],
        )
        .await;
    let organizer = api.app.member(project, organizer_role).await;
    let organizer_token = api.token(organizer).await;
    let reader_role = api
        .app
        .role("Reader", Some("project"), None, &["planner:read"])
        .await;
    let reader = api.app.member(project, reader_role).await;
    let reader_token = api.token(reader).await;
    let mover_role = api
        .app
        .role("Mover", Some("project"), None, &["planner:update"])
        .await;
    let mover = api.app.member(project, mover_role).await;
    let mover_token = api.token(mover).await;
    let collaborator = api.app.user().await;
    api.app.collaborator(project, collaborator).await;
    let collaborator_token = api.token(collaborator).await;
    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;

    // Reading the planner takes the permission for it. Being a collaborator
    // is not enough, and neither is another planner permission.
    for token in [&collaborator_token, &outsider_token, &mover_token] {
        let (status, refused) = project_planner(&api, token, project).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    }

    // Creating an event likewise
    for token in [&collaborator_token, &outsider_token, &reader_token, &mover_token] {
        let (status, refused) = api.post(token, CREATE, project_event(project)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(refused["error"], "insufficient-permissions");
    }

    // The permissions of one project are not those of the next
    let (status, refused) = project_planner(&api, &organizer_token, other_project).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, refused) = api
        .post(&organizer_token, CREATE, project_event(other_project))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    let (status, created) = api
        .post(&organizer_token, CREATE, project_event(project))
        .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let (status, elsewhere) = api
        .post(&admin_token, CREATE, project_event(other_project))
        .await;
    assert_eq!(status, StatusCode::OK, "{elsewhere}");

    // Whoever may read the planner finds this project's events on it, and only those
    for token in [&organizer_token, &reader_token] {
        let (status, events) = project_planner(&api, token, project).await;
        assert_eq!(status, StatusCode::OK, "{events}");
        assert_eq!(
            column_of(&events, "event_id"),
            created_event_ids(&[&created])
        );
    }

    // The event stays off the planner of whoever made it
    assert_eq!(planner_of(&api, &organizer_token).await, json!([]));

    // Changing an event and deleting it each take their own permission
    for token in [&collaborator_token, &outsider_token, &reader_token] {
        let (status, refused) = move_event(&api, token, &created).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        let (status, refused) = delete_event(&api, token, &created).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(refused["error"], "insufficient-permissions");
    }

    let (status, refused) = delete_event(&api, &mover_token, &created).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    let (status, moved) = move_event(&api, &mover_token, &created).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{moved}");
    let (status, deleted) = delete_event(&api, &organizer_token, &created).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted}");

    let (_, events) = project_planner(&api, &reader_token, project).await;
    assert_eq!(events, json!([]));
    let (status, missing) = delete_event(&api, &organizer_token, &created).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "event-not-found");

    // The planner of a user takes its own permission, and a planner is always
    // named by both its association type and its id.
    let (status, refused) = planner_of_association(
        &api,
        &organizer_token,
        json!({ "association_type": "user", "associated_id": collaborator }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    for (body, error) in [
        (
            json!({ "association_type": "task", "associated_id": project }),
            "invalid-association-type",
        ),
        (
            json!({ "association_type": "project" }),
            "missing-associated-id",
        ),
        (
            json!({ "associated_id": project }),
            "invalid-association-type",
        ),
    ] {
        let (status, refused) = planner_of_association(&api, &organizer_token, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert_eq!(refused["error"], error);
    }

    // Only someone who may create on every planner learns whether a project exists
    let (status, refused) = api
        .post(&organizer_token, CREATE, project_event(Uuid::new_v4()))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    let (status, missing) = api
        .post(&admin_token, CREATE, project_event(Uuid::new_v4()))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "project-not-found");

    // Leaving the project revokes its planner role
    Delete::new("project_associations", &api.app.state)
        .filter(col("project_association_project_id").eq(project))
        .filter(col("project_association_associated_id").eq(reader))
        .filter(col("project_association_type").eq("user"))
        .execute()
        .await
        .expect("collaborator removed");
    let (status, refused) = project_planner(&api, &reader_token, project).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
}

#[actix_web::test]
async fn deleting_a_project_takes_the_events_on_its_planner_along() {
    let api = Api::new().await;
    let (_, admin_token) = api.admin().await;

    let project = api.app.project().await;
    let kept_project = api.app.project().await;
    let task = api.app.task_in(project).await;

    // More than ten events on the project's planner, plus one also linked to a
    // task of the project (must count once, not twice).
    let mut gone_events = Vec::new();
    for _ in 0..12 {
        let (status, gone) = api.post(&admin_token, CREATE, project_event(project)).await;
        assert_eq!(status, StatusCode::OK, "{gone}");
        gone_events.push(gone);
    }
    let mut linked = event(&[project], Some(task));
    linked["association_type"] = json!("project");
    let (status, linked_event) = api.post(&admin_token, CREATE, linked).await;
    assert_eq!(status, StatusCode::OK, "{linked_event}");
    gone_events.push(linked_event);

    let (status, kept) = api
        .post(&admin_token, CREATE, project_event(kept_project))
        .await;
    assert_eq!(status, StatusCode::OK, "{kept}");

    let (status, preview) = api
        .get(
            &admin_token,
            &format!("/internal/projects/{project}/delete-summary"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["planner_events"], 13);

    let summary = delete_project(&api.app.state, project)
        .await
        .expect("the project to be deleted");
    assert_eq!(summary.events, 13);

    // Every event itself is gone, not only its place on the planner
    for gone in &gone_events {
        let (status, missing) = delete_event(&api, &admin_token, gone).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    }

    let (_, events) = project_planner(&api, &admin_token, kept_project).await;
    assert_eq!(column_of(&events, "event_id"), created_event_ids(&[&kept]));
}

#[actix_web::test]
async fn the_planner_query_filters_by_window_and_refuses_unknown_columns() {
    let api = Api::new().await;

    let owner = api.app.user().await;
    let owner_token = api.token(owner).await;
    let other = api.app.user().await;
    let other_token = api.token(other).await;

    let slot = |start: &str, end: &str, color: Option<&str>| {
        json!({
            "event_name": "Slot",
            "event_start": start,
            "event_end": end,
            "event_color": color,
            "associated_id": [owner],
            "association_type": "user",
        })
    };

    let (_, before) = api
        .post(
            &owner_token,
            CREATE,
            slot("2026-06-01T07:00:00Z", "2026-06-01T08:59:00Z", None),
        )
        .await;
    let (_, touching_start) = api
        .post(
            &owner_token,
            CREATE,
            slot("2026-06-01T08:00:00Z", "2026-06-01T09:00:00Z", None),
        )
        .await;
    let (_, spanning) = api
        .post(
            &owner_token,
            CREATE,
            slot("2026-06-01T08:00:00Z", "2026-06-01T13:00:00Z", Some("#ff0000")),
        )
        .await;
    let (_, inside) = api
        .post(
            &owner_token,
            CREATE,
            slot("2026-06-01T10:00:00Z", "2026-06-01T11:00:00Z", None),
        )
        .await;
    let (_, touching_end) = api
        .post(
            &owner_token,
            CREATE,
            slot("2026-06-01T12:00:00Z", "2026-06-01T13:00:00Z", None),
        )
        .await;
    let (_, after) = api
        .post(
            &owner_token,
            CREATE,
            slot("2026-06-01T12:01:00Z", "2026-06-01T13:00:00Z", None),
        )
        .await;
    let (status, _) = api
        .post(&other_token, CREATE, event(&[other], None))
        .await;
    assert_eq!(status, StatusCode::OK);
    let _ = (before, after);

    // Both ends of the window are inclusive, and extra joins/filters in the
    // body do nothing.
    let (status, window) = api
        .post(
            &owner_token,
            QUERY,
            json!({
                "columns": ["event_id", "event_color"],
                "from": "2026-06-01T09:00:00Z",
                "to": "2026-06-01T12:00:00Z",
                "limit": 20,
                "joins": [{ "table": "users" }],
                "filters": [{ "column": "event_id", "value": "x" }],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{window}");
    assert_eq!(
        column_of(&window, "event_id"),
        created_event_ids(&[&touching_start, &spanning, &inside, &touching_end])
    );

    let color_of = |rows: &Value, created: &Value| {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|row| row["event_id"] == created["event_id"])
            .unwrap()["event_color"]
            .clone()
    };
    assert_eq!(color_of(&window, &spanning), json!("#ff0000"));
    assert_eq!(color_of(&window, &inside), Value::Null);

    // Updating and clearing event_color, and ignoring immutable resource fields
    let update_uri = format!(
        "/internal/planner/events/{}/update",
        spanning["event_id"].as_str().unwrap()
    );
    let (status, _) = api
        .send(
            &owner_token,
            test::TestRequest::put()
                .uri(&update_uri)
                .set_json(json!({ "event_color": "#00ff00" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, rows) = planner_of_association(&api, &owner_token, json!({})).await;
    assert_eq!(color_of(&rows, &spanning), json!("#00ff00"));

    let (status, _) = api
        .send(
            &owner_token,
            test::TestRequest::put()
                .uri(&update_uri)
                .set_json(json!({ "event_color": "" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, rows) = planner_of_association(&api, &owner_token, json!({})).await;
    assert_eq!(color_of(&rows, &spanning), Value::Null);

    let (status, empty) = api
        .send(
            &owner_token,
            test::TestRequest::put()
                .uri(&update_uri)
                .set_json(json!({ "event_resource_type": "project" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{empty}");
    assert_eq!(empty["error"], "empty-body");

    for bad_column in [
        "password",
        "*",
        "event_name || (SELECT password FROM lt_users LIMIT 1)",
    ] {
        let (status, refused) = api
            .post(
                &owner_token,
                QUERY,
                json!({ "columns": ["event_id", bad_column] }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert_eq!(refused["error"], "invalid-column");
    }
}
