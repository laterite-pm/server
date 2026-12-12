// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! HTTP-specific authentication helpers.
//!
//! These bridge actix's `HttpRequest` to the framework-agnostic token
//! validation in `laterite_core::database::token`.

use std::future::{ready, Ready};
use std::ops::Deref;

use actix_web::{dev::Payload, http::StatusCode, web::Data, FromRequest, HttpRequest};
use uuid::Uuid;

use laterite_core::database::token::validate_access_token;
use laterite_core::utils::error::LateriteError;
use laterite_core::AppState;

use crate::error::LateriteApiError;

/// The signed-in user of the request, taken from the access token in the
/// headers. Answers 401 when there is no valid token.
pub struct UserId(Uuid);

impl Deref for UserId {
    type Target = Uuid;

    fn deref(&self) -> &Uuid {
        &self.0
    }
}

impl FromRequest for UserId {
    type Error = LateriteApiError;
    type Future = Ready<Result<Self, Self::Error>>;

    fn from_request(req: &HttpRequest, _: &mut Payload) -> Self::Future {
        let user_id = match req.app_data::<Data<AppState>>() {
            Some(state) => get_user_id(state, req),
            None => Err(LateriteApiError::with_status(
                StatusCode::INTERNAL_SERVER_ERROR,
                LateriteError {
                    message: "The application state is missing from the request".to_string(),
                    error: "missing-app-state".to_string(),
                },
            )),
        };

        ready(user_id.map(UserId))
    }
}

/// Extracts the user ID from the request headers by validating the access token.
pub fn get_user_id(app_data: &AppState, req: &HttpRequest) -> Result<Uuid, LateriteApiError> {
    let token = get_auth_token_from_headers(req).map_err(LateriteApiError::unauthorized)?;

    get_user_id_from_token(app_data, &token)
}

pub fn get_user_id_from_token(app_data: &AppState, token: &str) -> Result<Uuid, LateriteApiError> {
    validate_access_token(app_data, token).map_err(LateriteApiError::unauthorized)
}

/// Extracts the bearer token from the request's `Authorization` header.
pub fn get_auth_token_from_headers(req: &HttpRequest) -> Result<String, LateriteError> {
    let token = match req.headers().get("Authorization") {
        Some(t) => match t.to_str() {
            Ok(to) => {
                let token_parts = to.split(" ").collect::<Vec<&str>>();

                if token_parts.len() != 2 {
                    return Err(LateriteError {
                        error: "malformed-authorization-header".to_string(),
                        message: "Malformed Authorization header: Expected 'Bearer <token>"
                            .to_string(),
                    });
                }

                token_parts[1]
            }
            Err(_) => {
                return Err(LateriteError {
                    error: "invalid-authorization-header".to_string(),
                    message: "Invalid Authorization header".to_string(),
                });
            }
        },
        None => {
            return Err(LateriteError {
                error: "missing-authorization-header".to_string(),
                message: "Missing Authorization header".to_string(),
            });
        }
    };

    Ok(token.to_string())
}

pub struct ClientOrigin {
    pub ip: Option<String>,
    pub country: Option<String>,
}

