// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! The test app has no mailer, so an invitation that would be sent ends in
//! `mail-disabled`. The invitations that are accepted here are rows made by
//! the tests, with a token of their own.

use chrono::{DateTime, Duration, Utc};
use laterite_core::{
    database::query::{col, Delete, Insert, Select, Update},
    entities::{
        email_invitations::{
            accept_email_invitation, cancel_email_invitation, create_email_invitation,
            resend_email_invitation, validate_email_invitation, AcceptEmailInvitationData,
            CreateEmailInvitationData,
        },
        users::has_permissions,
    },
    utils::{error::LateriteError, hash::verify_password},
};
use laterite_testing::{error_code, TestApp};
use ring::digest::{digest, SHA256};
use serde_json::json;
use uuid::Uuid;

const EMAIL: &str = "new@example.test";
const PASSWORD: &str = "a long password";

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

async fn revoke(app: &TestApp, user_id: Uuid, permission: &str) {
    Delete::new("user_permissions", &app.state)
        .filter(col("user_id").eq(user_id))
        .filter(col("permission").eq(permission.to_string()))
        .execute()
        .await
        .unwrap();
}

/// A user with every permission an invitation can take, everywhere.
async fn inviter(app: &TestApp) -> Uuid {
    let user_id = app.user().await;

    for permission in [
        "users:create",
        "projects:manage-collaborators",
        "users:grant-permissions",
    ] {
        grant(app, user_id, permission, None).await;
    }

    user_id
}

