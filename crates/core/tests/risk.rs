// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_core::{
    database::query::{col, Update},
    entities::projects::ensure_project_access,
    risk::{
        ensure_allowed, ensure_invite_allowed, score, RiskEvent, RiskEventType, RiskLevel,
        RiskScore, RiskSubject,
    },
    utils::error::LateriteError,
};
use laterite_testing::{error_code, TestApp};
use uuid::Uuid;

/// Records `count` events of the type for the user, each on `resource` when it has one.
async fn record(
    app: &TestApp,
    user_id: Uuid,
    event_type: RiskEventType,
    count: usize,
    resource: Option<Uuid>,
) {
    for _ in 0..count {
        RiskEvent {
            event_type,
            user_id: Some(user_id),
            ip: None,
            resource_id: resource,
            meta: None,
        }
        .record(&app.state)
        .await;
    }
}

async fn score_of(app: &TestApp, user_id: Uuid) -> RiskScore {
    score(&app.state, RiskSubject::User(user_id)).await.unwrap()
}

/// Moves the user's events to before the window.
async fn age_events(app: &TestApp, user_id: Uuid) {
    Update::new("risk_events", &app.state)
        .set_raw("risk_event_date", "NOW() - INTERVAL '2 hours'")
        .filter(col("risk_event_user_id").eq(user_id))
        .execute()
        .await
        .unwrap();
}

/// Has the user refused on that many projects, each a different one, the way
/// a request for a project is refused.
async fn refuse_on_projects(app: &TestApp, user_id: Uuid, projects: usize) {
    for _ in 0..projects {
        let refused = ensure_project_access(&app.state, Uuid::new_v4(), user_id).await;

        assert_eq!(error_code(refused), "insufficient-permissions");
    }
}

/// Asks to send `invites` more invites, as the handlers do before sending.
async fn invite(app: &TestApp, user_id: Uuid, invites: usize) -> Result<(), LateriteError> {
    ensure_invite_allowed(&app.state, user_id, invites).await
}

/// What each event type added, sorted by type: the type, the count it was scored on and its score.
fn added(score: &RiskScore) -> Vec<(RiskEventType, i64, i32)> {
    let mut added: Vec<_> = score
        .contributions
        .iter()
        .map(|contribution| {
            (
                contribution.event_type,
                contribution.count,
                contribution.score,
            )
        })
        .collect();

    added.sort_by_cached_key(|(event_type, _, _)| event_type.as_str().to_string());

    added
}

#[tokio::test]
async fn the_database_counts_distinct_resources_and_events_without_one() {
    let app = TestApp::new().await;
    let user_id = app.user().await;

    record(
        &app,
        user_id,
        RiskEventType::AccessDenied,
        5,
        Some(Uuid::new_v4()),
    )
    .await;

    assert_eq!(
        added(&score_of(&app, user_id).await),
        [(RiskEventType::AccessDenied, 1, 5)]
    );

    record(
        &app,
        user_id,
        RiskEventType::AccessDenied,
        2,
        Some(Uuid::new_v4()),
    )
    .await;
    record(&app, user_id, RiskEventType::AccessDenied, 3, None).await;

    // Two resources, and at most one for the events without one.
    assert_eq!(
        added(&score_of(&app, user_id).await),
        [(RiskEventType::AccessDenied, 3, 15)]
    );
}

#[tokio::test]
async fn shadow_mode_lets_a_blocked_subject_through() {
    let mut app = TestApp::new().await;
    app.state.config.risk.flag_threshold = 10;
    app.state.config.risk.block_threshold = 20;
    app.state.config.risk.enforce = false;
    let user_id = app.user().await;

    record(&app, user_id, RiskEventType::FailedSignIn, 2, None).await;

    assert_eq!(score_of(&app, user_id).await.level, RiskLevel::Blocked);
    ensure_allowed(&app.state, RiskSubject::User(user_id))
        .await
        .unwrap();

    app.state.config.risk.enforce = true;

    let refused = ensure_allowed(&app.state, RiskSubject::User(user_id)).await;

    assert_eq!(error_code(refused), "risk-blocked");
}

#[tokio::test]
async fn only_a_users_own_events_count_for_it() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let other_id = app.user().await;

    record(&app, other_id, RiskEventType::FailedSignIn, 20, None).await;

    let clean = score_of(&app, user_id).await;

    assert_eq!(clean.total, 0);
    assert_eq!(clean.level, RiskLevel::Normal);
}

