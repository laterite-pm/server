// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{DateTime, Duration, Utc};
use laterite_core::{
    database::query::{col, Delete, Insert, Select, Update},
    entities::{
        invites::{accept_invite, create_invites, CreateInviteData},
        users::has_permissions,
    },
    utils::error::LateriteError,
};
use laterite_testing::{error_code, TestApp};
use serde_json::{json, Value};
use uuid::Uuid;

/// Grants `permission` to the user, on `resource` or everywhere when it is `None`.
async fn grant(app: &TestApp, user_id: Uuid, permission: &str, resource: Option<Uuid>) {
    Insert::new("user_permissions", &app.state)
        .set("user_id", user_id)
        .set("permission", permission.to_string())
        .set("resource_id", resource)
        .execute()
        .await
        .expect("a permission row");
}

/// A user who may invite to the project and grant roles in it.
async fn manager(app: &TestApp, project_id: Uuid) -> Uuid {
    let user_id = app.user().await;

    grant(app, user_id, "projects:manage-collaborators", Some(project_id)).await;
    grant(app, user_id, "users:grant-permissions", Some(project_id)).await;

    user_id
}

/// A role with `permissions` for projects, bound to the one in
/// `associated_id` when that is given.
async fn role(
    app: &TestApp,
    name: &str,
    associated_id: Option<Uuid>,
    permissions: &[&str],
) -> Uuid {
    let role_id = Insert::new("roles", &app.state)
        .set("role_name", name.to_string())
        .set("role_association_type", "project".to_string())
        .set("role_associated_id", associated_id)
        .returning("role_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("a role row")
        .0;

    for permission in permissions {
        Insert::new("role_permissions", &app.state)
            .set("role_id", role_id)
            .set("permission", permission.to_string())
            .execute()
            .await
            .expect("a role permission row");
    }

    role_id
}

async fn invite(
    app: &TestApp,
    by: Uuid,
    association_type: &str,
    associated_id: Uuid,
    users: &[Uuid],
    roles: &[Uuid],
) -> Result<Vec<Uuid>, LateriteError> {
    let data = CreateInviteData {
        invite_association_type: association_type.to_string(),
        invite_associated_id: associated_id,
        invite_user_ids: users.to_vec(),
        invite_role_ids: roles.to_vec(),
    };

    create_invites(&app.state, &data, by).await
}

/// One invite to the project, sent by a manager of it. Returns the invite.
async fn invited(app: &TestApp, project_id: Uuid, user_id: Uuid, roles: &[Uuid]) -> Uuid {
    let by = manager(app, project_id).await;

    invite(app, by, "project", project_id, &[user_id], roles)
        .await
        .expect("an invite")[0]
}

async fn accept(app: &TestApp, invite_id: Uuid, user_id: Uuid) -> Result<(), LateriteError> {
    accept_invite(&app.state, &invite_id, &user_id).await.map(|_| ())
}

/// The invited user and the status of every invite to `associated_id`.
async fn invites_to(app: &TestApp, associated_id: Uuid) -> Vec<(Uuid, String)> {
    let mut invites = Select::new("invites", &app.state)
        .columns(["invite_user_id", "invite_status"])
        .filter(col("invite_associated_id").eq(associated_id))
        .limit(100)
        .fetch_all::<(Uuid, String)>()
        .await
        .unwrap();

    invites.sort();
    invites
}

async fn status_of(app: &TestApp, invite_id: Uuid) -> String {
    Select::new("invites", &app.state)
        .column("invite_status")
        .filter(col("invite_id").eq(invite_id))
        .fetch_one::<(String,)>()
        .await
        .unwrap()
        .0
}

async fn is_collaborator(app: &TestApp, project_id: Uuid, user_id: Uuid) -> bool {
    Select::new("project_associations", &app.state)
        .filter(col("project_association_project_id").eq(project_id))
        .filter(col("project_association_associated_id").eq(user_id))
        .filter(col("project_association_type").eq("user"))
        .exists()
        .await
        .unwrap()
}

/// The roles the user holds, each with what it is held in.
async fn roles_of(app: &TestApp, user_id: Uuid) -> Vec<(Uuid, Option<Uuid>)> {
    let mut roles = Select::new("user_roles", &app.state)
        .columns(["role_id", "role_associated_id"])
        .filter(col("role_user_id").eq(user_id))
        .limit(100)
        .fetch_all::<(Uuid, Option<Uuid>)>()
        .await
        .unwrap();

    roles.sort();
    roles
}

async fn expires_in(app: &TestApp, invite_id: Uuid, time: Duration) {
    Update::new("invites", &app.state)
        .set("invite_expires", Utc::now() + time)
        .filter(col("invite_id").eq(invite_id))
        .execute()
        .await
        .unwrap();
}

/// Whether the user has read the notification of the invite, when there is one.
async fn notification_read(app: &TestApp, invite_id: Uuid, user_id: Uuid) -> Option<bool> {
    let (notification_id,) = Select::new("notifications", &app.state)
        .column("notification_id")
        .filter(col("notification_association_type").eq("project.invite"))
        .filter(col("notification_associated_id").eq(invite_id))
        .fetch_all::<(Uuid,)>()
        .await
        .unwrap()
        .pop()?;

    Select::new("notification_deliveries", &app.state)
        .column("delivery_read_at")
        .filter(col("delivery_notification_id").eq(notification_id))
        .filter(col("delivery_user_id").eq(user_id))
        .fetch_all::<(Option<DateTime<Utc>>,)>()
        .await
        .unwrap()
        .pop()
        .map(|(read_at,)| read_at.is_some())
}

#[tokio::test]
async fn inviting_to_a_project_takes_the_permission_to_manage_its_collaborators() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let other_project = app.project().await;
    let by = app.user().await;
    let ann = app.user().await;
    let bob = app.user().await;

    grant(&app, by, "projects:manage-collaborators", Some(other_project)).await;
    let refused = invite(&app, by, "project", project_id, &[ann, bob], &[]).await;
    assert_eq!(error_code(refused), "insufficient-permissions");
    assert!(invites_to(&app, project_id).await.is_empty());

    grant(&app, by, "projects:manage-collaborators", Some(project_id)).await;
    let before = Utc::now();
    let invite_ids = invite(&app, by, "project", project_id, &[ann, bob], &[])
        .await
        .unwrap();
    assert_eq!(invite_ids.len(), 2);

    let mut expected = vec![(ann, "pending".to_string()), (bob, "pending".to_string())];
    expected.sort();
    assert_eq!(invites_to(&app, project_id).await, expected);

    for invite_id in invite_ids {
        let (invited_by, expires) = Select::new("invites", &app.state)
            .columns(["invite_invited_by", "invite_expires"])
            .filter(col("invite_id").eq(invite_id))
            .fetch_one::<(Uuid, DateTime<Utc>)>()
            .await
            .unwrap();

        assert_eq!(invited_by, by);
        assert!(expires >= before + Duration::days(7));
        assert!(expires <= Utc::now() + Duration::days(7));
    }
}

