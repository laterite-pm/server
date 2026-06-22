// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

//! HTTP-specific authentication helpers.
//!
//! These bridge actix's `HttpRequest` to the framework-agnostic token
//! validation in `laterite_core::database::token`.

use actix_web::{HttpRequest, HttpResponse};
use uuid::Uuid;

use laterite_core::database::token::validate_access_token;
use laterite_core::utils::error::LateriteError;
use laterite_core::AppState;

/// Extracts the user ID from the request headers by validating the access token.
pub fn get_user_id(app_data: &AppState, req: &HttpRequest) -> Result<Uuid, HttpResponse> {
    let token = match get_auth_token_from_headers(req) {
        Ok(t) => t,
        Err(e) => return Err(HttpResponse::Unauthorized().json(e)),
    };

    get_user_id_from_token(app_data, &token)
}

pub fn get_user_id_from_token(app_data: &AppState, token: &str) -> Result<Uuid, HttpResponse> {
    match validate_access_token(app_data, token) {
        Ok(user_id) => Ok(user_id),
        Err(e) => Err(HttpResponse::Unauthorized().json(e)),
    }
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