/// A role for associations of that type, or for the whole organisation when
/// it is `None`, bound to the one in `associated_id` when that is given.
async fn role(
    app: &TestApp,
    association_type: Option<&str>,
    associated_id: Option<Uuid>,
    permissions: &[&str],
) -> Uuid {
    let role_id = Insert::new("roles", &app.state)
        .set("role_name", format!("Role {}", Uuid::new_v4().simple()))
        .set("role_association_type", association_type.map(str::to_string))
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

fn hashed(token: &str) -> String {
    digest(&SHA256, token.as_bytes())
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn new_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

struct Invitation {
    id: Uuid,
    token: String,
}

/// A pending invitation for [`EMAIL`] as `create_email_invitation` stores
/// one, associated with the project in `associated_id` when there is one.
async fn invitation(
    app: &TestApp,
    by: Uuid,
    associated_id: Option<Uuid>,
    roles: &[Uuid],
) -> Invitation {
    let token = new_token();
    let (id,) = Insert::new("email_invitations", &app.state)
        .set("email_invitation_email", EMAIL.to_string())
        .set("email_invitation_token_hash", hashed(&token))
        .set("email_invitation_invited_by", by)
        .set(
            "email_invitation_association_type",
            associated_id.map(|_| "project".to_string()),
        )
        .set("email_invitation_associated_id", associated_id)
        .set("email_invitation_expires", Utc::now() + Duration::hours(48))
        .set("email_invitation_meta", json!({ "role_ids": roles }))
        .returning("email_invitation_id")
        .fetch_one::<(Uuid,)>()
        .await
        .expect("an invitation row");

    Invitation { id, token }
}

async fn expires_in(app: &TestApp, invitation: &Invitation, time: Duration) {
    Update::new("email_invitations", &app.state)
        .set("email_invitation_expires", Utc::now() + time)
        .filter(col("email_invitation_id").eq(invitation.id))
        .execute()
        .await
        .unwrap();
}

/// The status of the invitation and the user who accepted it. `None` once
/// the invitation is gone.
async fn state_of(app: &TestApp, invitation: &Invitation) -> Option<(String, Option<Uuid>)> {
    Select::new("email_invitations", &app.state)
        .columns(["email_invitation_status", "email_invitation_accepted_by"])
        .filter(col("email_invitation_id").eq(invitation.id))
        .fetch_all::<(String, Option<Uuid>)>()
        .await
        .unwrap()
        .pop()
}

fn pending() -> Option<(String, Option<Uuid>)> {
    Some(("pending".to_string(), None))
}

fn registration(token: &str) -> AcceptEmailInvitationData {
    AcceptEmailInvitationData {
        token: token.to_string(),
        email: EMAIL.to_string(),
        first_name: "New".to_string(),
        last_name: "User".to_string(),
        password: PASSWORD.to_string(),
    }
}

async fn accept(app: &TestApp, invitation: &Invitation) -> Result<Uuid, LateriteError> {
    accept_email_invitation(&app.state, &registration(&invitation.token)).await
}

async fn valid(app: &TestApp, token: &str) -> Result<String, LateriteError> {
    validate_email_invitation(&app.state, token).await
}

async fn user_count(app: &TestApp, email: &str) -> usize {
    Select::new("users", &app.state)
        .column("user_id")
        .filter(col("email").eq(email.to_string()))
        .fetch_all::<(Uuid,)>()
        .await
        .unwrap()
        .len()
}

async fn invitation_count(app: &TestApp) -> usize {
    Select::new("email_invitations", &app.state)
        .column("email_invitation_id")
        .limit(100)
        .fetch_all::<(Uuid,)>()
        .await
        .unwrap()
        .len()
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

fn request(
    email: &str,
    associated_id: Option<Uuid>,
    roles: &[Uuid],
) -> CreateEmailInvitationData {
    CreateEmailInvitationData {
        email: email.to_string(),
        association_type: associated_id.map(|_| "project".to_string()),
        associated_id,
        role_ids: roles.to_vec(),
    }
}

/// The error code `create_email_invitation` ends in. `mail-disabled` is as
/// far as it gets here: everything but the sending went through.
async fn create(app: &TestApp, by: Uuid, data: CreateEmailInvitationData) -> String {
    error_code(create_email_invitation(&app.state, &data, by).await)
}

#[tokio::test]
async fn an_invitation_takes_the_permission_to_create_users() {
    let app = TestApp::new().await;
    let by = app.user().await;

    grant(&app, by, "users:create", Some(app.project().await)).await;
    assert_eq!(create(&app, by, request(EMAIL, None, &[])).await, "insufficient-permissions");

    grant(&app, by, "users:create", None).await;
    assert_eq!(create(&app, by, request(EMAIL, None, &[])).await, "mail-disabled");
}

#[tokio::test]
async fn an_invitation_to_a_project_also_takes_the_permission_to_manage_its_collaborators() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = app.user().await;
    grant(&app, by, "users:create", None).await;
    grant(&app, by, "projects:manage-collaborators", Some(app.project().await)).await;

    let to_project = || request(EMAIL, Some(project_id), &[]);
    assert_eq!(create(&app, by, to_project()).await, "insufficient-permissions");

    grant(&app, by, "projects:manage-collaborators", Some(project_id)).await;
    assert_eq!(create(&app, by, to_project()).await, "mail-disabled");
}

#[tokio::test]
async fn an_invitation_with_roles_also_takes_the_permission_to_grant_them_there() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = app.user().await;
    let editor = role(&app, Some("project"), None, &[]).await;
    let admin = role(&app, None, None, &[]).await;
    grant(&app, by, "users:create", None).await;
    grant(&app, by, "projects:manage-collaborators", Some(project_id)).await;

    let within = || request(EMAIL, Some(project_id), &[editor]);
    let everywhere = || request(EMAIL, None, &[admin]);
    assert_eq!(create(&app, by, within()).await, "insufficient-permissions");

    grant(&app, by, "users:grant-permissions", Some(project_id)).await;
    assert_eq!(create(&app, by, within()).await, "mail-disabled");
    assert_eq!(create(&app, by, everywhere()).await, "insufficient-permissions");

    grant(&app, by, "users:grant-permissions", None).await;
    assert_eq!(create(&app, by, everywhere()).await, "mail-disabled");
}

#[tokio::test]
async fn an_invitation_names_an_association_and_its_type_together() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = inviter(&app).await;
    let with = |association_type: Option<&str>, associated_id: Option<Uuid>| {
        CreateEmailInvitationData {
            email: EMAIL.to_string(),
            association_type: association_type.map(str::to_string),
            associated_id,
            role_ids: Vec::new(),
        }
    };

    for data in [
        with(Some("project"), None),
        with(None, Some(project_id)),
        with(Some("task"), Some(project_id)),
    ] {
        assert_eq!(create(&app, by, data).await, "invalid-association");
    }

    let unknown = with(Some("project"), Some(Uuid::new_v4()));
    assert_eq!(create(&app, by, unknown).await, "project-not-found");
}