#[tokio::test]
async fn an_invite_with_roles_also_takes_the_permission_to_grant_them() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = app.user().await;
    let ann = app.user().await;
    let editor = role(&app, "Editor", None, &["tasks:update"]).await;
    grant(&app, by, "projects:manage-collaborators", Some(project_id)).await;

    let refused = invite(&app, by, "project", project_id, &[ann], &[editor]).await;
    assert_eq!(error_code(refused), "insufficient-permissions");
    assert!(invites_to(&app, project_id).await.is_empty());

    grant(&app, by, "users:grant-permissions", Some(project_id)).await;
    let invite_ids = invite(&app, by, "project", project_id, &[ann], &[editor])
        .await
        .unwrap();

    let (meta,) = Select::new("invites", &app.state)
        .column("invite_meta")
        .filter(col("invite_id").eq(invite_ids[0]))
        .fetch_one::<(Value,)>()
        .await
        .unwrap();
    assert_eq!(meta, json!({ "role_ids": [editor] }));
}

#[tokio::test]
async fn a_batch_with_a_user_that_does_not_exist_invites_no_one() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = manager(&app, project_id).await;
    let ann = app.user().await;

    let refused = invite(&app, by, "project", project_id, &[ann, Uuid::new_v4()], &[]).await;

    assert_eq!(error_code(refused), "user-not-found");
    assert!(invites_to(&app, project_id).await.is_empty());
}

