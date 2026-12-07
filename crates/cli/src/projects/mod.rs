// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod delete;
mod restore;

use clap::Subcommand;

use laterite_core::config::Config;
use sqlx::types::Uuid;

#[derive(Subcommand, Debug)]
pub enum ProjectCommand {
    /// Move a project to the trash, or delete it permanently with --permanent
    Delete {
        /// Project ID to delete
        project: Uuid,

        /// Permanently delete the project instead of moving it to the trash
        #[arg(long)]
        permanent: bool,

        /// Skip the interactive confirmation prompt
        #[arg(long)]
        yes: bool,
    },

    /// Restore a project from the trash
    Restore {
        /// Project ID to restore
        project: Uuid,
    },
}

pub async fn run(
    command: ProjectCommand,
    config: &Config,
) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        ProjectCommand::Delete {
            project,
            permanent,
            yes,
        } => delete::run(config, &project, permanent, yes).await,
        ProjectCommand::Restore { project } => restore::run(config, &project).await,
    }
}
