// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum QueueBackend {
    Postgres,
    Redis,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct ConfigQueue {
    pub backend: QueueBackend,
    pub poll_interval_ms: u64,
    pub max_attempts: i32,
    /// A job still running after this long is stopped and counts as a failed attempt.
    pub job_timeout_secs: u64,
    pub redis_url: Option<String>,
}

impl Default for ConfigQueue {
    fn default() -> Self {
        Self {
            backend: QueueBackend::Postgres,
            poll_interval_ms: 1000,
            max_attempts: 3,
            job_timeout_secs: 600,
            redis_url: None,
        }
    }
}
