// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, Algorithm, Header, Validation};
use log::warn;
use reqwest::Url;
use ring::digest::{digest, SHA256};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use uuid::Uuid;

use super::{create_session, github, google};
use crate::{
    database::{
        query::{col, Insert, Select, Update},
        token::Tokens,
    },
    entities::settings::apply_default_theme,
    mail::app_url,
    queue::{enqueue, EnqueueOptions, Job},
    utils::error::LateriteError,
    AppState,
};

const STATE_TTL_SECONDS: i64 = 10 * 60;
const HANDOFF_TTL_SECONDS: i64 = 60;

// The prefixes keep these tokens from being parsed as a user id, since access
// tokens are signed with the same key.
const STATE_SUBJECT_PREFIX: &str = "sso-state:";
const HANDOFF_SUBJECT_PREFIX: &str = "sso-code:";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SsoProvider {
    Google,
    Github,
}

impl SsoProvider {
    pub const ALL: [SsoProvider; 2] = [SsoProvider::Google, SsoProvider::Github];

    pub fn as_str(&self) -> &'static str {
        match self {
            SsoProvider::Google => "google",
            SsoProvider::Github => "github",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|provider| provider.as_str() == name)
    }

    pub fn enabled(&self, state: &AppState) -> bool {
        match self {
            SsoProvider::Google => state.config.auth.google.credentials().is_some(),
            SsoProvider::Github => state.config.auth.github.credentials().is_some(),
        }
    }

    /// Has to be registered with the provider exactly as returned here.
    fn redirect_uri(&self, state: &AppState) -> String {
        app_url(
            state.config.server.server_url(),
            &format!("api/sso/{}/callback", self.as_str()),
        )
    }
}

/// A verified identity as reported by a provider. The email is lowercased.
pub struct SsoIdentity {
    /// The provider's own id for the user, which stays the same when their email changes.
    pub subject: String,
    pub email: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    /// URL of the user's profile picture at the provider.
    pub picture: Option<String>,
}

pub struct SsoUser {
    pub user_id: Uuid,
    /// The address the account is registered with, which can differ from the identity's.
    pub email: String,
}

pub struct SsoStart {
    pub authorize_url: String,
    /// Has to be stored in the browser and passed back to [`verify_sso_state`].
    pub nonce: String,
}

