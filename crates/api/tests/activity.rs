// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod common;

use actix_web::{http::StatusCode, test};
use common::Api;
use laterite_core::database::query::{col, Delete, Insert};
use serde_json::{json, Value};
use uuid::Uuid;

async fn log_of(api: &Api, token: &str, entity: &str, entity_id: Uuid) -> (StatusCode, Value) {
    api.get(
        token,
        &format!("/internal/activity?entity={entity}&entity_id={entity_id}&columns=log_id"),
    )
    .await
}

fn refused((status, body): &(StatusCode, Value)) -> bool {
    *status == StatusCode::FORBIDDEN && body["error"] == "insufficient-permissions"
}

#[actix_web::test]
async fn the_activity_of_each_entity_is_read_only_by_who_may_reach_that_entity() {
    let api = Api::new().await;
    let (_, admin_token) = api.admin().await;

    let project = api.app.project().await;
    let task = api.app.task_in(project).await;
    let section = api.app.section(project, "To do").await;

    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;

    let reader_role = api
        .app
        .role("Reader", Some("project"), None, &["tasks:read"])
        .await;
    let reader = api.app.member(project, reader_role).await;
    let reader_token = api.token(reader).await;

    // A task, a project and a project section are read by whoever may open them
    for (entity, entity_id) in [
        ("task", task),
        ("project", project),
        ("task-section", section),
    ] {
        let answer = log_of(&api, &outsider_token, entity, entity_id).await;
        assert!(refused(&answer), "{entity} by an outsider: {}", answer.1);

        let (status, _) = log_of(&api, &reader_token, entity, entity_id).await;
        assert_eq!(status, StatusCode::OK, "{entity}");
    }

    // A comment is reached through the task it is on
    let (status, comment) = api
        .post(
            &admin_token,
            "/internal/comments/create",
            json!({
                "comment_association_type": "task",
                "comment_associated_id": task,
                "comment_body": {
                    "root": {
                        "type": "root",
                        "children": [{ "type": "paragraph", "children": [{ "type": "text", "text": "Hi" }] }]
                    }
                }
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{comment}");
    let comment_id = comment["comment_id"].as_str().unwrap().parse().unwrap();

    let answer = log_of(&api, &outsider_token, "comment", comment_id).await;
    assert!(refused(&answer), "comment by an outsider: {}", answer.1);
    let (status, entries) = log_of(&api, &reader_token, "comment", comment_id).await;
    assert_eq!(status, StatusCode::OK, "{entries}");
    assert_eq!(entries.as_array().unwrap().len(), 1);

    // An unknown entity is a bad request
    let (status, unknown) = log_of(&api, &admin_token, "role", project).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{unknown}");
    assert_eq!(unknown["error"], "invalid-entity");
}

#[actix_web::test]
async fn a_planner_event_log_follows_the_planners_the_event_sits_on() {
    let api = Api::new().await;
    let (_, admin_token) = api.admin().await;

    let project = api.app.project().await;
    let owner = api.app.user().await;
    let owner_token = api.token(owner).await;
    let colleague = api.app.user().await;
    let shared_reader = api.app.user().await;
    let shared_reader_token = api.token(shared_reader).await;
    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;

    let (status, user_event) = api
        .post(
            &admin_token,
            "/internal/planner/events/create",
            json!({
                "event_name": "Sync",
                "event_start": "2026-06-01T09:00:00Z",
                "event_end": "2026-06-01T10:00:00Z",
                "associated_id": [owner, colleague],
                "association_type": "user"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{user_event}");
    let user_event_id = user_event["event_id"].as_str().unwrap().parse().unwrap();

    // Anyone whose planner the event is on may read its log
    let answer = log_of(&api, &outsider_token, "planner-event", user_event_id).await;
    assert!(refused(&answer), "user event by outsider: {}", answer.1);
    let (status, entries) = log_of(&api, &owner_token, "planner-event", user_event_id).await;
    assert_eq!(status, StatusCode::OK, "{entries}");
    assert_eq!(entries.as_array().unwrap().len(), 1);

    // A planner:create grant alone is not reading the planner; planner:read is
    api.app
        .grant(shared_reader, "planner:create", Some(owner))
        .await;
    let answer = log_of(&api, &shared_reader_token, "planner-event", user_event_id).await;
    assert!(refused(&answer), "user event with planner:create only: {}", answer.1);
    api.app
        .grant(shared_reader, "planner:read", Some(owner))
        .await;
    let (status, _) = log_of(&api, &shared_reader_token, "planner-event", user_event_id).await;
    assert_eq!(status, StatusCode::OK);

    // A project planner event takes planner:read on that project
    let (status, project_event) = api
        .post(
            &admin_token,
            "/internal/planner/events/create",
            json!({
                "event_name": "Release",
                "event_start": "2026-06-02T09:00:00Z",
                "event_end": "2026-06-02T10:00:00Z",
                "associated_id": [project],
                "association_type": "project"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{project_event}");
    let project_event_id = project_event["event_id"].as_str().unwrap().parse().unwrap();

    let collaborator = api.app.user().await;
    api.app.collaborator(project, collaborator).await;
    let collaborator_token = api.token(collaborator).await;
    let answer = log_of(&api, &collaborator_token, "planner-event", project_event_id).await;
    assert!(refused(&answer), "project event without planner:read: {}", answer.1);

    let planner_role = api
        .app
        .role("Planner reader", Some("project"), None, &["planner:read"])
        .await;
    let planner_reader = api.app.member(project, planner_role).await;
    let planner_reader_token = api.token(planner_reader).await;
    let (status, _) = log_of(&api, &planner_reader_token, "planner-event", project_event_id).await;
    assert_eq!(status, StatusCode::OK);
}

#[actix_web::test]
async fn the_user_log_takes_global_users_read_permissions() {
    let api = Api::new().await;
    let (admin, admin_token) = api.admin().await;
    let project = api.app.project().await;

    let reader = api.app.user().await;
    api.app.grant(reader, "users:read", None).await;
    let reader_token = api.token(reader).await;

    let project_scoped = api.app.user().await;
    api.app
        .grant(project_scoped, "users:read-permissions", Some(project))
        .await;
    let project_scoped_token = api.token(project_scoped).await;

    let holder = api.app.user().await;
    api.app.grant(holder, "users:read-permissions", None).await;
    let holder_token = api.token(holder).await;

    // Granting a permission is logged under the user it is given to
    let (status, granted) = api
        .post(
            &admin_token,
            &format!("/internal/users/{reader}/permissions/grant"),
            json!([{ "permission": "tasks:read" }]),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{granted}");

    // Neither users:read nor a project-scoped users:read-permissions opens the user log
    for token in [&reader_token, &project_scoped_token] {
        let answer = log_of(&api, token, "user", reader).await;
        assert!(refused(&answer), "user log: {}", answer.1);
        let answer = log_of(&api, token, "user", admin).await;
        assert!(refused(&answer), "admin log: {}", answer.1);
    }

    let (status, entries) = api
        .get(
            &holder_token,
            &format!("/internal/activity?entity=user&entity_id={reader}&columns=log_action"),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{entries}");
    assert_eq!(entries.as_array().unwrap().len(), 1);
    assert_eq!(entries[0]["log_action"], "grant-permissions");
}

#[actix_web::test]
async fn the_logs_of_a_file_and_a_directory_follow_what_they_are_attached_to() {
    let api = Api::new().await;
    let (admin, admin_token) = api.admin().await;

    let project = api.app.project().await;

    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;

    let (status, note) = api
        .post(
            &admin_token,
            "/internal/files/notes/create",
            json!({
                "file_name": "Note",
                "associated_id": project,
                "association_type": "project"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{note}");
    let note_id = note["file_id"].as_str().unwrap().parse().unwrap();

    let (status, directory) = api
        .post(
            &admin_token,
            "/internal/files/directories",
            json!({ "directory_name": "Docs", "directory_associated_id": project }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{directory}");
    let directory_id = directory.as_str().unwrap().parse().unwrap();

    // Someone with no hand in the project reads neither
    let answer = log_of(&api, &outsider_token, "file", note_id).await;
    assert!(refused(&answer), "file log by an outsider: {}", answer.1);
    let answer = log_of(&api, &outsider_token, "directory", directory_id).await;
    assert!(refused(&answer), "directory log by an outsider: {}", answer.1);

    // Reading files in the project is enough for both
    let file_role = api
        .app
        .role("File reader", Some("project"), None, &["files:read"])
        .await;
    let file_reader = api.app.member(project, file_role).await;
    let file_reader_token = api.token(file_reader).await;

    let (status, _) = log_of(&api, &file_reader_token, "file", note_id).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = log_of(&api, &file_reader_token, "directory", directory_id).await;
    assert_eq!(status, StatusCode::OK);

    // Leaving the project takes the role with it
    Delete::new("project_associations", &api.app.state)
        .filter(col("project_association_project_id").eq(project))
        .filter(col("project_association_associated_id").eq(file_reader))
        .filter(col("project_association_type").eq("user"))
        .execute()
        .await
        .expect("the reader to leave the project");

    let answer = log_of(&api, &file_reader_token, "file", note_id).await;
    assert!(refused(&answer), "file log after leaving: {}", answer.1);
    let answer = log_of(&api, &file_reader_token, "directory", directory_id).await;
    assert!(refused(&answer), "directory log after leaving: {}", answer.1);

    // Organisation files have a null associated_id and need global files:read
    let (org_file_id,) = Insert::new("files", &api.app.state)
        .entity_column("file_id")
        .set("file_name", "logo.png")
        .set("file_type", "media")
        .set("file_user_id", admin)
        .returning("file_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("an organisation file");
    Insert::new("file_associations", &api.app.state)
        .set("file_association_file_id", org_file_id)
        .set("file_association_type", "organisation")
        .execute()
        .await
        .expect("an organisation association");

    let answer = log_of(&api, &outsider_token, "file", org_file_id).await;
    assert!(refused(&answer), "org file log by outsider: {}", answer.1);
    let global_file_reader = api.app.user().await;
    api.app.grant(global_file_reader, "files:read", None).await;
    let global_file_reader_token = api.token(global_file_reader).await;
    let (status, _) = log_of(&api, &global_file_reader_token, "file", org_file_id).await;
    assert_eq!(status, StatusCode::OK);

    // Whoever made the file reads its log without any grant
    let (status, _) = log_of(&api, &admin_token, "file", note_id).await;
    assert_eq!(status, StatusCode::OK);
}

#[actix_web::test]
async fn the_log_of_an_id_that_is_no_longer_there_is_read_by_who_reads_that_kind_everywhere() {
    let api = Api::new().await;
    let (_, admin_token) = api.admin().await;

    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;

    // An admin still reads the log of what is gone. A user without a global
    // grant does not, so a deleted id is no way around a check.
    for entity in [
        "task",
        "comment",
        "task-section",
        "file",
        "directory",
        "planner-event",
    ] {
        let (status, _) = log_of(&api, &admin_token, entity, Uuid::new_v4()).await;
        assert_eq!(status, StatusCode::OK, "{entity}");

        let answer = log_of(&api, &outsider_token, entity, Uuid::new_v4()).await;
        assert!(refused(&answer), "{entity} by an outsider: {}", answer.1);
    }

    // A section of a user's own list is theirs alone
    let member = api.app.user().await;
    let member_token = api.token(member).await;
    let own_list = api.app.section(member, "Mine").await;

    let (status, _) = log_of(&api, &member_token, "task-section", own_list).await;
    assert_eq!(status, StatusCode::OK);
    let answer = log_of(&api, &outsider_token, "task-section", own_list).await;
    assert!(refused(&answer), "own list by an outsider: {}", answer.1);

    // A collaborator of a project without a single grant reads its log
    let project = api.app.project().await;
    api.app.collaborator(project, member).await;
    let (status, _) = log_of(&api, &member_token, "project", project).await;
    assert_eq!(status, StatusCode::OK);
}

#[actix_web::test]
async fn an_invitation_log_takes_the_permissions_its_invitation_took() {
    let api = Api::new().await;
    let project = api.app.project().await;

    let inviter = api.app.user().await;
    api.app.grant(inviter, "users:create", None).await;
    let inviter_token = api.token(inviter).await;

    let manager = api.app.user().await;
    api.app.grant(manager, "users:create", None).await;
    api.app
        .grant(manager, "projects:manage-collaborators", Some(project))
        .await;
    let manager_token = api.token(manager).await;

    // An invitation to the project, as a row
    let (invitation,) = Insert::new("email_invitations", &api.app.state)
        .set("email_invitation_email", "someone@example.test".to_string())
        .set("email_invitation_token_hash", "0".repeat(64))
        .set("email_invitation_invited_by", inviter)
        .set("email_invitation_association_type", "project".to_string())
        .set("email_invitation_associated_id", project)
        .set(
            "email_invitation_expires",
            chrono::Utc::now() + chrono::Duration::hours(48),
        )
        .returning("email_invitation_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("an invitation");

    // It takes what sending one takes
    let answer = log_of(&api, &inviter_token, "email-invitation", invitation).await;
    assert!(
        refused(&answer),
        "invitation log without manage-collaborators: {}",
        answer.1
    );
    let (status, _) = log_of(&api, &manager_token, "email-invitation", invitation).await;
    assert_eq!(status, StatusCode::OK);

    // Without a project association, users:create alone is enough
    let (org_invitation,) = Insert::new("email_invitations", &api.app.state)
        .set("email_invitation_email", "org@example.test".to_string())
        .set("email_invitation_token_hash", "1".repeat(64))
        .set("email_invitation_invited_by", inviter)
        .set(
            "email_invitation_expires",
            chrono::Utc::now() + chrono::Duration::hours(48),
        )
        .returning("email_invitation_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("an org invitation");
    let (status, _) = log_of(&api, &inviter_token, "email-invitation", org_invitation).await;
    assert_eq!(status, StatusCode::OK);

    let outsider = api.app.user().await;
    let outsider_token = api.token(outsider).await;
    let answer = log_of(&api, &outsider_token, "email-invitation", invitation).await;
    assert!(
        refused(&answer),
        "invitation log without users:create: {}",
        answer.1
    );
}

#[actix_web::test]
async fn a_request_without_a_token_is_refused() {
    let api = Api::new().await;

    let (status, _) = api
        .unsigned(
            test::TestRequest::get().uri(&format!(
                "/internal/activity?entity=task&entity_id={}&columns=log_id",
                Uuid::new_v4()
            )),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
