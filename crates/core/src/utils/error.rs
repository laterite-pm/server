// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

// use actix_web::error::QueryPayloadError;
use argon2::password_hash::Error as Argon2Error;
use chrono::ParseError as ChronoParseError;
use jsonwebtoken::errors::Error as JwtError;
use serde::Serialize;
use serde_json::Error as SerdeJsonError;
use sqlx::Error as SqlxError;
use std::num::TryFromIntError;
use thiserror::Error;
use uuid::Error as UuidError;

#[derive(Debug, Error, Serialize, Default)]
pub struct LateriteError {
    pub message: String,
    pub error: String,
}

pub trait Get {
    fn message(&self) -> String;
    fn error(&self) -> String;
    fn set_message(&mut self, message: &str);
}

impl std::fmt::Display for LateriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Laterite Error: {}", self.message)
    }
}

impl Get for LateriteError {
    fn message(&self) -> String {
        self.message.clone()
    }

    fn error(&self) -> String {
        self.error.clone()
    }

    fn set_message(&mut self, message: &str) {
        self.message = message.to_string();
    }
}

// Implement error conversions
impl From<Argon2Error> for LateriteError {
    fn from(error: Argon2Error) -> Self {
        LateriteError {
            message: error.to_string(),
            error: "argon2-error".to_string(),
        }
    }
}

impl From<SqlxError> for LateriteError {
    fn from(error: SqlxError) -> Self {
        LateriteError {
            message: error.to_string(),
            error: "sqlx-error".to_string(),
        }
    }
}

impl From<JwtError> for LateriteError {
    fn from(error: JwtError) -> Self {
        LateriteError {
            message: error.to_string(),
            error: "jwt-error".to_string(),
        }
    }
}

impl From<UuidError> for LateriteError {
    fn from(error: UuidError) -> Self {
        LateriteError {
            message: error.to_string(),
            error: "uuid-error".to_string(),
        }
    }
}

impl From<ChronoParseError> for LateriteError {
    fn from(error: ChronoParseError) -> Self {
        LateriteError {
            message: error.to_string(),
            error: "chrono-parse-error".to_string(),
        }
    }
}

impl From<SerdeJsonError> for LateriteError {
    fn from(error: SerdeJsonError) -> Self {
        LateriteError {
            message: error.to_string(),
            error: "serde-json-error".to_string(),
        }
    }
}

impl From<TryFromIntError> for LateriteError {
    fn from(error: TryFromIntError) -> Self {
        LateriteError {
            message: error.to_string(),
            error: "int-conversion-error".to_string(),
        }
    }
}
