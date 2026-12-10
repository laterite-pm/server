// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{
    post,
    web::{self, Data},
    HttpRequest, HttpResponse, Scope,
};
use laterite_core::{
    auth::{redeem_handoff_code, refresh_session, revoke_session},
    database::token::authenticate,
    risk,
    AppState,
};
use serde::Deserialize;

use crate::{error::{ErrorResponse, LateriteApiError}, web_auth::client_origin};

#[derive(Deserialize)]
struct Credentials {
    email: String,
    password: String,
}

#[derive(Deserialize)]
struct SsoCredentials {
    code: String,
    /// Required for a code handed to the desktop app.
    verifier: Option<String>,
}

pub fn token_router() -> Scope {
    web::scope("token")
        .service(get_token)
        .service(get_sso_token)
        .service(refresh_access_token)
        .service(revoke_token)
}

#[post("")]
pub async fn get_token(
    app_data: Data<AppState>,
    req: HttpRequest,
    creds: web::Json<Credentials>,
) -> Result<HttpResponse, LateriteApiError> {
    let origin = client_origin(&app_data, &req);

    if let Err(e) = risk::ensure_sign_in_allowed(&app_data, &creds.email, origin.ip.clone()).await {
        return Ok(e.error_response());
    }

    let auth = authenticate(&app_data, &creds.email, &creds.password).await;

    Ok(match auth {
        Ok(token) => {
            risk::record_sign_in(&app_data, &creds.email, origin.ip, origin.country).await;
            HttpResponse::Ok().json(token)
        }
        Err(e) => {
            if matches!(
                e.error.as_str(),
                "unknown-email-address" | "invalid-password"
            ) {
                risk::record_failed_sign_in(&app_data, &creds.email, origin.ip).await;
            }

            if e.error == "user-blocked" {
                return Ok(HttpResponse::Forbidden().json(e));
            }

            HttpResponse::Unauthorized().json(e)
        }
    })
}

/// Trades the code a single sign-on callback handed to the app for tokens.
#[post("sso")]
pub async fn get_sso_token(
    app_data: Data<AppState>,
    creds: web::Json<SsoCredentials>,
) -> Result<HttpResponse, LateriteApiError> {
    Ok(match redeem_handoff_code(&app_data, &creds.code, creds.verifier.as_deref()).await {
        Ok(token) => HttpResponse::Ok().json(token),
        Err(e) => {
            if e.error == "invalid-sso-code" {
                return Ok(HttpResponse::Unauthorized().json(e));
            }

            e.error_response()
        }
    })
}

#[derive(Deserialize)]
struct RefreshTokenBody {
    refresh_token: String,
    access_token: String,
}

#[post("refresh")]
pub async fn refresh_access_token(
    app_data: Data<AppState>,
    req: HttpRequest,
    body: web::Json<RefreshTokenBody>,
) -> Result<HttpResponse, LateriteApiError> {
    let origin = client_origin(&app_data, &req);

    Ok(match refresh_session(
        &app_data,
        &body.refresh_token,
        &body.access_token,
        origin.ip,
    )
    .await
    {
        Ok(tokens) => HttpResponse::Ok().json(tokens),
        Err(e) => match e.error.as_str() {
            "invalid-refresh-token"
            | "invalid-access-token"
            | "incompatible-access-refresh-token" => HttpResponse::Unauthorized().json(e),
            "user-blocked" => HttpResponse::Forbidden().json(e),
            _ => e.error_response(),
        },
    })
}

#[derive(Deserialize)]
struct RevokeTokenBody {
    refresh_token: String,
}

/// Signs out the session the refresh token belongs to.
#[post("revoke")]
pub async fn revoke_token(
    app_data: Data<AppState>,
    body: web::Json<RevokeTokenBody>,
) -> Result<HttpResponse, LateriteApiError> {
    Ok(match revoke_session(&app_data, &body.refresh_token).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(e) => e.error_response(),
    })
}
