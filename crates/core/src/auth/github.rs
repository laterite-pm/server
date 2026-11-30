// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::time::Duration;

use log::error;
use reqwest::Url;
use serde::{de::DeserializeOwned, Deserialize};

use super::sso::SsoIdentity;
use crate::{utils::error::LateriteError, AppState};

const GITHUB_AUTHORIZE_URL: &str = "https://github.com/login/oauth/authorize";
const GITHUB_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const GITHUB_USER_URL: &str = "https://api.github.com/user";
const GITHUB_EMAILS_URL: &str = "https://api.github.com/user/emails";

#[derive(Deserialize)]
struct GithubTokenResponse {
    access_token: String,
}

#[derive(Deserialize)]
struct GithubUser {
    id: u64,
    login: String,
    name: Option<String>,
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct GithubEmail {
    email: String,
    primary: bool,
    verified: bool,
}

pub(super) fn authorize_url(
    state: &AppState,
    redirect_uri: &str,
    state_token: &str,
) -> Result<String, LateriteError> {
    let Some((client_id, _)) = state.config.auth.github.credentials() else {
        return Err(LateriteError {
            message: "GitHub sign-in is not enabled on this Laterite server.".to_string(),
            error: "sso-disabled".to_string(),
        });
    };

    let url = Url::parse_with_params(
        GITHUB_AUTHORIZE_URL,
        [
            ("client_id", client_id),
            ("redirect_uri", redirect_uri),
            ("scope", "read:user user:email"),
            ("state", state_token),
        ],
    )
    .map_err(|e| LateriteError {
        message: format!("Failed to build the GitHub sign-in URL: {e}"),
        error: "sso-url-error".to_string(),
    })?;

    Ok(url.into())
}

async fn github_get<T: DeserializeOwned>(url: &str, access_token: &str) -> Result<T, LateriteError> {
    let response = reqwest::Client::new()
        .get(url)
        .timeout(Duration::from_secs(10))
        .bearer_auth(access_token)
        .header("Accept", "application/vnd.github+json")
        // GitHub rejects API requests without a user agent.
        .header("User-Agent", "laterite-server")
        .send()
        .await
        .and_then(|response| response.error_for_status());

    match response {
        Ok(response) => response.json::<T>().await,
        Err(e) => Err(e),
    }
    .map_err(|e| {
        error!("GitHub request to {url} failed: {e}");

        LateriteError {
            message: "GitHub sign-in failed.".to_string(),
            error: "sso-exchange-failed".to_string(),
        }
    })
}

pub(super) async fn fetch_identity(
    state: &AppState,
    code: &str,
    redirect_uri: &str,
) -> Result<SsoIdentity, LateriteError> {
    let Some((client_id, client_secret)) = state.config.auth.github.credentials() else {
        return Err(LateriteError {
            message: "GitHub sign-in is not enabled on this Laterite server.".to_string(),
            error: "sso-disabled".to_string(),
        });
    };

    let response = reqwest::Client::new()
        .post(GITHUB_TOKEN_URL)
        .timeout(Duration::from_secs(10))
        .header("Accept", "application/json")
        .form(&[
            ("code", code),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("redirect_uri", redirect_uri),
        ])
        .send()
        .await
        .and_then(|response| response.error_for_status());

    // GitHub answers a rejected code with status 200 and an error body, which fails to parse here.
    let tokens = match response {
        Ok(response) => response.json::<GithubTokenResponse>().await,
        Err(e) => Err(e),
    }
    .map_err(|e| {
        error!("GitHub rejected the authorization code: {e}");

        LateriteError {
            message: "GitHub sign-in failed.".to_string(),
            error: "sso-exchange-failed".to_string(),
        }
    })?;

    let user = github_get::<GithubUser>(GITHUB_USER_URL, &tokens.access_token).await?;
    let emails = github_get::<Vec<GithubEmail>>(GITHUB_EMAILS_URL, &tokens.access_token).await?;

    // The primary address when it is verified, otherwise any verified one.
    let email = emails
        .iter()
        .filter(|email| email.verified)
        .max_by_key(|email| email.primary)
        .map(|email| email.email.to_lowercase());

    let Some(email) = email else {
        return Err(LateriteError {
            message: "This GitHub account has no verified email address.".to_string(),
            error: "github-email-unverified".to_string(),
        });
    };

    let name = user.name.as_deref().map(str::trim).filter(|name| !name.is_empty());
    let (first_name, last_name) = match name.and_then(|name| name.split_once(char::is_whitespace)) {
        Some((first_name, last_name)) => (first_name.to_string(), Some(last_name.trim().to_string())),
        None => (name.unwrap_or(&user.login).to_string(), None),
    };

    Ok(SsoIdentity {
        subject: user.id.to_string(),
        email,
        first_name: Some(first_name),
        last_name,
        picture: user.avatar_url,
    })
}