pub enum SsoOutcome<'a> {
    Code(&'a str),
    Error(&'a str),
}

/// A sign-in started by the desktop app, which has no page to return to.
#[derive(Serialize, Deserialize)]
pub struct DesktopSso {
    /// The loopback port the app listens on for the outcome.
    pub port: u16,
    /// SHA-256 of the verifier the app redeems its code with, in lowercase hex.
    pub challenge: String,
}

pub struct SsoState {
    /// The app path to return to.
    pub redirect: Option<String>,
    pub desktop: Option<DesktopSso>,
}

#[derive(Serialize, Deserialize)]
struct StateClaims {
    sub: String,
    exp: i64,
    nonce: String,
    redirect: Option<String>,
    desktop: Option<DesktopSso>,
}

#[derive(Serialize, Deserialize)]
struct HandoffClaims {
    sub: String,
    exp: i64,
    challenge: Option<String>,
}

fn decode_claims<T: DeserializeOwned>(state: &AppState, token: &str) -> Option<T> {
    let mut validation = Validation::new(Algorithm::EdDSA);
    validation.leeway = 0;

    decode::<T>(token, &state.auth_keys.decoding_key, &validation)
        .ok()
        .map(|token| token.claims)
}

/// `redirect` is the app path to return to after signing in. Anything that is
/// not an app-relative path is dropped.
pub fn start_sso(
    state: &AppState,
    provider: SsoProvider,
    redirect: Option<&str>,
    desktop: Option<DesktopSso>,
) -> Result<SsoStart, LateriteError> {
    let nonce = Uuid::new_v4().to_string();

    let claims = StateClaims {
        sub: format!("{STATE_SUBJECT_PREFIX}{}", provider.as_str()),
        exp: (Utc::now() + Duration::seconds(STATE_TTL_SECONDS)).timestamp(),
        nonce: nonce.clone(),
        redirect: redirect
            .filter(|path| path.starts_with('/') && !path.starts_with("//") && !path.contains('\\'))
            .map(str::to_string),
        desktop,
    };

    let state_token = encode(
        &Header::new(Algorithm::EdDSA),
        &claims,
        &state.auth_keys.encoding_key,
    )?;

    let redirect_uri = provider.redirect_uri(state);

    let authorize_url = match provider {
        SsoProvider::Google => google::authorize_url(state, &redirect_uri, &state_token)?,
        SsoProvider::Github => github::authorize_url(state, &redirect_uri, &state_token)?,
    };

    Ok(SsoStart {
        authorize_url,
        nonce,
    })
}

/// Checks that the state was issued for this provider and for the browser
/// holding `nonce`, which stops a callback URL made in one browser from
/// signing in another.
///
/// A state refused over its nonce still names the desktop app's port in the
/// error, so the app can be told the sign-in failed. Only use that port to
/// deliver the error.
pub fn verify_sso_state(
    state: &AppState,
    provider: SsoProvider,
    state_token: &str,
    nonce: Option<&str>,
) -> Result<SsoState, (LateriteError, Option<u16>)> {
    let claims = decode_claims::<StateClaims>(state, state_token)
        .filter(|claims| claims.sub == format!("{STATE_SUBJECT_PREFIX}{}", provider.as_str()));

    match claims {
        Some(claims) if nonce == Some(claims.nonce.as_str()) => Ok(SsoState {
            redirect: claims.redirect,
            desktop: claims.desktop,
        }),
        claims => Err((
            LateriteError {
                message: "The sign-in attempt is invalid or has expired.".to_string(),
                error: "sso-invalid-state".to_string(),
            },
            claims
                .and_then(|claims| claims.desktop)
                .map(|desktop| desktop.port),
        )),
    }
}

pub async fn fetch_identity(
    state: &AppState,
    provider: SsoProvider,
    code: &str,
) -> Result<SsoIdentity, LateriteError> {
    let redirect_uri = provider.redirect_uri(state);

    match provider {
        SsoProvider::Google => google::fetch_identity(state, code, &redirect_uri).await,
        SsoProvider::Github => github::fetch_identity(state, code, &redirect_uri).await,
    }
}

/// Signs in the user the identity is linked to. An identity that isn't linked
/// yet gets a new account when the provider's settings allow it, and is refused
/// when its email address already belongs to an account, unless the provider's
/// `link_existing_accounts` is on.
pub async fn authenticate_sso(
    state: &AppState,
    provider: SsoProvider,
    identity: &SsoIdentity,
) -> Result<SsoUser, LateriteError> {
    let config = &state.config.auth;

    // Otherwise an account removed from the Workspace could still get in through another provider.
    if provider != SsoProvider::Google && config.google.applies_to(&identity.email) {
        return Err(LateriteError {
            message: "This account signs in with Google. Use the Google sign-in option instead."
                .to_string(),
            error: "google-sso-required".to_string(),
        });
    }

    let linked = Select::new("user_providers", state)
        .columns(["user_provider_user_id"])
        .filter(col("user_provider_name").eq(provider.as_str()))
        .filter(col("user_provider_subject").eq(identity.subject.clone()))
        .limit(1)
        .fetch_all::<(Uuid,)>()
        .await?
        .into_iter()
        .next();

    let user = match linked {
        Some((user_id,)) => Select::new("users", state)
            .columns(["user_id", "email", "user_status"])
            .filter(col("user_id").eq(user_id))
            .limit(1)
            .fetch_all::<(Uuid, String, String)>()
            .await?
            .into_iter()
            .next(),
        None => {
            // Stored addresses keep the case they were registered with, the identity's is lowercased
            let user = Select::new("users", state)
                .columns(["user_id", "email", "user_status"])
                .filter(col("email").lower().eq(identity.email.clone()))
                .limit(1)
                .fetch_all::<(Uuid, String, String)>()
                .await?
                .into_iter()
                .next();

            if let Some((user_id, _, _)) = &user {
                let link_existing_accounts = match provider {
                    SsoProvider::Google => config.google.link_existing_accounts,
                    SsoProvider::Github => config.github.link_existing_accounts,
                };

                // An account that already has another identity of this provider means the
                // address was handed to someone else.
                let claimable = link_existing_accounts
                    && !Select::new("user_providers", state)
                        .filter(col("user_provider_user_id").eq(*user_id))
                        .filter(col("user_provider_name").eq(provider.as_str()))
                        .exists()
                        .await?;

                if !claimable {
                    return Err(LateriteError {
                        message: format!(
                            "An account for '{}' already exists and is not linked to this sign-in option.",
                            identity.email
                        ),
                        error: "sso-not-linked".to_string(),
                    });
                }

                Insert::new("user_providers", state)
                    .set("user_provider_user_id", *user_id)
                    .set("user_provider_name", provider.as_str().to_string())
                    .set("user_provider_subject", identity.subject.clone())
                    .execute()
                    .await?;
            }

            user
        }
    };

    // The account's own address can differ from the identity's.
    if provider != SsoProvider::Google
        && user
            .as_ref()
            .is_some_and(|(_, email, _)| config.google.applies_to(email))
    {
        return Err(LateriteError {
            message: "This account signs in with Google. Use the Google sign-in option instead."
                .to_string(),
            error: "google-sso-required".to_string(),
        });
    }

    let picture = identity
        .picture
        .clone()
        .filter(|picture| picture.starts_with("https://") && picture.len() <= 2048);

    // Copied again on every sign-in, which is how a changed picture is picked up.
    if let Some((user_id, _, _)) = &user {
        let job = Job::FetchProviderPicture {
            user_id: *user_id,
            provider: provider.as_str().to_string(),
            url: picture.clone(),
        };

        if let Err(e) = enqueue(state, job, EnqueueOptions::default()).await {
            warn!("Failed to queue the {} picture download: {}", provider.as_str(), e.message);
        }
    }

    let (create_accounts, require_approval, remove_password) = match provider {
        SsoProvider::Google => (
            config.google.create_accounts,
            config.google.require_approval,
            config.google.remove_password,
        ),
        SsoProvider::Github => (
            config.github.create_accounts,
            config.github.require_approval,
            config.github.remove_password,
        ),
    };

    match user {
        Some((user_id, email, user_status)) => {
            if user_status == "blocked" {
                return Err(LateriteError {
                    message: "This account has been blocked.".to_string(),
                    error: "user-blocked".to_string(),
                });
            }

            if user_status == "pending" {
                return Err(LateriteError {
                    message: "This account is waiting for approval by an administrator."
                        .to_string(),
                    error: "user-pending".to_string(),
                });
            }

            let mut update = Update::new("users", state)
                .set_raw("user_last_login", "NOW()")
                .set_raw("email_verified", "COALESCE(email_verified, NOW())")
                .set_raw(
                    "user_status",
                    "CASE WHEN user_status = 'inactive' THEN 'active' ELSE user_status END",
                );

            if remove_password {
                update = update.set_null::<String>("password");
            }

            update.filter(col("user_id").eq(user_id)).execute().await?;

            Ok(SsoUser { user_id, email })
        }
        None => {
            if !create_accounts {
                return Err(LateriteError {
                    message: format!(
                        "'{}' is not registered to this Laterite server.",
                        identity.email
                    ),
                    error: "sso-unknown-account".to_string(),
                });
            }

            let first_name = identity
                .first_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| identity.email.split('@').next().unwrap_or_default())
                .chars()
                .take(50)
                .collect::<String>();
            let last_name = identity
                .last_name
                .as_deref()
                .unwrap_or_default()
                .trim()
                .chars()
                .take(50)
                .collect::<String>();

            let mut insert = Insert::new("users", state)
                .set("email", identity.email.clone())
                .set("first_name", first_name)
                .set("last_name", last_name)
                .set("email_verified", Utc::now())
                .entity_column("user_id")
                .returning("user_id");

            insert = if require_approval {
                insert.set("user_status", "pending".to_string())
            } else {
                insert
                    .set("user_status", "active".to_string())
                    .set("user_last_login", Utc::now())
            };

            let mut tx = state.db_pool.begin().await?;

            let (user_id,) = insert.fetch_one_with::<_, (Uuid,)>(&mut *tx).await?;

            Insert::new("user_providers", state)
                .set("user_provider_user_id", user_id)
                .set("user_provider_name", provider.as_str().to_string())
                .set("user_provider_subject", identity.subject.clone())
                .execute_with(&mut *tx)
                .await?;

            apply_default_theme(&mut *tx, state, user_id).await?;

            tx.commit().await?;

            let job = Job::FetchProviderPicture {
                user_id,
                provider: provider.as_str().to_string(),
                url: picture,
            };

            if let Err(e) = enqueue(state, job, EnqueueOptions::default()).await {
                warn!("Failed to queue the {} picture download: {}", provider.as_str(), e.message);
            }

            if require_approval {
                return Err(LateriteError {
                    message: "This account is waiting for approval by an administrator."
                        .to_string(),
                    error: "user-pending".to_string(),
                });
            }

            Ok(SsoUser {
                user_id,
                email: identity.email.clone(),
            })
        }
    }
}