#[tokio::test]
async fn an_invitation_needs_a_valid_address_that_no_user_has() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    Insert::new("users", &app.state)
        .set("email", "taken@example.test".to_string())
        .set("first_name", "Test".to_string())
        .set("last_name", "User".to_string())
        .entity_column("user_id")
        .execute()
        .await
        .unwrap();
    let too_long = format!("{}@example.test", "a".repeat(100));

    for email in ["", "no-at-sign", "two@at@signs.test", too_long.as_str()] {
        assert_eq!(create(&app, by, request(email, None, &[])).await, "invalid-email", "{email}");
    }
    for email in ["taken@example.test", "  taken@example.test "] {
        let code = create(&app, by, request(email, None, &[])).await;
        assert_eq!(code, "user-already-exists", "{email}");
    }

    assert_eq!(create(&app, by, request("  new@example.test ", None, &[])).await, "mail-disabled");
}

#[tokio::test]
async fn an_invited_role_has_to_fit_the_association_of_the_invitation() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let other_project = app.project().await;
    let by = inviter(&app).await;
    let of_the_type = role(&app, Some("project"), None, &[]).await;
    let bound_to_it = role(&app, Some("project"), Some(project_id), &[]).await;
    let bound_to_another = role(&app, Some("project"), Some(other_project), &[]).await;
    let without_a_type = role(&app, None, None, &[]).await;

    for (associated_id, roles, code) in [
        (Some(project_id), vec![of_the_type, bound_to_it], "mail-disabled"),
        (Some(project_id), vec![of_the_type, bound_to_another], "role-not-applicable"),
        (Some(project_id), vec![without_a_type], "role-not-applicable"),
        (Some(project_id), vec![Uuid::new_v4()], "role-not-found"),
        (None, vec![without_a_type], "mail-disabled"),
        (None, vec![of_the_type], "role-not-applicable"),
        (None, vec![bound_to_it], "role-not-applicable"),
    ] {
        assert_eq!(create(&app, by, request(EMAIL, associated_id, &roles)).await, code);
    }
}

#[tokio::test]
async fn an_invitation_that_cannot_be_mailed_is_not_kept() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;

    assert_eq!(create(&app, by, request(EMAIL, None, &[])).await, "mail-disabled");

    assert_eq!(invitation_count(&app).await, 0);
    let logged = Select::new("activity_log", &app.state)
        .column("log_action")
        .fetch_all::<(String,)>()
        .await
        .unwrap();
    assert!(logged.is_empty());
}

#[tokio::test]
async fn a_token_is_valid_while_its_invitation_is_pending_and_not_expired() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, None, &[]).await;
    let token = invitation.token.as_str();

    assert_eq!(valid(&app, token).await.unwrap(), EMAIL);

    expires_in(&app, &invitation, Duration::minutes(-1)).await;
    assert_eq!(error_code(valid(&app, token).await), "invalid-invitation");

    expires_in(&app, &invitation, Duration::minutes(1)).await;
    assert_eq!(valid(&app, token).await.unwrap(), EMAIL);

    accept(&app, &invitation).await.unwrap();
    assert_eq!(error_code(valid(&app, token).await), "invalid-invitation");
}

