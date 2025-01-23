// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use crate::utils::error::LateriteError;
use serde::Deserialize;
use std::path::PathBuf;

use super::{
    ConfigAuth, ConfigBackup, ConfigDatabase, ConfigLog, ConfigMail, ConfigProjects, ConfigQueue,
    ConfigRisk, ConfigServer, ConfigStorage, ConfigTasks,
};

#[derive(Debug, Deserialize, Clone)]
#[serde(default)]
#[derive(Default)]
pub struct Config {
    pub log: ConfigLog,
    pub database: ConfigDatabase,
    pub auth: ConfigAuth,
    pub server: ConfigServer,
    pub storage: ConfigStorage,
    pub queue: ConfigQueue,
    pub mail: ConfigMail,
    pub projects: ConfigProjects,
    pub tasks: ConfigTasks,
    pub risk: ConfigRisk,
    pub backup: ConfigBackup,
}

/// Retrieves the application configuration from the appropriate config file.
///
/// # Arguments
///
/// * `dev_mode` - If true, reads from local config.toml, otherwise reads from
///   `/etc/laterite/config.toml` with a fallback to `~/.config/laterite/config.toml`
///   when the system config is not accessible.
///
/// # Returns
///
/// * `Result<Config, LateriteError>` - Returns the application configuration on success or a LateriteError on failure
pub fn get_config(dev_mode: bool) -> Result<Config, LateriteError> {
    let config_str = if dev_mode {
        let path = repo_root()?.join("config.toml");
        read_config_file(&path.to_string_lossy())?
    } else {
        match read_config_file("/etc/laterite/config.toml") {
            Ok(config_str) => config_str,
            Err(_) => read_config_file(&user_config_path()?)?,
        }
    };

    let config: Config = toml::from_str(&config_str).map_err(|e| LateriteError {
        error: "parsing-config-failed".to_string(),
        message: format!("Failed to parse config file: {}", e),
    })?;

    Ok(config)
}

fn read_config_file(path: &str) -> Result<String, LateriteError> {
    std::fs::read_to_string(path).map_err(|e| LateriteError {
        error: "reading-config-failed".to_string(),
        message: format!("Failed to read config file at {}: {}", path, e),
    })
}

/// Finds the repository root by walking up from this crate's manifest directory
/// until a `.git` marker is found.
///
/// `CARGO_MANIFEST_DIR` is set at compile time to the directory of the crate
/// being built, so this is independent of the current working directory and of
/// how deep the calling source file lives in the tree.
///
/// TODO - i feel like this could just be inlined in the single place where it is used
fn repo_root() -> Result<PathBuf, LateriteError> {
    let start = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    start
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(|dir| dir.to_path_buf())
        .ok_or_else(|| LateriteError {
            error: "reading-config-failed".to_string(),
            message: format!(
                "Failed to locate repository root (no .git found above {})",
                start.display()
            ),
        })
}

fn user_config_path() -> Result<String, LateriteError> {
    let home = std::env::var("HOME").map_err(|e| LateriteError {
        error: "reading-config-failed".to_string(),
        message: format!("Failed to determine user home directory: {}", e),
    })?;

    Ok(format!("{}/.config/laterite/config.toml", home))
}
