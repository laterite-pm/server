// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
pub struct ConfigBackup {
    pub location: PathBuf,
    /// Daily run times of the backup daemon as `HH:MM`, in UTC.
    pub times: Vec<String>,
    /// 0 keeps every dump.
    pub retention_days: u32,
}

impl Default for ConfigBackup {
    fn default() -> Self {
        Self {
            location: PathBuf::from("/var/lib/laterite/backups"),
            times: vec!["02:00".to_string()],
            retention_days: 14,
        }
    }
}