#[tokio::test]
async fn a_token_that_is_unknown_or_not_one_is_not_valid() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, None, &[]).await;
    let token = invitation.token.as_str();
    let not_hex = format!("{}g", &token[..63]);

    for not_valid in [
        new_token().as_str(),
        hashed(token).as_str(),
        &token[..63],
        not_hex.as_str(),
        "",
    ] {
        assert_eq!(error_code(valid(&app, not_valid).await), "invalid-invitation", "{not_valid}");
    }
}

#[tokio::test]
async fn accepting_an_invitation_makes_a_verified_user_with_that_address_and_password() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, None, &[]).await;
    let data = AcceptEmailInvitationData {
        first_name: "  New ".to_string(),
        last_name: " User  ".to_string(),
        ..registration(&invitation.token)
    };

    let user_id = accept_email_invitation(&app.state, &data).await.unwrap();

    let user = Select::new("users", &app.state)
        .columns(["email", "first_name", "last_name", "user_status", "email_verified", "password"])
        .filter(col("user_id").eq(user_id))
        .fetch_one::<(String, String, String, String, Option<DateTime<Utc>>, Option<String>)>()
        .await
        .unwrap();
    let (email, first_name, last_name, status, verified, password) = user;
    assert_eq!((email.as_str(), first_name.as_str(), last_name.as_str()), (EMAIL, "New", "User"));
    assert_eq!(status, "active");
    assert!(verified.is_some());

    let password = password.expect("a password hash");
    assert_ne!(password, PASSWORD);
    assert!(verify_password(PASSWORD.to_string(), password.clone(), user_id).await.unwrap());
    assert!(!verify_password("another password".to_string(), password, user_id).await.unwrap());

    assert_eq!(state_of(&app, &invitation).await, Some(("accepted".to_string(), Some(user_id))));
    assert!(roles_of(&app, user_id).await.is_empty());
}

#[tokio::test]
async fn an_invitation_is_accepted_once() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, None, &[]).await;
    let user_id = accept(&app, &invitation).await.unwrap();

    assert_eq!(error_code(accept(&app, &invitation).await), "invalid-invitation");

    assert_eq!(user_count(&app, EMAIL).await, 1);
    assert_eq!(state_of(&app, &invitation).await, Some(("accepted".to_string(), Some(user_id))));
}

/// Both get past the first look at the token. The claim inside the
/// transaction is what lets only one of them through.
#[tokio::test]
async fn two_accepts_at_once_make_one_user() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, None, &[]).await;

    let (first, second) = tokio::join!(accept(&app, &invitation), accept(&app, &invitation));

    let (user_id, refused) = match (first, second) {
        (Ok(user_id), refused @ Err(_)) | (refused @ Err(_), Ok(user_id)) => (user_id, refused),
        (Ok(_), Ok(_)) => panic!("both were accepted"),
        (Err(first), Err(second)) => panic!("neither was accepted: {first:?}, {second:?}"),
    };
    assert_eq!(error_code(refused), "invalid-invitation");
    assert_eq!(user_count(&app, EMAIL).await, 1);
    assert_eq!(state_of(&app, &invitation).await, Some(("accepted".to_string(), Some(user_id))));
}

#[tokio::test]
async fn an_invitation_can_be_accepted_until_it_expires() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, None, &[]).await;

    expires_in(&app, &invitation, Duration::minutes(-1)).await;
    assert_eq!(error_code(accept(&app, &invitation).await), "invalid-invitation");
    assert_eq!(user_count(&app, EMAIL).await, 0);
    assert_eq!(state_of(&app, &invitation).await, pending());

    expires_in(&app, &invitation, Duration::minutes(1)).await;
    accept(&app, &invitation).await.unwrap();
}