#[tokio::test]
async fn events_from_before_the_window_are_left_out() {
    let app = TestApp::new().await;
    let user_id = app.user().await;

    record(&app, user_id, RiskEventType::FailedSignIn, 2, None).await;

    assert_eq!(score_of(&app, user_id).await.total, 20);

    age_events(&app, user_id).await;

    assert_eq!(score_of(&app, user_id).await.total, 0);
}

#[tokio::test]
async fn a_user_refused_on_too_many_different_resources_can_no_longer_refresh() {
    let mut app = TestApp::new().await;
    app.state.config.risk.enforce = true;
    app.state.config.risk.max_denied_resources = 3;
    let user_id = app.user().await;
    let tokens = app.sign_in(user_id).await;

    refuse_on_projects(&app, user_id, 2).await;

    let tokens = app.refresh(&tokens).await.unwrap();

    refuse_on_projects(&app, user_id, 1).await;

    assert_eq!(error_code(app.refresh(&tokens).await), "risk-blocked");
}

#[tokio::test]
async fn the_block_lifts_with_the_session_intact_once_the_refusals_leave_the_window() {
    let mut app = TestApp::new().await;
    app.state.config.risk.enforce = true;
    app.state.config.risk.max_denied_resources = 3;
    let user_id = app.user().await;
    let tokens = app.sign_in(user_id).await;

    refuse_on_projects(&app, user_id, 3).await;

    assert_eq!(error_code(app.refresh(&tokens).await), "risk-blocked");

    age_events(&app, user_id).await;

    app.refresh(&tokens).await.unwrap();
}

#[tokio::test]
async fn a_user_can_send_no_more_invites_than_the_limit_within_the_window() {
    let mut app = TestApp::new().await;
    app.state.config.risk.enforce = true;
    app.state.config.risk.max_invites = 3;
    let user_id = app.user().await;

    record(&app, user_id, RiskEventType::InviteSent, 2, None).await;

    invite(&app, user_id, 1).await.unwrap();

    record(&app, user_id, RiskEventType::InviteSent, 1, None).await;

    assert_eq!(error_code(invite(&app, user_id, 1).await), "risk-blocked");
}

#[tokio::test]
async fn a_batch_of_invites_counts_in_full() {
    let mut app = TestApp::new().await;
    app.state.config.risk.enforce = true;
    app.state.config.risk.max_invites = 3;
    let user_id = app.user().await;

    record(&app, user_id, RiskEventType::InviteSent, 1, None).await;

    invite(&app, user_id, 2).await.unwrap();
    assert_eq!(error_code(invite(&app, user_id, 3).await), "risk-blocked");
}

#[tokio::test]
async fn the_invite_limit_refuses_invites_and_nothing_else() {
    let mut app = TestApp::new().await;
    app.state.config.risk.enforce = true;
    app.state.config.risk.max_invites = 3;
    let user_id = app.user().await;
    let tokens = app.sign_in(user_id).await;

    record(&app, user_id, RiskEventType::InviteSent, 3, None).await;

    assert_eq!(error_code(invite(&app, user_id, 1).await), "risk-blocked");
    app.refresh(&tokens).await.unwrap();
}

#[tokio::test]
async fn in_shadow_mode_the_invite_limit_lets_invites_through() {
    let mut app = TestApp::new().await;
    app.state.config.risk.enforce = false;
    app.state.config.risk.max_invites = 3;
    let user_id = app.user().await;

    record(&app, user_id, RiskEventType::InviteSent, 5, None).await;

    invite(&app, user_id, 1).await.unwrap();
}

#[tokio::test]
async fn only_a_users_own_invites_within_the_window_count_towards_the_limit() {
    let mut app = TestApp::new().await;
    app.state.config.risk.enforce = true;
    app.state.config.risk.max_invites = 3;
    let user_id = app.user().await;
    let other_id = app.user().await;

    record(&app, other_id, RiskEventType::InviteSent, 3, None).await;
    record(&app, user_id, RiskEventType::Upload, 3, None).await;

    invite(&app, user_id, 3).await.unwrap();

    record(&app, user_id, RiskEventType::InviteSent, 3, None).await;
    age_events(&app, user_id).await;

    invite(&app, user_id, 3).await.unwrap();
}

#[tokio::test]
async fn a_blocked_user_cannot_send_invites_either() {
    let mut app = TestApp::new().await;
    app.state.config.risk.enforce = true;
    app.state.config.risk.flag_threshold = 10;
    app.state.config.risk.block_threshold = 20;
    let user_id = app.user().await;

    record(&app, user_id, RiskEventType::FailedSignIn, 2, None).await;

    assert_eq!(error_code(invite(&app, user_id, 1).await), "risk-blocked");
}