#[tokio::test]
async fn a_user_has_one_pending_invite_to_an_association_at_a_time() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let other_project = app.project().await;
    let by = manager(&app, project_id).await;
    let ann = app.user().await;
    let bob = app.user().await;
    let first = invite(&app, by, "project", project_id, &[ann], &[]).await.unwrap()[0];

    // Bob comes first in the batch and is not invited either.
    let again = invite(&app, by, "project", project_id, &[bob, ann], &[]).await;
    assert_eq!(error_code(again), "duplicate-association");
    assert_eq!(invites_to(&app, project_id).await, [(ann, "pending".to_string())]);

    invited(&app, other_project, ann, &[]).await;
    assert_eq!(status_of(&app, first).await, "pending");
}

#[tokio::test]
async fn a_batch_with_a_user_who_is_in_the_project_already_invites_no_one() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let other_project = app.project().await;
    let by = manager(&app, project_id).await;
    let ann = app.user().await;
    let bob = app.user().await;
    let first = invite(&app, by, "project", project_id, &[ann], &[]).await.unwrap()[0];
    accept(&app, first, ann).await.unwrap();

    let again = invite(&app, by, "project", project_id, &[bob, ann], &[]).await;

    assert_eq!(error_code(again), "already-collaborator");
    assert_eq!(invites_to(&app, project_id).await, [(ann, "accepted".to_string())]);

    // Being in one project is no reason not to be invited to another.
    invited(&app, other_project, ann, &[]).await;
}

#[tokio::test]
async fn only_an_invite_to_a_project_can_be_sent_or_accepted() {
    let app = TestApp::new().await;
    let by = app.user().await;
    let ann = app.user().await;
    let someone = app.user().await;
    for permission in ["projects:manage-collaborators", "users:grant-permissions"] {
        grant(&app, by, permission, None).await;
    }

    for association_type in ["user", "task", "", "Project"] {
        let refused = invite(&app, by, association_type, someone, &[ann], &[]).await;
        assert_eq!(error_code(refused), "unsupported-invite-type", "{association_type}");
    }
    assert!(invites_to(&app, someone).await.is_empty());

    // One from before invites to anything else were refused.
    let (invite_id,) = Insert::new("invites", &app.state)
        .set("invite_association_type", "user".to_string())
        .set("invite_associated_id", someone)
        .set("invite_user_id", ann)
        .set("invite_invited_by", by)
        .set("invite_expires", Utc::now() + Duration::days(7))
        .returning("invite_id")
        .fetch_one::<(Uuid,)>()
        .await
        .unwrap();
    assert_eq!(error_code(accept(&app, invite_id, ann).await), "unsupported-invite-type");
    assert_eq!(status_of(&app, invite_id).await, "pending");
}

