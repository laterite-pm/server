// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{Duration, Utc};
use laterite_core::{
    auth::{create_session, revoke_session, revoke_user_sessions},
    database::token::{validate_access_token, Tokens},
};
use laterite_testing::{error_code, TestApp, CLIENT_IP};
use uuid::Uuid;

/// Moves a session's `column` back in time, as if `age` had passed since.
async fn age_session(app: &TestApp, session_id: Uuid, column: &str, age: Duration) {
    sqlx::query(&format!(
        "UPDATE lt_sessions SET {column} = $1 WHERE session_id = $2"
    ))
    .bind(Utc::now() - age)
    .bind(session_id)
    .execute(&app.state.db_pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_new_session_gives_an_access_token_for_that_user_and_session() {
    let app = TestApp::new().await;
    let user_id = app.user().await;

    let tokens = create_session(&app.state, user_id).await.unwrap();

    assert_eq!(
        validate_access_token(&app.state, &tokens.access_token).unwrap(),
        user_id
    );

    let stored: Uuid =
        sqlx::query_scalar("SELECT session_id FROM lt_sessions WHERE session_user_id = $1")
            .bind(user_id)
            .fetch_one(&app.state.db_pool)
            .await
            .unwrap();

    assert_eq!(app.session_of(&tokens), stored);
}

#[tokio::test]
async fn only_a_hash_of_the_refresh_token_is_stored() {
    let app = TestApp::new().await;
    let user_id = app.user().await;

    let tokens = app.sign_in(user_id).await;

    let stored: String =
        sqlx::query_scalar("SELECT session_token_hash FROM lt_sessions WHERE session_user_id = $1")
            .bind(user_id)
            .fetch_one(&app.state.db_pool)
            .await
            .unwrap();

    assert_ne!(stored, tokens.refresh_token);
    assert_eq!(stored.len(), 64);
}

#[tokio::test]
async fn refreshing_replaces_the_refresh_token_and_keeps_the_session() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let tokens = app.sign_in(user_id).await;

    let refreshed = app.refresh(&tokens).await.unwrap();

    assert_ne!(refreshed.refresh_token, tokens.refresh_token);
    assert_eq!(app.session_of(&refreshed), app.session_of(&tokens));
    assert_eq!(
        validate_access_token(&app.state, &refreshed.access_token).unwrap(),
        user_id
    );
    assert_eq!(app.session_count(user_id).await, 1);

    // The new pair refreshes in turn.
    app.refresh(&refreshed).await.unwrap();
}

#[tokio::test]
async fn an_expired_access_token_still_refreshes_its_session() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let mut tokens = app.sign_in(user_id).await;

    tokens.access_token = app.expired_access_token(user_id, app.session_of(&tokens));

    assert_eq!(
        error_code(validate_access_token(&app.state, &tokens.access_token)),
        "expired-access-token"
    );
    app.refresh(&tokens).await.unwrap();
}

#[tokio::test]
async fn a_replaced_refresh_token_still_works_within_the_grace_period() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let tokens = app.sign_in(user_id).await;

    app.refresh(&tokens).await.unwrap();

    // A client that never received the first response asks again.
    let second = app.refresh(&tokens).await.unwrap();

    assert_eq!(app.session_count(user_id).await, 1);
    app.refresh(&second).await.unwrap();
}

#[tokio::test]
async fn a_replaced_refresh_token_used_after_the_grace_period_ends_the_session() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let tokens = app.sign_in(user_id).await;
    let session_id = app.session_of(&tokens);

    let refreshed = app.refresh(&tokens).await.unwrap();
    age_session(&app, session_id, "session_last_used", Duration::seconds(31)).await;

    assert_eq!(
        error_code(app.refresh(&tokens).await),
        "invalid-refresh-token"
    );
    assert_eq!(app.session_count(user_id).await, 0);

    // The thief and the owner are both signed out.
    assert_eq!(
        error_code(app.refresh(&refreshed).await),
        "invalid-refresh-token"
    );

    let recorded: Vec<(String, Option<Uuid>, Option<String>)> = sqlx::query_as(
        "SELECT risk_event_type, risk_event_user_id, risk_event_ip FROM lt_risk_events",
    )
    .fetch_all(&app.state.db_pool)
    .await
    .unwrap();

    assert_eq!(
        recorded,
        vec![(
            "refresh-token-reuse".to_string(),
            Some(user_id),
            Some(CLIENT_IP.to_string())
        )]
    );
}

#[tokio::test]
async fn an_idle_session_cannot_be_refreshed() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let tokens = app.sign_in(user_id).await;
    let session_id = app.session_of(&tokens);
    let idle_hours = i64::from(app.state.config.auth.session_idle_hours);

    age_session(
        &app,
        session_id,
        "session_last_used",
        Duration::hours(idle_hours) - Duration::minutes(1),
    )
    .await;
    let tokens = app.refresh(&tokens).await.unwrap();

    age_session(
        &app,
        session_id,
        "session_last_used",
        Duration::hours(idle_hours) + Duration::minutes(1),
    )
    .await;
    assert_eq!(
        error_code(app.refresh(&tokens).await),
        "invalid-refresh-token"
    );
}

