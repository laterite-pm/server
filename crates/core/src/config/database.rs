// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use serde::Deserialize;

#[derive(Debug, Deserialize, Clone)]
pub struct ConfigDatabase {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub database: String,
    #[serde(default = "default_table_prefix")]
    pub table_prefix: String,
}

impl Default for ConfigDatabase {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 5432,
            username: String::new(),
            password: String::new(),
            database: String::new(),
            table_prefix: default_table_prefix(),
        }
    }
}

fn default_table_prefix() -> String {
    "lt".to_string()
}