#[tokio::test]
async fn accepting_an_invite_makes_the_user_a_collaborator_with_the_invited_roles() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let ann = app.user().await;
    let editor = role(&app, "Editor", None, &["tasks:update"]).await;
    let reviewer = role(&app, "Reviewer", Some(project_id), &["tasks:read"]).await;
    let invite_id = invited(&app, project_id, ann, &[editor, reviewer]).await;

    assert!(!is_collaborator(&app, project_id, ann).await);
    assert_eq!(notification_read(&app, invite_id, ann).await, Some(false));

    let before = Utc::now() - Duration::minutes(1);
    accept(&app, invite_id, ann).await.unwrap();

    assert!(is_collaborator(&app, project_id, ann).await);
    let mut expected = vec![(editor, Some(project_id)), (reviewer, Some(project_id))];
    expected.sort();
    assert_eq!(roles_of(&app, ann).await, expected);
    assert!(has_permissions(ann, &[project_id], &["tasks:update"], &app.state).await.unwrap());
    assert_eq!(notification_read(&app, invite_id, ann).await, Some(true));

    let (status, responded) = Select::new("invites", &app.state)
        .columns(["invite_status", "invite_responded"])
        .filter(col("invite_id").eq(invite_id))
        .fetch_one::<(String, Option<DateTime<Utc>>)>()
        .await
        .unwrap();
    assert_eq!(status, "accepted");
    assert!(responded.is_some_and(|responded| responded > before));
}

#[tokio::test]
async fn only_the_invited_user_can_accept_an_invite() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let ann = app.user().await;
    let bob = app.user().await;
    let editor = role(&app, "Editor", None, &["tasks:update"]).await;
    let invite_id = invited(&app, project_id, ann, &[editor]).await;

    assert_eq!(error_code(accept(&app, invite_id, bob).await), "invite-not-found");
    assert_eq!(error_code(accept(&app, Uuid::new_v4(), ann).await), "invite-not-found");

    assert_eq!(status_of(&app, invite_id).await, "pending");
    assert!(!is_collaborator(&app, project_id, bob).await);
    assert!(roles_of(&app, bob).await.is_empty());
}

#[tokio::test]
async fn an_invite_is_accepted_once() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let ann = app.user().await;
    let invite_id = invited(&app, project_id, ann, &[]).await;
    accept(&app, invite_id, ann).await.unwrap();

    assert_eq!(error_code(accept(&app, invite_id, ann).await), "invite-not-pending");
}

#[tokio::test]
async fn an_invite_can_be_accepted_until_it_expires() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let ann = app.user().await;
    let invite_id = invited(&app, project_id, ann, &[]).await;

    expires_in(&app, invite_id, Duration::minutes(-1)).await;
    assert_eq!(error_code(accept(&app, invite_id, ann).await), "invite-expired");
    assert_eq!(status_of(&app, invite_id).await, "pending");
    assert!(!is_collaborator(&app, project_id, ann).await);

    expires_in(&app, invite_id, Duration::minutes(1)).await;
    accept(&app, invite_id, ann).await.unwrap();
    assert!(is_collaborator(&app, project_id, ann).await);
}

#[tokio::test]
async fn a_role_deleted_since_the_invite_is_skipped_and_one_already_held_is_kept_once() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let ann = app.user().await;
    let editor = role(&app, "Editor", None, &["tasks:update"]).await;
    let reviewer = role(&app, "Reviewer", None, &["tasks:read"]).await;
    let deleted = role(&app, "Deleted", None, &[]).await;
    let invite_id = invited(&app, project_id, ann, &[editor, reviewer, deleted]).await;

    Delete::new("roles", &app.state)
        .filter(col("role_id").eq(deleted))
        .execute()
        .await
        .unwrap();
    Insert::new("user_roles", &app.state)
        .set("role_user_id", ann)
        .set("role_id", editor)
        .set("role_associated_id", project_id)
        .execute()
        .await
        .unwrap();

    accept(&app, invite_id, ann).await.unwrap();

    let mut expected = vec![(editor, Some(project_id)), (reviewer, Some(project_id))];
    expected.sort();
    assert_eq!(roles_of(&app, ann).await, expected);
}

