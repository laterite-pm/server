// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod dump;
mod migrate;
mod restore;

use std::path::PathBuf;

use clap::Subcommand;

use laterite_core::config::Config;

#[derive(Subcommand, Debug)]
pub enum DbCommand {
    /// Dump the database
    Dump {
        /// Directory to write dumps to instead of the configured backup location
        #[arg(long, value_name = "dir")]
        output: Option<PathBuf>,
    },

    /// Restore the database from a dump, replacing its current contents
    Restore {
        /// Dump file created by `db dump`
        #[arg(value_name = "file")]
        file: PathBuf,

        /// Skip the interactive confirmation prompt
        #[arg(long)]
        yes: bool,
    },

    /// Apply pending database migrations
    Migrate,
}

pub async fn run(command: DbCommand, config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        DbCommand::Dump { output } => dump::run(config, output).await,
        DbCommand::Restore { file, yes } => restore::run(config, &file, yes).await,
        DbCommand::Migrate => migrate::run(config).await,
    }
}
