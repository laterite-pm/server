// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct ConfigProjects {
    pub allow_public_projects: bool,
    pub trash_retention_days: u8,
}

impl Default for ConfigProjects {
    fn default() -> Self {
        Self {
            allow_public_projects: true,
            trash_retention_days: 30,
        }
    }
}
