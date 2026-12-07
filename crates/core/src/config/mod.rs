// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod auth;
mod backup;
mod database;
pub mod get;
mod log;
mod mail;
mod projects;
mod queue;
mod risk;
mod server;
mod storage;
mod tasks;

pub use auth::{ConfigAuth, ConfigAuthGithub, ConfigAuthGoogle};
pub use backup::ConfigBackup;
pub use database::ConfigDatabase;
pub use get::{get_config, Config};
pub use log::ConfigLog;
pub use mail::ConfigMail;
pub use projects::ConfigProjects;
pub use queue::{ConfigQueue, QueueBackend};
pub use risk::ConfigRisk;
pub use server::ConfigServer;
pub use storage::{ConfigStorage, ConfigStorageGcs, ConfigStorageS3, StorageBackend};
pub use tasks::ConfigTasks;