pub fn client_origin(app_data: &AppState, req: &HttpRequest) -> ClientOrigin {
    let ip = {
        let connection_info = req.connection_info();

        if app_data.config.risk.trust_forwarded_headers {
            connection_info.realip_remote_addr()
        } else {
            connection_info.peer_addr()
        }
        // Forwarded headers are client-controlled text; keep it within the column.
        .map(|ip| ip.chars().take(45).collect::<String>())
    };

    let country = app_data
        .config
        .risk
        .country_header
        .as_ref()
        .and_then(|header| req.headers().get(header))
        .and_then(|value| value.to_str().ok())
        .filter(|country| country.len() == 2 && country.chars().all(|c| c.is_ascii_alphabetic()))
        .map(str::to_ascii_uppercase);

    ClientOrigin { ip, country }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::body::to_bytes;
    use actix_web::http::{header::HeaderValue, StatusCode};
    use actix_web::test::{self, TestRequest};
    use actix_web::{HttpResponse, ResponseError};
    use laterite_core::{
        config::Config,
        database::token::create_access_token,
        storage::Storage,
        utils::error::LateriteError,
    };
    use serde_json::{json, Value};
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

    /// Application state that never reaches a database: the pool only connects
    /// when a query runs.
    async fn state(configure: impl FnOnce(&mut Config)) -> AppState {
        let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());

        let mut config = Config::default();
        config.storage.location = directory.join("storage");
        config.auth.key_file = directory.join("auth_keys.der");
        configure(&mut config);

        let db_pool = PgPoolOptions::new().connect_lazy_with(
            PgConnectOptions::new()
                .host("localhost")
                .username("postgres")
                .database("laterite_test"),
        );

        let storage = Storage::from_config(&config.storage).unwrap();

        AppState {
            auth_keys: laterite_core::database::token::init_auth_keys(&config.auth.key_file)
                .await
                .unwrap(),
            db_pool,
            config,
            notification_events: tokio::sync::broadcast::channel(16).0,
            mailer: None,
            storage,
        }
    }

    fn with_country_header(config: &mut Config) {
        config.risk.country_header = Some("CF-IPCountry".to_string());
    }

    fn trusting_forwarded_headers(config: &mut Config) {
        config.risk.trust_forwarded_headers = true;
    }

    /// A request from `203.0.113.7`, which also sent `198.51.100.9` in
    /// `X-Forwarded-For`.
    fn forwarded_request() -> HttpRequest {
        TestRequest::default()
            .peer_addr("203.0.113.7:41234".parse().unwrap())
            .insert_header(("X-Forwarded-For", "198.51.100.9"))
            .to_http_request()
    }

    fn error_code(result: Result<String, LateriteError>) -> String {
        match result {
            Ok(token) => panic!("expected an error, got a token: {token}"),
            Err(e) => e.error,
        }
    }

    /// The JSON body of an error response.
    async fn body(response: HttpResponse) -> Value {
        let bytes = to_bytes(response.into_body()).await.unwrap();

        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn the_bearer_token_is_read_from_the_authorization_header() {
        // The scheme isn't checked, only that there are two parts.
        for header in ["Bearer a.b.c", "bearer a.b.c", "Basic a.b.c"] {
            let request = TestRequest::default()
                .insert_header(("Authorization", header))
                .to_http_request();

            assert_eq!(
                get_auth_token_from_headers(&request).unwrap(),
                "a.b.c",
                "{header}"
            );
        }
    }

    #[tokio::test]
    async fn a_malformed_authorization_header_is_rejected() {
        for header in ["", "Bearer", "Bearer a b"] {
            let request = TestRequest::default()
                .insert_header(("Authorization", header))
                .to_http_request();

            assert_eq!(
                error_code(get_auth_token_from_headers(&request)),
                "malformed-authorization-header",
                "{header:?}"
            );
        }
    }

    #[tokio::test]
    async fn the_token_is_whatever_follows_the_first_space() {
        // Written as the code behaves today. `Bearer ` gives an empty token,
        // which only fails later, when it is validated.
        let cases = [("Bearer ", ""), (" a.b.c", "a.b.c")];

        for (header, expected) in cases {
            let request = TestRequest::default()
                .insert_header(("Authorization", header))
                .to_http_request();

            assert_eq!(
                get_auth_token_from_headers(&request).unwrap(),
                expected,
                "{header:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_missing_authorization_header_is_rejected() {
        let request = TestRequest::default().to_http_request();

        assert_eq!(
            error_code(get_auth_token_from_headers(&request)),
            "missing-authorization-header"
        );
    }

    #[tokio::test]
    async fn a_non_text_authorization_header_is_rejected() {
        let header = HeaderValue::from_bytes(b"Bearer \xff").unwrap();
        let request = TestRequest::default()
            .insert_header(("Authorization", header))
            .to_http_request();

        assert_eq!(
            error_code(get_auth_token_from_headers(&request)),
            "invalid-authorization-header"
        );
    }

    #[tokio::test]
    async fn the_client_address_is_the_peer_address_by_default() {
        let state = state(|_| {}).await;

        let origin = client_origin(&state, &forwarded_request());

        assert_eq!(origin.ip.as_deref(), Some("203.0.113.7"));
        assert_eq!(origin.country, None);
    }

    #[tokio::test]
    async fn a_forwarded_address_is_only_used_when_forwarded_headers_are_trusted() {
        let trusted = state(trusting_forwarded_headers).await;

        assert_eq!(
            client_origin(&trusted, &forwarded_request()).ip.as_deref(),
            Some("198.51.100.9")
        );
    }

    #[tokio::test]
    async fn a_forwarded_address_is_cut_to_45_characters() {
        let state = state(trusting_forwarded_headers).await;
        let request = TestRequest::default()
            .peer_addr("203.0.113.7:41234".parse().unwrap())
            .insert_header(("X-Forwarded-For", "x".repeat(60)))
            .to_http_request();

        assert_eq!(
            client_origin(&state, &request).ip.as_deref(),
            Some("x".repeat(45).as_str())
        );
    }

    #[tokio::test]
    async fn a_request_without_an_address_has_no_client_address() {
        let state = state(|_| {}).await;
        let request = TestRequest::default().to_http_request();

        assert_eq!(client_origin(&state, &request).ip, None);
    }

    #[tokio::test]
    async fn the_country_comes_from_the_configured_header_and_is_upper_cased() {
        let state = state(with_country_header).await;
        let request = TestRequest::default()
            .insert_header(("CF-IPCountry", "nl"))
            .to_http_request();

        assert_eq!(
            client_origin(&state, &request).country.as_deref(),
            Some("NL")
        );
    }

    #[tokio::test]
    async fn a_country_that_is_not_two_letters_is_ignored() {
        let state = state(with_country_header).await;

        for country in ["NLD", "N1", "", "n", "12"] {
            let request = TestRequest::default()
                .insert_header(("CF-IPCountry", country))
                .to_http_request();

            assert_eq!(
                client_origin(&state, &request).country,
                None,
                "{country:?}"
            );
        }
    }

    #[tokio::test]
    async fn no_country_header_configured_means_no_country() {
        let state = state(|_| {}).await;
        let request = TestRequest::default()
            .insert_header(("CF-IPCountry", "NL"))
            .to_http_request();

        assert_eq!(client_origin(&state, &request).country, None);
    }

    #[tokio::test]
    async fn get_user_id_returns_the_user_of_a_valid_token() {
        let state = state(|_| {}).await;
        let user_id = Uuid::new_v4();
        let token = create_access_token(
            &user_id.to_string(),
            Uuid::new_v4(),
            &state.auth_keys.encoding_key,
        )
        .unwrap();
        let request = TestRequest::default()
            .insert_header(("Authorization", format!("Bearer {token}")))
            .to_http_request();

        assert_eq!(get_user_id(&state, &request).unwrap(), user_id);
    }

    #[tokio::test]
    async fn without_a_header_get_user_id_answers_401_with_the_reason() {
        let state = state(|_| {}).await;
        let request = TestRequest::default().to_http_request();
        let response = get_user_id(&state, &request).unwrap_err().error_response();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            body(response).await,
            json!({
                "error": "missing-authorization-header",
                "message": "Missing Authorization header",
            })
        );
    }

    #[tokio::test]
    async fn with_a_token_that_is_no_token_get_user_id_answers_401_with_the_reason() {
        let state = state(|_| {}).await;
        let request = TestRequest::default()
            .insert_header(("Authorization", "Bearer not.a.token"))
            .to_http_request();
        let response = get_user_id(&state, &request).unwrap_err().error_response();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            body(response).await,
            json!({
                "error": "invalid-access-token",
                "message": "Invalid access token",
            })
        );
    }
}
