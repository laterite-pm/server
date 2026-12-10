// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! Requests to the internal API on a [`TestApp`], made as a signed-in user.

#![allow(dead_code)]

use actix_web::{http::StatusCode, test, web, App};
use laterite_api::internal_api_router;
use laterite_core::{
    actor::{Actor, SystemActor},
    database::token::init_auth_keys,
    entities::users::{grant_permissions, UserPermission},
    permissions::ALL_PERMISSIONS,
    storage::Storage,
    AppState,
};
use laterite_testing::TestApp;
use serde_json::Value;
use uuid::Uuid;

pub struct Api {
    pub app: TestApp,
    state: web::Data<AppState>,
}

impl Api {
    pub async fn new() -> Api {
        let app = TestApp::new().await;
        let config = app.state.config.clone();

        // The routes take their state as shared data, which a `TestApp` can't
        // hand out, so they get a second one on the same database and keys.
        let state = web::Data::new(AppState {
            auth_keys: init_auth_keys(&config.auth.key_file)
                .await
                .expect("the auth keys of the test app"),
            db_pool: app.state.db_pool.clone(),
            notification_events: app.state.notification_events.clone(),
            mailer: None,
            storage: Storage::from_config(&config.storage).expect("the storage of the test app"),
            config,
        });

        Api { app, state }
    }

    /// An access token for `user_id`.
    pub async fn token(&self, user_id: Uuid) -> String {
        self.app.sign_in(user_id).await.access_token
    }

    /// A new user holding every permission everywhere, and a token for them.
    pub async fn admin(&self) -> (Uuid, String) {
        let user_id = self.app.user().await;
        let everything: Vec<UserPermission> = ALL_PERMISSIONS
            .iter()
            .map(|permission| UserPermission {
                permission: permission.clone(),
            })
            .collect();

        grant_permissions(
            &self.app.state,
            &user_id,
            &everything,
            Actor::System(SystemActor::Cli),
            None,
        )
        .await
        .expect("every permission");

        (user_id, self.token(user_id).await)
    }

    pub async fn get(&self, token: &str, uri: &str) -> (StatusCode, Value) {
        self.send(test::TestRequest::get().uri(uri), token).await
    }

    pub async fn post(&self, token: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        self.send(test::TestRequest::post().uri(uri).set_json(body), token)
            .await
    }

    /// The status and the JSON body of the answer, `Null` when it has none.
    async fn send(&self, request: test::TestRequest, token: &str) -> (StatusCode, Value) {
        let service = test::init_service(
            App::new()
                .app_data(self.state.clone())
                .service(internal_api_router()),
        )
        .await;
        let request = request
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_request();

        let response = test::call_service(&service, request).await;
        let status = response.status();
        let body = test::read_body(response).await;

        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }
}

/// A value as it goes into a query string.
pub fn encoded(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b',' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}
