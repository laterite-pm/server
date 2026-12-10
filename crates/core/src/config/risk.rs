// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct ConfigRisk {
    pub enabled: bool,
    /// When false the engine runs in shadow mode: it records and scores, and
    /// logs what it would have blocked, but never rejects a request.
    pub enforce: bool,
    /// Take the client IP from `Forwarded`/`X-Forwarded-For`. Only safe behind
    /// a proxy that overwrites those headers, otherwise clients can spoof them.
    pub trust_forwarded_headers: bool,
    /// Proxy header carrying the client's ISO country code (e.g. Cloudflare's
    /// `CF-IPCountry`). Location scoring is off when unset.
    pub country_header: Option<String>,
    pub window_minutes: i32,
    pub flag_threshold: i32,
    pub block_threshold: i32,
    pub max_failed_sign_ins: i64,
    pub failed_sign_in_window_minutes: i32,
    /// A user refused on this many different resources within the window is
    /// blocked, whatever the score.
    pub max_denied_resources: i64,
    /// The most invites one user can send within the window.
    pub max_invites: i64,
    pub event_retention_days: u16,
    pub sign_in_retention_days: u16,
}

impl Default for ConfigRisk {
    fn default() -> Self {
        Self {
            enabled: true,
            enforce: false,
            trust_forwarded_headers: false,
            country_header: None,
            window_minutes: 60,
            flag_threshold: 50,
            block_threshold: 100,
            max_failed_sign_ins: 10,
            failed_sign_in_window_minutes: 15,
            max_denied_resources: 20,
            max_invites: 50,
            event_retention_days: 30,
            sign_in_retention_days: 90,
        }
    }
}