#[tokio::test]
async fn a_registration_that_is_refused_leaves_the_invitation_to_be_accepted() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, None, &[]).await;
    let with = |change: fn(&mut AcceptEmailInvitationData)| {
        let mut data = registration(&invitation.token);
        change(&mut data);
        data
    };

    for (what, data) in [
        ("another address", with(|data| data.email = "other@example.test".to_string())),
        ("the address in capitals", with(|data| data.email = EMAIL.to_uppercase())),
        ("no first name", with(|data| data.first_name = "  ".to_string())),
        ("no last name", with(|data| data.last_name = String::new())),
        ("a long first name", with(|data| data.first_name = "a".repeat(51))),
        ("a long last name", with(|data| data.last_name = "a".repeat(51))),
        ("a short password", with(|data| data.password = "a".repeat(11))),
        ("a long password", with(|data| data.password = "a".repeat(1025))),
    ] {
        let refused = accept_email_invitation(&app.state, &data).await;

        assert_eq!(error_code(refused), "invalid-registration", "{what}");
        assert_eq!(state_of(&app, &invitation).await, pending(), "{what}");
    }
    assert_eq!(user_count(&app, EMAIL).await, 0);
    assert_eq!(user_count(&app, "other@example.test").await, 0);

    let at_the_limits = with(|data| {
        data.first_name = "a".repeat(50);
        data.last_name = "b".to_string();
        data.password = "a".repeat(12);
    });
    accept_email_invitation(&app.state, &at_the_limits).await.unwrap();
}

#[tokio::test]
async fn an_invitation_to_a_project_makes_the_new_user_a_collaborator_with_the_invited_roles() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = inviter(&app).await;
    let editor = role(&app, Some("project"), None, &["tasks:update"]).await;
    let reviewer = role(&app, Some("project"), Some(project_id), &["tasks:read"]).await;
    let invitation = invitation(&app, by, Some(project_id), &[editor, reviewer]).await;

    let user_id = accept(&app, &invitation).await.unwrap();

    assert!(is_collaborator(&app, project_id, user_id).await);
    let mut expected = vec![(editor, Some(project_id)), (reviewer, Some(project_id))];
    expected.sort();
    assert_eq!(roles_of(&app, user_id).await, expected);

    let may = |resources: Vec<Uuid>| {
        let state = &app.state;
        async move {
            has_permissions(user_id, &resources, &["tasks:update"], state)
                .await
                .unwrap()
        }
    };
    assert!(may(vec![project_id]).await);
    assert!(!may(vec![app.project().await]).await);
    assert!(!may(Vec::new()).await);
}

#[tokio::test]
async fn an_invitation_without_an_association_gives_its_roles_everywhere() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    let admin = role(&app, None, None, &["users:read"]).await;
    let invitation = invitation(&app, by, None, &[admin]).await;

    let user_id = accept(&app, &invitation).await.unwrap();

    assert_eq!(roles_of(&app, user_id).await, [(admin, None)]);
    assert!(has_permissions(user_id, &[], &["users:read"], &app.state).await.unwrap());
}

#[tokio::test]
async fn an_invitation_is_void_once_its_sender_may_no_longer_send_it() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let editor = role(&app, Some("project"), None, &["tasks:update"]).await;

    for lost in [
        "users:create",
        "projects:manage-collaborators",
        "users:grant-permissions",
    ] {
        let by = inviter(&app).await;
        let invitation = invitation(&app, by, Some(project_id), &[editor]).await;
        revoke(&app, by, lost).await;

        assert_eq!(error_code(accept(&app, &invitation).await), "invalid-invitation", "{lost}");
        assert_eq!(user_count(&app, EMAIL).await, 0, "{lost}");
        assert_eq!(state_of(&app, &invitation).await, pending(), "{lost}");

        grant(&app, by, lost, None).await;
        let user_id = accept(&app, &invitation).await.unwrap();
        Delete::new("users", &app.state)
            .filter(col("user_id").eq(user_id))
            .execute()
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_role_deleted_since_the_invitation_was_sent_is_skipped() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = inviter(&app).await;
    let editor = role(&app, Some("project"), None, &[]).await;
    let deleted = role(&app, Some("project"), None, &[]).await;
    let invitation = invitation(&app, by, Some(project_id), &[editor, deleted]).await;
    Delete::new("roles", &app.state)
        .filter(col("role_id").eq(deleted))
        .execute()
        .await
        .unwrap();

    let user_id = accept(&app, &invitation).await.unwrap();

    assert_eq!(roles_of(&app, user_id).await, [(editor, Some(project_id))]);
}

