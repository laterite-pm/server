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
        verify_sso_state, SsoOutcome, SsoProvider,
    },
    risk,
    utils::error::LateriteError,
    AppState,
};
use log::warn;
use serde::Deserialize;

use crate::{error::ErrorResponse, web_auth::client_origin};

const STATE_COOKIE: &str = "lt_sso_state";
const COOKIE_PATH: &str = "/api/sso";

#[derive(Deserialize)]
struct StartQuery {
    redirect: Option<String>,
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
}

pub fn sso_router() -> Scope {
    web::scope("/sso").service(start).service(callback)
}

/// Sends the browser back to the app's sign-in page and clears the state cookie.
fn sign_in_redirect(state: &AppState, redirect: Option<&str>, outcome: SsoOutcome) -> HttpResponse {
    let location = match sign_in_url(state, redirect, outcome) {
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
#[get("{provider}/start")]
pub async fn start(
    state: Data<AppState>,
    path: web::Path<String>,
    query: web::Query<StartQuery>,
) -> HttpResponse {
    let Some(provider) = SsoProvider::from_name(&path) else {
        return HttpResponse::NotFound().json(LateriteError {
            message: format!("Unknown sign-in provider '{path}'"),
            error: "unknown-sso-provider".to_string(),
        });
    };

    let sso = match start_sso(&state, provider, query.redirect.as_deref()) {
        Ok(sso) => sso,
        Err(e) => {
            return sign_in_redirect(&state, query.redirect.as_deref(), SsoOutcome::Error(&e.error))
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

    HttpResponse::Found()
        .insert_header((header::LOCATION, sso.authorize_url))
        .insert_header((header::CACHE_CONTROL, "no-store"))
        .cookie(cookie)
        .finish()
}

/// Where the provider sends the browser back to. Always answers with a
/// redirect to the app's sign-in page, carrying either `#sso_code=` to trade
/// at `/api/internal/auth/token/sso` or `?sso_error=`.
#[get("{provider}/callback")]
pub async fn callback(
    state: Data<AppState>,
    req: HttpRequest,
    path: web::Path<String>,
    query: web::Query<CallbackQuery>,
) -> HttpResponse {
    let Some(provider) = SsoProvider::from_name(&path) else {
        return HttpResponse::NotFound().json(LateriteError {
            message: format!("Unknown sign-in provider '{path}'"),
            error: "unknown-sso-provider".to_string(),
        });
    };

    let nonce = req.cookie(STATE_COOKIE);

    let redirect = match verify_sso_state(
        &state,
        provider,
        query.state.as_deref().unwrap_or_default(),
        nonce.as_ref().map(|cookie| cookie.value()),
    ) {
        Ok(redirect) => redirect,
        Err(e) => return sign_in_redirect(&state, None, SsoOutcome::Error(&e.error)),
    };
    let redirect = redirect.as_deref();

    // The provider leaves the code out when the user declines.
    let Some(code) = query.code.as_deref() else {
        return sign_in_redirect(&state, redirect, SsoOutcome::Error("sso-cancelled"));
    };

    let identity = match fetch_identity(&state, provider, code).await {
        Ok(identity) => identity,
        Err(e) => return sign_in_redirect(&state, redirect, SsoOutcome::Error(&e.error)),
    };

    let origin = client_origin(&state, &req);

    if let Err(e) = risk::ensure_sign_in_allowed(&state, &identity.email, origin.ip.clone()).await {
        return sign_in_redirect(&state, redirect, SsoOutcome::Error(&e.error));
    }

    let signed_in = match authenticate_sso(&state, provider, &identity).await {
        Ok(user) => create_handoff_code(&state, user.user_id).map(|code| (user, code)),
        Err(e) => Err(e),
    };

    match signed_in {
        Ok((user, code)) => {
            risk::record_sign_in(&state, &user.email, origin.ip, origin.country).await;
            sign_in_redirect(&state, redirect, SsoOutcome::Code(&code))
        }
        Err(e) => {
            warn!(
                "{} sign-in refused for {}: {}",
                provider.as_str(),
                identity.email,
                e.message
            );

            sign_in_redirect(&state, redirect, SsoOutcome::Error(&e.error))
        }
    }
}
