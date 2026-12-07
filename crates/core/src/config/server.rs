// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;

#[derive(Debug, Deserialize, Clone, Default)]
pub struct ConfigServer {
    pub port: u16,
    pub app_url: String,
    #[serde(default)]
    pub server_url: Option<String>,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
}

impl ConfigServer {
    pub fn server_url(&self) -> &str {
        self.server_url.as_deref().unwrap_or(&self.app_url)
    }
}
