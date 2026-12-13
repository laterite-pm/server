// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod common;

use actix_web::{http::StatusCode, test};
use common::Api;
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

    let (status, managers) = api.get(&owner_token, SHARE).await;
    assert_eq!(status, StatusCode::OK, "{managers}");
    assert_eq!(column_of(&managers, "user_id"), vec![manager.to_string()]);

    let (status, managed) = api.get(&manager_token, "/internal/planner/shared").await;
    assert_eq!(status, StatusCode::OK, "{managed}");
    assert_eq!(column_of(&managed, "user_id"), vec![owner.to_string()]);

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

    let (_, managers) = api.get(&owner_token, SHARE).await;
    assert_eq!(managers, json!([]));
    let (_, managed) = api.get(&manager_token, "/internal/planner/shared").await;
    assert_eq!(managed, json!([]));

    let (status, refused) = api
        .post(&manager_token, CREATE, event(&[owner], None))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
}

#[actix_web::test]
async fn events_refuse_a_task_or_user_the_caller_may_not_use() {
    let api = Api::new().await;
    let (admin, admin_token) = api.admin().await;

    let user = api.app.user().await;
    let user_token = api.token(user).await;
    let task = api.app.task_in(api.app.project().await).await;

    let mut other_association = event(&[user], None);
    other_association["association_type"] = json!("project");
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
    }

    api.post(&owner_token, SHARE, json!({ "user_id": manager }))
        .await;

    // One planner of the shared event is not both
    let (status, refused) = move_event(&api, &manager_token, &shared).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");

    let (status, moved) = move_event(&api, &admin_token, &shared).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{moved}");

    // An event on the shared planner alone is the manager's to change
    let (status, moved) = move_event(&api, &manager_token, &own).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{moved}");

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
