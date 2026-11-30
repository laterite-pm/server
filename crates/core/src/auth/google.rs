// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::time::{Duration, Instant};

use jsonwebtoken::{decode, decode_header, jwk::JwkSet, Algorithm, DecodingKey, Validation};
use log::error;
use reqwest::Url;
use serde::Deserialize;
use tokio::sync::RwLock;

use super::sso::SsoIdentity;
use crate::{utils::error::LateriteError, AppState};

const GOOGLE_AUTHORIZE_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_KEYS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
const GOOGLE_KEYS_TTL: Duration = Duration::from_secs(60 * 60);
const GOOGLE_KEYS_MIN_REFETCH: Duration = Duration::from_secs(60);

static GOOGLE_KEYS: RwLock<Option<(Instant, JwkSet)>> = RwLock::const_new(None);

#[derive(Deserialize)]
struct GoogleClaims {
    sub: String,
    email: String,
    #[serde(default)]
    email_verified: bool,
    given_name: Option<String>,
    family_name: Option<String>,
    picture: Option<String>,
    /// The Workspace domain of the account. Absent on consumer Google accounts.
    hd: Option<String>,
}

#[derive(Deserialize)]
struct GoogleTokenResponse {
    id_token: String,
}

async fn google_key(key_id: &str) -> Result<DecodingKey, LateriteError> {
    if let Some((fetched, keys)) = GOOGLE_KEYS.read().await.as_ref() {
        if fetched.elapsed() < GOOGLE_KEYS_TTL {
            if let Some(key) = keys.find(key_id) {
                return Ok(DecodingKey::from_jwk(key)?);
            }
        }

        if fetched.elapsed() < GOOGLE_KEYS_MIN_REFETCH {
            return Err(LateriteError {
                message: "The Google sign-in token is invalid.".to_string(),
                error: "invalid-google-token".to_string(),
            });
        }
    }

    let response = reqwest::Client::new()
        .get(GOOGLE_KEYS_URL)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .and_then(|response| response.error_for_status());

    let keys = match response {
        Ok(response) => response.json::<JwkSet>().await,
        Err(e) => Err(e),
    }
    .map_err(|e| {
        error!("Failed to fetch Google's signing keys: {e}");

        LateriteError {
            message: "Google sign-in is temporarily unavailable.".to_string(),
            error: "google-keys-unavailable".to_string(),
        }
    })?;

    let key = keys.find(key_id).map(DecodingKey::from_jwk);
    *GOOGLE_KEYS.write().await = Some((Instant::now(), keys));

    match key {
        Some(key) => Ok(key?),
        None => Err(LateriteError {
            message: "The Google sign-in token is invalid.".to_string(),
            error: "invalid-google-token".to_string(),
        }),
    }
}

async fn verify_google_id_token(
    state: &AppState,
    id_token: &str,
) -> Result<SsoIdentity, LateriteError> {
    let config = &state.config.auth.google;

    let Some((client_id, _)) = config.credentials() else {
        return Err(LateriteError {
            message: "Google sign-in is not enabled on this Laterite server.".to_string(),
            error: "sso-disabled".to_string(),
        });
    };

    let Some(key_id) = decode_header(id_token).ok().and_then(|header| header.kid) else {
        return Err(LateriteError {
            message: "The Google sign-in token is invalid.".to_string(),
            error: "invalid-google-token".to_string(),
        });
    };

    let key = google_key(&key_id).await?;

    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_audience(&[client_id]);
    validation.set_issuer(&["https://accounts.google.com", "accounts.google.com"]);

    let claims = match decode::<GoogleClaims>(id_token, &key, &validation) {
        Ok(token) => token.claims,
        Err(e) => {
            error!("Google ID token rejected: {e}");

            return Err(LateriteError {
                message: "The Google sign-in token is invalid.".to_string(),
                error: "invalid-google-token".to_string(),
            });
        }
    };

    if !claims.email_verified {
        return Err(LateriteError {
            message: "This Google account's email address is not verified.".to_string(),
            error: "google-email-unverified".to_string(),
        });
    }

    let email = claims.email.to_lowercase();

    // A consumer Google account can be registered on an address of an allowed
    // domain, so the email alone doesn't prove Workspace membership.
    let workspace_allowed = claims.hd.as_ref().is_some_and(|hd| {
        config
            .allowed_domains
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(hd))
    });

    if !config.applies_to(&email) || !workspace_allowed {
        return Err(LateriteError {
            message: format!("Google sign-in is not available for '{email}'."),
            error: "google-domain-not-allowed".to_string(),
        });
    }

    Ok(SsoIdentity {
        subject: claims.sub,
        email,
        first_name: claims.given_name,
        last_name: claims.family_name,
        // Google reports a 96px picture. The size is part of the URL.
        picture: claims.picture.map(|picture| match picture.strip_suffix("=s96-c") {
            Some(base) => format!("{base}=s400-c"),
            None => picture,
        }),
    })
}

pub(super) fn authorize_url(
    state: &AppState,
    redirect_uri: &str,
    state_token: &str,
) -> Result<String, LateriteError> {
    let config = &state.config.auth.google;

    let Some((client_id, _)) = config.credentials() else {
        return Err(LateriteError {
            message: "Google sign-in is not enabled on this Laterite server.".to_string(),
            error: "sso-disabled".to_string(),
        });
    };

    // Google takes a single domain. With several, "*" still limits the picker to Workspace accounts.
    let hosted_domain = match config.allowed_domains.as_slice() {
        [domain] => domain.as_str(),
        _ => "*",
    };

    let url = Url::parse_with_params(
        GOOGLE_AUTHORIZE_URL,
        [
            ("client_id", client_id),
            ("redirect_uri", redirect_uri),
            ("response_type", "code"),
            ("scope", "openid email profile"),
            ("state", state_token),
            ("hd", hosted_domain),
            ("prompt", "select_account"),
        ],
    )
    .map_err(|e| LateriteError {
        message: format!("Failed to build the Google sign-in URL: {e}"),
        error: "sso-url-error".to_string(),
    })?;

    Ok(url.into())
}

pub(super) async fn fetch_identity(
    state: &AppState,
    code: &str,
    redirect_uri: &str,
) -> Result<SsoIdentity, LateriteError> {
    let Some((client_id, client_secret)) = state.config.auth.google.credentials() else {
        return Err(LateriteError {
            message: "Google sign-in is not enabled on this Laterite server.".to_string(),
            error: "sso-disabled".to_string(),
        });
    };

    let response = reqwest::Client::new()
        .post(GOOGLE_TOKEN_URL)
        .timeout(Duration::from_secs(10))
        .form(&[
            ("code", code),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("redirect_uri", redirect_uri),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await
        .and_then(|response| response.error_for_status());

    let tokens = match response {
        Ok(response) => response.json::<GoogleTokenResponse>().await,
        Err(e) => Err(e),
    }
    .map_err(|e| {
        error!("Google rejected the authorization code: {e}");

        LateriteError {
            message: "Google sign-in failed.".to_string(),
            error: "sso-exchange-failed".to_string(),
        }
    })?;

    verify_google_id_token(state, &tokens.id_token).await
}
