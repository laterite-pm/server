// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct ConfigLog {
    pub location: PathBuf,
    /// HTTP access lines are only written to a file when this is set, so it
    /// can stay off where a reverse proxy already keeps an access log.
    pub access_log: bool,
}

impl Default for ConfigLog {
    fn default() -> Self {
        Self {
            location: PathBuf::from("/var/log/laterite"),
            access_log: false,
        }
    }
}
