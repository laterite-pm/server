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
