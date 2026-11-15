// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RiskEventType {
    FailedSignIn,
    AccessDenied,
    InviteSent,
    Upload,
    UploadRejected,
    NewCountry,
    UnusualTime,
    RefreshTokenReuse,
}

impl RiskEventType {
    pub fn as_str(&self) -> &'static str {
        match self {
            RiskEventType::FailedSignIn => "failed-sign-in",
            RiskEventType::AccessDenied => "access-denied",
            RiskEventType::InviteSent => "invite-sent",
            RiskEventType::Upload => "upload",
            RiskEventType::UploadRejected => "upload-rejected",
            RiskEventType::NewCountry => "new-country",
            RiskEventType::UnusualTime => "unusual-time",
            RiskEventType::RefreshTokenReuse => "refresh-token-reuse",
        }
    }

    pub fn from_stored(value: &str) -> Option<Self> {
        match value {
            "failed-sign-in" => Some(RiskEventType::FailedSignIn),
            "access-denied" => Some(RiskEventType::AccessDenied),
            "invite-sent" => Some(RiskEventType::InviteSent),
            "upload" => Some(RiskEventType::Upload),
            "upload-rejected" => Some(RiskEventType::UploadRejected),
            "new-country" => Some(RiskEventType::NewCountry),
            "unusual-time" => Some(RiskEventType::UnusualTime),
            "refresh-token-reuse" => Some(RiskEventType::RefreshTokenReuse),
            _ => None,
        }
    }

    // Weights are applied at scoring time, not stored, so retuning them also
    // rescores events already recorded.
    pub fn weight(&self) -> i32 {
        match self {
            RiskEventType::FailedSignIn => 10,
            RiskEventType::AccessDenied => 5,
            RiskEventType::InviteSent => 2,
            RiskEventType::Upload => 1,
            RiskEventType::UploadRejected => 10,
            RiskEventType::NewCountry => 30,
            RiskEventType::UnusualTime => 10,
            RiskEventType::RefreshTokenReuse => 40,
        }
    }

    /// The most one event type can add to a score within the window, so volume
    /// of a single low-weight action can't cross the block threshold alone.
    pub fn cap(&self) -> i32 {
        match self {
            RiskEventType::FailedSignIn => 60,
            RiskEventType::AccessDenied => 60,
            RiskEventType::InviteSent => 50,
            RiskEventType::Upload => 40,
            RiskEventType::UploadRejected => 40,
            RiskEventType::NewCountry => 30,
            RiskEventType::UnusualTime => 10,
            // Stays under the default block threshold: a client that lost a
            // response and retried too late looks the same as a stolen token.
            RiskEventType::RefreshTokenReuse => 80,
        }
    }

    /// Anomalies describe context, not abuse. They amplify a score but never
    /// block without an abuse event alongside them.
    pub fn is_anomaly(&self) -> bool {
        matches!(self, RiskEventType::NewCountry | RiskEventType::UnusualTime)
    }
}
