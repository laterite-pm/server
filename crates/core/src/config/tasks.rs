// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct ConfigTasks {
    pub trash_retention_days: u8,
}

impl Default for ConfigTasks {
    fn default() -> Self {
        Self {
            trash_retention_days: 14,
        }
    }
}
