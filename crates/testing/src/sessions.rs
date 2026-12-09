// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Signing in and refreshing on a [`TestApp`](crate::TestApp), for tests of
//! anything that needs a user with a session.

use chrono::{Duration, Utc};
use jsonwebtoken::{encode, Algorithm, Header};
use laterite_core::{
    auth::{create_session, refresh_session},
    database::token::{access_token_session_id, Tokens},
};
use serde::Serialize;
use uuid::Uuid;

use crate::TestApp;

/// The client address every refresh is made from.
pub const CLIENT_IP: &str = "203.0.113.7";

impl TestApp {
    /// Signs `user_id` in. Returns both tokens.
    pub async fn sign_in(&self, user_id: Uuid) -> Tokens {
        create_session(&self.state, user_id)
            .await
            .expect("a session")
    }

    /// Refreshes `tokens`, as a client does when its access token runs out.
    pub async fn refresh(
        &self,
        tokens: &Tokens,
    ) -> Result<Tokens, laterite_core::utils::error::LateriteError> {
        refresh_session(
            &self.state,
            &tokens.refresh_token,
            &tokens.access_token,
            Some(CLIENT_IP.to_string()),
        )
        .await
    }

    /// The session `tokens` were issued in.
    pub fn session_of(&self, tokens: &Tokens) -> Uuid {
        access_token_session_id(&tokens.access_token, &self.state.auth_keys.decoding_key)
            .expect("an access token")
    }

    /// How many sessions `user_id` has.
    pub async fn session_count(&self, user_id: Uuid) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM lt_sessions WHERE session_user_id = $1")
            .bind(user_id)
            .fetch_one(&self.state.db_pool)
            .await
            .expect("the session count")
    }

    /// An access token for `session_id`, signed like the server signs one,
    /// that expired an hour ago.
    pub fn expired_access_token(&self, user_id: Uuid, session_id: Uuid) -> String {
        #[derive(Serialize)]
        struct Claims {
            sub: String,
            sid: String,
            exp: i64,
            typ: String,
        }

        encode(
            &Header::new(Algorithm::EdDSA),
            &Claims {
                sub: user_id.to_string(),
                sid: session_id.to_string(),
                exp: (Utc::now() - Duration::hours(1)).timestamp(),
                typ: "access".to_string(),
            },
            &self.state.auth_keys.encoding_key,
        )
        .expect("a signed token")
    }
}

/// The error code of `result`. Panics when `result` is `Ok`.
pub fn error_code<T>(
    result: Result<T, laterite_core::utils::error::LateriteError>,
) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(e) => e.error,
    }
}