/// A code the app trades for tokens with [`redeem_handoff_code`], so the
/// tokens themselves never appear in a URL. With a `challenge` the code can
/// only be redeemed together with the verifier that hashes to it.
pub fn create_handoff_code(
    state: &AppState,
    user_id: Uuid,
    challenge: Option<&str>,
) -> Result<String, LateriteError> {
    let claims = HandoffClaims {
        sub: format!("{HANDOFF_SUBJECT_PREFIX}{user_id}"),
        exp: (Utc::now() + Duration::seconds(HANDOFF_TTL_SECONDS)).timestamp(),
        challenge: challenge.map(str::to_string),
    };

    Ok(encode(
        &Header::new(Algorithm::EdDSA),
        &claims,
        &state.auth_keys.encoding_key,
    )?)
}

pub async fn redeem_handoff_code(
    state: &AppState,
    code: &str,
    verifier: Option<&str>,
) -> Result<Tokens, LateriteError> {
    let user_id = decode_claims::<HandoffClaims>(state, code)
        .filter(|claims| match &claims.challenge {
            Some(challenge) => verifier.is_some_and(|verifier| {
                let hash = digest(&SHA256, verifier.as_bytes())
                    .as_ref()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>();

                hash == *challenge
            }),
            None => true,
        })
        .and_then(|claims| {
            claims
                .sub
                .strip_prefix(HANDOFF_SUBJECT_PREFIX)
                .and_then(|user_id| Uuid::parse_str(user_id).ok())
        });

    let Some(user_id) = user_id else {
        return Err(LateriteError {
            message: "The sign-in code is invalid or has expired.".to_string(),
            error: "invalid-sso-code".to_string(),
        });
    };

    create_session(state, user_id).await
}

