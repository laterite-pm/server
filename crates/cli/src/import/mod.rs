// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod project;
mod task;

use std::path::PathBuf;

use clap::Subcommand;

use laterite_core::config::Config;
use sqlx::types::Uuid;

#[derive(Subcommand, Debug)]
pub enum ImportCommand {
    /// Create a new project from an exported JSON file
    Project {
        /// JSON file holding a project export
        file: PathBuf,

        /// Name of the new project
        #[arg(long)]
        name: String,
    },

    /// Add a task from an exported JSON file to a project
    Task {
        /// JSON file holding a task export
        file: PathBuf,

        /// Project ID to add the task to
        #[arg(long)]
        project: Uuid,
    },
}

pub async fn run(
    command: ImportCommand,
    config: &Config,
) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        ImportCommand::Project { file, name } => project::run(config, &file, name).await,
        ImportCommand::Task { file, project } => task::run(config, &file, project).await,
    }
}