#[tokio::test]
async fn a_session_past_its_maximum_age_cannot_be_refreshed_however_recently_used() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let tokens = app.sign_in(user_id).await;
    let session_id = app.session_of(&tokens);
    let max_days = i64::from(app.state.config.auth.session_max_days);

    age_session(
        &app,
        session_id,
        "session_created",
        Duration::days(max_days) - Duration::minutes(1),
    )
    .await;
    let tokens = app.refresh(&tokens).await.unwrap();

    age_session(
        &app,
        session_id,
        "session_created",
        Duration::days(max_days) + Duration::minutes(1),
    )
    .await;
    assert_eq!(
        error_code(app.refresh(&tokens).await),
        "invalid-refresh-token"
    );
}

#[tokio::test]
async fn an_access_token_from_another_session_of_the_same_user_is_rejected() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let laptop = app.sign_in(user_id).await;
    let phone = app.sign_in(user_id).await;

    let mixed = Tokens {
        access_token: phone.access_token.clone(),
        refresh_token: laptop.refresh_token.clone(),
    };

    assert_eq!(
        error_code(app.refresh(&mixed).await),
        "incompatible-access-refresh-token"
    );

    // The refusal doesn't use up either session.
    app.refresh(&laptop).await.unwrap();
    app.refresh(&phone).await.unwrap();
}

#[tokio::test]
async fn an_access_token_from_another_user_is_rejected() {
    let app = TestApp::new().await;
    let owner = app.sign_in(app.user().await).await;
    let other = app.sign_in(app.user().await).await;

    let mixed = Tokens {
        access_token: other.access_token,
        refresh_token: owner.refresh_token,
    };

    assert_eq!(
        error_code(app.refresh(&mixed).await),
        "incompatible-access-refresh-token"
    );
}

#[tokio::test]
async fn refreshing_needs_a_real_access_token() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let mut tokens = app.sign_in(user_id).await;

    tokens.access_token = "not.a.token".to_string();

    assert_eq!(
        error_code(app.refresh(&tokens).await),
        "invalid-access-token"
    );
}

#[tokio::test]
async fn an_unknown_refresh_token_is_rejected() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let mut tokens = app.sign_in(user_id).await;

    tokens.refresh_token = "0".repeat(64);

    assert_eq!(
        error_code(app.refresh(&tokens).await),
        "invalid-refresh-token"
    );
    assert_eq!(app.session_count(user_id).await, 1);
}

#[tokio::test]
async fn a_blocked_user_cannot_refresh() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let tokens = app.sign_in(user_id).await;

    sqlx::query("UPDATE lt_users SET user_status = 'blocked' WHERE user_id = $1")
        .bind(user_id)
        .execute(&app.state.db_pool)
        .await
        .unwrap();

    assert_eq!(error_code(app.refresh(&tokens).await), "user-blocked");
}

#[tokio::test]
async fn revoking_a_session_ends_only_that_session() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let laptop = app.sign_in(user_id).await;
    let phone = app.sign_in(user_id).await;

    revoke_session(&app.state, &laptop.refresh_token)
        .await
        .unwrap();

    assert_eq!(
        error_code(app.refresh(&laptop).await),
        "invalid-refresh-token"
    );
    app.refresh(&phone).await.unwrap();
}

#[tokio::test]
async fn revoking_an_unknown_refresh_token_is_not_an_error() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    app.sign_in(user_id).await;

    revoke_session(&app.state, &"0".repeat(64)).await.unwrap();

    assert_eq!(app.session_count(user_id).await, 1);
}

#[tokio::test]
async fn revoking_a_users_sessions_ends_all_of_them_and_no_one_elses() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let other_user_id = app.user().await;
    let laptop = app.sign_in(user_id).await;
    let phone = app.sign_in(user_id).await;
    let other = app.sign_in(other_user_id).await;

    revoke_user_sessions(&app.state.db_pool, &app.state, user_id)
        .await
        .unwrap();

    assert_eq!(
        error_code(app.refresh(&laptop).await),
        "invalid-refresh-token"
    );
    assert_eq!(
        error_code(app.refresh(&phone).await),
        "invalid-refresh-token"
    );
    app.refresh(&other).await.unwrap();
}

#[tokio::test]
async fn signing_in_removes_the_users_expired_sessions_and_no_one_elses() {
    let app = TestApp::new().await;
    let user_id = app.user().await;
    let other_user_id = app.user().await;
    let idle = app.sign_in(user_id).await;
    let too_old = app.sign_in(user_id).await;
    let live = app.sign_in(user_id).await;
    let other_idle = app.sign_in(other_user_id).await;

    for tokens in [&idle, &other_idle] {
        age_session(
            &app,
            app.session_of(tokens),
            "session_last_used",
            Duration::days(2),
        )
        .await;
    }
    age_session(
        &app,
        app.session_of(&too_old),
        "session_created",
        Duration::days(31),
    )
    .await;

    app.sign_in(user_id).await;

    assert_eq!(app.session_count(user_id).await, 2);
    assert_eq!(app.session_count(other_user_id).await, 1);
    app.refresh(&live).await.unwrap();
}