/// The app's sign-in page, carrying the outcome of a sign-in attempt. A code
/// goes in the fragment so it isn't sent to the server hosting the app.
///
/// With a `desktop_port` the outcome goes to the desktop app listening on that
/// loopback port instead, in the query because a fragment would not reach it.
pub fn sign_in_url(
    state: &AppState,
    redirect: Option<&str>,
    desktop_port: Option<u16>,
    outcome: SsoOutcome,
) -> Result<String, LateriteError> {
    if let Some(port) = desktop_port {
        let outcome = match outcome {
            SsoOutcome::Code(code) => ("sso_code", code),
            SsoOutcome::Error(error) => ("sso_error", error),
        };

        return Url::parse_with_params(&format!("http://127.0.0.1:{port}/"), [outcome])
            .map(Url::into)
            .map_err(|e| LateriteError {
                message: format!("Unable to build the desktop app's sign-in URL: {e}"),
                error: "sso-url-error".to_string(),
            });
    }

    let mut url =
        Url::parse(&app_url(&state.config.server.app_url, "webauth/sign-in")).map_err(|e| {
            LateriteError {
                message: format!("The configured app_url is not a valid URL: {e}"),
                error: "sso-url-error".to_string(),
            }
        })?;

    if let Some(redirect) = redirect {
        url.query_pairs_mut().append_pair("redirect", redirect);
    }

    match outcome {
        SsoOutcome::Code(code) => url.set_fragment(Some(&format!("sso_code={code}"))),
        SsoOutcome::Error(error) => {
            url.query_pairs_mut().append_pair("sso_error", error);
        }
    }

    Ok(url.into())
}
