// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{
    cookie::{time::Duration, Cookie, SameSite},
    get,
    http::header,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use laterite_core::{
    auth::{
        authenticate_sso, create_handoff_code, fetch_identity, sign_in_url, start_sso,
        verify_sso_state, DesktopSso, SsoOutcome, SsoProvider,
    },
    risk,
    utils::error::LateriteError,
    AppState,
};
use log::warn;
use serde::Deserialize;

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::client_origin};

const STATE_COOKIE: &str = "lt_sso_state";
const COOKIE_PATH: &str = "/api/sso";

#[derive(Deserialize)]
struct StartQuery {
    redirect: Option<String>,
    desktop_port: Option<u16>,
    challenge: Option<String>,
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
}

pub fn sso_router() -> Scope {
    web::scope("/sso").service(start).service(callback)
}

/// Sends the browser back to the app's sign-in page, or to the desktop app
/// listening on `desktop_port`, and clears the state cookie.
fn sign_in_redirect(
    state: &AppState,
    redirect: Option<&str>,
    desktop_port: Option<u16>,
    outcome: SsoOutcome,
) -> HttpResponse {
    let location = match sign_in_url(state, redirect, desktop_port, outcome) {
        Ok(location) => location,
        Err(e) => return e.error_response(),
    };

    let mut cookie = Cookie::build(STATE_COOKIE, "").path(COOKIE_PATH).finish();
    cookie.make_removal();

    HttpResponse::Found()
        .insert_header((header::LOCATION, location))
        .insert_header((header::CACHE_CONTROL, "no-store"))
        .cookie(cookie)
        .finish()
}

/// Redirects the browser to the provider. `redirect` is the app path to open
/// after signing in.
///
/// The desktop app passes `desktop_port` and `challenge` together instead: the
/// loopback port it listens on for the outcome, and the SHA-256 of the verifier
/// it will send to `/api/internal/auth/token/sso`, in lowercase hex.
#[get("{provider}/start")]
pub async fn start(
    state: Data<AppState>,
    path: web::Path<String>,
    query: web::Query<StartQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let Some(provider) = SsoProvider::from_name(&path) else {
        return Ok(HttpResponse::NotFound().json(LateriteError {
            message: format!("Unknown sign-in provider '{path}'"),
            error: "unknown-sso-provider".to_string(),
        }));
    };

    let desktop = match (query.desktop_port, query.challenge.as_deref()) {
        (None, None) => None,
        (Some(port), Some(challenge))
            if port != 0
                && challenge.len() == 64
                && challenge
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) =>
        {
            Some(DesktopSso {
                port,
                challenge: challenge.to_string(),
            })
        }
        _ => {
            return Ok(HttpResponse::BadRequest().json(LateriteError {
                message: "'desktop_port' and 'challenge' have to be passed together, with the challenge as a SHA-256 hash in lowercase hex.".to_string(),
                error: "invalid-sso-request".to_string(),
            }))
        }
    };

    let sso = match start_sso(&state, provider, query.redirect.as_deref(), desktop) {
        Ok(sso) => sso,
        Err(e) => {
            return Ok(sign_in_redirect(
                &state,
                query.redirect.as_deref(),
                query.desktop_port,
                SsoOutcome::Error(&e.error),
            ))
        }
    };

    // Lax so the cookie comes back on the provider's redirect to the callback.
    let cookie = Cookie::build(STATE_COOKIE, sso.nonce)
        .path(COOKIE_PATH)
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(state.config.server.server_url().starts_with("https://"))
        .max_age(Duration::minutes(10))
        .finish();

    Ok(HttpResponse::Found()
        .insert_header((header::LOCATION, sso.authorize_url))
        .insert_header((header::CACHE_CONTROL, "no-store"))
        .cookie(cookie)
        .finish())
}

/// Where the provider sends the browser back to. Always answers with a
/// redirect to the app's sign-in page, carrying either `#sso_code=` to trade
/// at `/api/internal/auth/token/sso` or `?sso_error=`. A sign-in started by
/// the desktop app is redirected to its loopback port instead, with either
/// one in the query.
#[get("{provider}/callback")]
pub async fn callback(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<String>,
    query: web::Query<CallbackQuery>,
) -> Result<HttpResponse, LateriteApiError> {
    let Some(provider) = SsoProvider::from_name(&path) else {
        return Ok(HttpResponse::NotFound().json(LateriteError {
            message: format!("Unknown sign-in provider '{path}'"),
            error: "unknown-sso-provider".to_string(),
        }));
    };

    let nonce = req.cookie(STATE_COOKIE);

    let sso_state = match verify_sso_state(
        &state,
        provider,
        query.state.as_deref().unwrap_or_default(),
        nonce.as_ref().map(|cookie| cookie.value()),
    ) {
        Ok(sso_state) => sso_state,
        Err((e, desktop_port)) => {
            return Ok(sign_in_redirect(&state, None, desktop_port, SsoOutcome::Error(&e.error)))
        }
    };
    let redirect = sso_state.redirect.as_deref();
    let desktop_port = sso_state.desktop.as_ref().map(|desktop| desktop.port);

    // The provider leaves the code out when the user declines.
    let Some(code) = query.code.as_deref() else {
        return Ok(sign_in_redirect(
            &state,
            redirect,
            desktop_port,
            SsoOutcome::Error("sso-cancelled"),
        ));
    };

    let identity = match fetch_identity(&state, provider, code).await {
        Ok(identity) => identity,
        Err(e) => {
            return Ok(sign_in_redirect(&state, redirect, desktop_port, SsoOutcome::Error(&e.error)))
        }
    };

    let origin = client_origin(&state, &req);

    if let Err(e) = risk::ensure_sign_in_allowed(&state, &identity.email, origin.ip.clone()).await {
        return Ok(sign_in_redirect(&state, redirect, desktop_port, SsoOutcome::Error(&e.error)));
    }

    let signed_in = match authenticate_sso(&state, provider, &identity).await {
        Ok(user) => create_handoff_code(
            &state,
            user.user_id,
            sso_state
                .desktop
                .as_ref()
                .map(|desktop| desktop.challenge.as_str()),
        )
        .map(|code| (user, code)),
        Err(e) => Err(e),
    };

    Ok(match signed_in {
        Ok((user, code)) => {
            risk::record_sign_in(&state, &user.email, origin.ip, origin.country).await;
            sign_in_redirect(&state, redirect, desktop_port, SsoOutcome::Code(&code))
        }
        Err(e) => {
            warn!(
                "{} sign-in refused for {}: {}",
                provider.as_str(),
                identity.email,
                e.message
            );

            sign_in_redirect(&state, redirect, desktop_port, SsoOutcome::Error(&e.error))
        }
    })
}
