// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use actix_web::HttpResponse;
use laterite_core::utils::error::LateriteError;

/// Maps a `LateriteError` to its HTTP error response (500 with the error as JSON body).
pub trait ErrorResponse {
    fn error_response(self) -> HttpResponse;
}

impl ErrorResponse for LateriteError {
    fn error_response(self) -> HttpResponse {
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

/// Lets a handler return `Result<HttpResponse, LateriteApiError>` and hand a
/// `LateriteError` on with `?`. A column a route doesn't allow answers 400,
/// everything else as [`ErrorResponse`] maps it.
#[derive(Debug)]
pub struct LateriteApiError(LateriteError);

impl From<LateriteError> for LateriteApiError {
    fn from(error: LateriteError) -> Self {
        LateriteApiError(error)
    }
}

impl std::fmt::Display for LateriteApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl actix_web::ResponseError for LateriteApiError {
    fn error_response(&self) -> HttpResponse {
        // The mapping takes the error by value and this only has a reference
        let error = LateriteError {
            message: self.0.message.clone(),
            error: self.0.error.clone(),
        };

        if error.error == "invalid-column" {
            return HttpResponse::BadRequest().json(error);
        }

        ErrorResponse::error_response(error)
    }
}