#[tokio::test]
async fn an_invited_role_is_unbound_or_bound_to_the_association_of_the_invite() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let other_project = app.project().await;
    let by = manager(&app, project_id).await;
    let ann = app.user().await;
    let for_any = role(&app, "Any", None, &[]).await;
    let ours = role(&app, "Ours", Some(project_id), &[]).await;
    let theirs = role(&app, "Theirs", Some(other_project), &[]).await;

    let refused = invite(&app, by, "project", project_id, &[ann], &[for_any, theirs]).await;
    assert_eq!(error_code(refused), "role-not-applicable");
    let refused = invite(&app, by, "project", project_id, &[ann], &[Uuid::new_v4()]).await;
    assert_eq!(error_code(refused), "role-not-found");
    assert!(invites_to(&app, project_id).await.is_empty());

    invite(&app, by, "project", project_id, &[ann], &[for_any, ours])
        .await
        .unwrap();
}

#[tokio::test]
async fn an_invite_grants_every_role_it_carries() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let ann = app.user().await;
    let mut roles = Vec::new();
    for number in 0..12 {
        roles.push(role(&app, &format!("Role {number}"), None, &[]).await);
    }
    let invite_id = invited(&app, project_id, ann, &roles).await;

    accept(&app, invite_id, ann).await.unwrap();

    assert_eq!(roles_of(&app, ann).await.len(), 12);
}

#[tokio::test]
async fn an_invite_is_void_once_its_sender_may_no_longer_send_it() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let editor = role(&app, "Editor", None, &["tasks:update"]).await;

    for lost in ["projects:manage-collaborators", "users:grant-permissions"] {
        let by = manager(&app, project_id).await;
        let ann = app.user().await;
        let invite_id = invite(&app, by, "project", project_id, &[ann], &[editor])
            .await
            .unwrap()[0];
        Delete::new("user_permissions", &app.state)
            .filter(col("user_id").eq(by))
            .filter(col("permission").eq(lost.to_string()))
            .execute()
            .await
            .unwrap();

        assert_eq!(error_code(accept(&app, invite_id, ann).await), "invite-revoked", "{lost}");
        assert_eq!(status_of(&app, invite_id).await, "pending", "{lost}");
        assert!(!is_collaborator(&app, project_id, ann).await, "{lost}");
        assert!(roles_of(&app, ann).await.is_empty(), "{lost}");

        // The refusal is not the sender's doing.
        let recorded = Select::new("risk_events", &app.state)
            .column("risk_event_type")
            .filter(col("risk_event_user_id").eq(by))
            .fetch_all::<(String,)>()
            .await
            .unwrap();
        assert!(recorded.is_empty(), "{lost}");

        grant(&app, by, lost, Some(project_id)).await;
        accept(&app, invite_id, ann).await.unwrap();
    }
}

/// The permission to grant roles is only asked of the sender of an invite
/// that carries roles.
#[tokio::test]
async fn an_invite_without_roles_only_needs_its_sender_to_manage_collaborators() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = app.user().await;
    let ann = app.user().await;
    grant(&app, by, "projects:manage-collaborators", Some(project_id)).await;
    let invite_id = invite(&app, by, "project", project_id, &[ann], &[]).await.unwrap()[0];

    accept(&app, invite_id, ann).await.unwrap();

    assert!(is_collaborator(&app, project_id, ann).await);
}

#[tokio::test]
async fn a_project_invite_notifies_everyone_invited_but_the_sender_and_is_logged_once() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = manager(&app, project_id).await;
    let ann = app.user().await;

    let invite_ids = invite(&app, by, "project", project_id, &[ann, by], &[])
        .await
        .unwrap();

    assert_eq!(notification_read(&app, invite_ids[0], ann).await, Some(false));
    assert_eq!(notification_read(&app, invite_ids[1], by).await, None);

    let logged = Select::new("activity_log", &app.state)
        .columns(["log_action", "log_meta"])
        .filter(col("log_entity_id").eq(project_id))
        .fetch_all::<(String, Option<Value>)>()
        .await
        .unwrap();
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0].0, "invite-users");
    assert_eq!(
        logged[0].1,
        Some(json!({
            "invite_ids": invite_ids,
            "invite_user_ids": [ann, by],
            "invite_role_ids": [],
        }))
    );
}