#[tokio::test]
async fn an_address_taken_since_the_invitation_was_sent_is_refused() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, None, &[]).await;
    Insert::new("users", &app.state)
        .set("email", EMAIL.to_string())
        .set("first_name", "Test".to_string())
        .set("last_name", "User".to_string())
        .entity_column("user_id")
        .execute()
        .await
        .unwrap();

    assert_eq!(error_code(accept(&app, &invitation).await), "registration-conflict");

    assert_eq!(user_count(&app, EMAIL).await, 1);
    assert_eq!(state_of(&app, &invitation).await, pending());
}

#[tokio::test]
async fn cancelling_takes_the_permissions_the_invitation_took_and_ends_its_token() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, Some(project_id), &[]).await;
    let other = app.user().await;
    let cancel = |user_id: Uuid| cancel_email_invitation(&app.state, invitation.id, user_id);

    grant(&app, other, "projects:manage-collaborators", Some(project_id)).await;
    assert_eq!(error_code(cancel(other).await), "insufficient-permissions");

    revoke(&app, other, "projects:manage-collaborators").await;
    grant(&app, other, "users:create", None).await;
    assert_eq!(error_code(cancel(other).await), "insufficient-permissions");
    assert_eq!(state_of(&app, &invitation).await, pending());

    grant(&app, other, "projects:manage-collaborators", Some(project_id)).await;
    cancel(other).await.unwrap();

    assert_eq!(state_of(&app, &invitation).await, None);
    assert_eq!(error_code(valid(&app, &invitation.token).await), "invalid-invitation");
    assert_eq!(error_code(accept(&app, &invitation).await), "invalid-invitation");
    assert_eq!(error_code(cancel(other).await), "invitation-not-found");

    let logged = Select::new("activity_log", &app.state)
        .columns(["log_action", "log_meta"])
        .filter(col("log_entity_id").eq(invitation.id))
        .fetch_all::<(String, Option<serde_json::Value>)>()
        .await
        .unwrap();
    assert_eq!(logged, [("cancel".to_string(), Some(json!({ "email": EMAIL })))]);
}

#[tokio::test]
async fn an_accepted_invitation_can_be_neither_cancelled_nor_sent_again() {
    let app = TestApp::new().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, None, &[]).await;
    let user_id = accept(&app, &invitation).await.unwrap();

    let cancelled = cancel_email_invitation(&app.state, invitation.id, by).await;
    assert_eq!(error_code(cancelled), "invitation-not-found");
    let resent = resend_email_invitation(&app.state, invitation.id, by).await;
    assert_eq!(error_code(resent), "invitation-not-found");

    assert_eq!(state_of(&app, &invitation).await, Some(("accepted".to_string(), Some(user_id))));
}

#[tokio::test]
async fn sending_again_takes_the_same_permissions_and_keeps_the_old_link_until_the_mail_is_out() {
    let app = TestApp::new().await;
    let project_id = app.project().await;
    let by = inviter(&app).await;
    let invitation = invitation(&app, by, Some(project_id), &[]).await;
    let other = app.user().await;
    let resend = |user_id: Uuid| resend_email_invitation(&app.state, invitation.id, user_id);
    expires_in(&app, &invitation, Duration::minutes(5)).await;

    grant(&app, other, "users:create", None).await;
    assert_eq!(error_code(resend(other).await), "insufficient-permissions");

    assert_eq!(error_code(resend(by).await), "mail-disabled");

    assert_eq!(valid(&app, &invitation.token).await.unwrap(), EMAIL);
    let (expires,) = Select::new("email_invitations", &app.state)
        .column("email_invitation_expires")
        .filter(col("email_invitation_id").eq(invitation.id))
        .fetch_one::<(DateTime<Utc>,)>()
        .await
        .unwrap();
    assert!(expires < Utc::now() + Duration::minutes(6));
}
