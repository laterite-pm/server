// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::{http::StatusCode, HttpResponse};
use laterite_core::utils::error::LateriteError;

/// Maps a `LateriteError` to its HTTP error response (500 with the error as JSON body).
pub trait ErrorResponse {
    fn error_response(self) -> HttpResponse;
}

impl ErrorResponse for LateriteError {
    fn error_response(self) -> HttpResponse {
        if matches!(
            self.error.as_str(),
            "invalid-order" | "order-key-too-long"
        ) {
            return HttpResponse::BadRequest().json(self);
        }

        if matches!(
            self.error.as_str(),
            "insufficient-permissions" | "public-projects-not-allowed"
        ) {
            return HttpResponse::Forbidden().json(self);
        }

        if self.error == "risk-blocked" {
            return HttpResponse::TooManyRequests().json(self);
        }

        HttpResponse::InternalServerError().json(self)
    }
}

/// The error of a handler: `Result<HttpResponse, LateriteApiError>` lets it
/// hand a `LateriteError` on with `?`. A column a route doesn't allow answers
/// 400, everything else as [`ErrorResponse`] maps it.
#[derive(Debug)]
pub struct LateriteApiError {
    error: LateriteError,
    /// Set when the status follows from where the error arose, not its code.
    status: Option<StatusCode>,
}

impl LateriteApiError {
    pub fn unauthorized(error: LateriteError) -> Self {
        LateriteApiError {
            error,
            status: Some(StatusCode::UNAUTHORIZED),
        }
    }

    pub fn with_status(status: StatusCode, error: LateriteError) -> Self {
        LateriteApiError {
            error,
            status: Some(status),
        }
    }
}

impl From<LateriteError> for LateriteApiError {
    fn from(error: LateriteError) -> Self {
        LateriteApiError {
            error,
            status: None,
        }
    }
}

impl std::fmt::Display for LateriteApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

impl actix_web::ResponseError for LateriteApiError {
    fn error_response(&self) -> HttpResponse {
        // The mapping takes the error by value and this only has a reference
        let error = LateriteError {
            message: self.error.message.clone(),
            error: self.error.error.clone(),
        };

        if let Some(status) = self.status {
            return HttpResponse::build(status).json(error);
        }

        if error.error == "invalid-column" {
            return HttpResponse::BadRequest().json(error);
        }

        ErrorResponse::error_response(error)
    }
}
