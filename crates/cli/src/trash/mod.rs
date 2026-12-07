// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod process;

use std::fmt;

use clap::{Subcommand, ValueEnum};

use laterite_core::config::Config;

#[derive(ValueEnum, Clone, Debug)]
pub enum TrashEntity {
    Projects,
    Tasks,
}

impl fmt::Display for TrashEntity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.to_possible_value().unwrap().get_name())
    }
}

#[derive(Subcommand, Debug)]
pub enum TrashCommand {
    /// Permanently delete trashed resources past their retention period
    Process {
        /// Only process these entities. Processes all entities when omitted
        #[arg(long, value_enum)]
        entity: Vec<TrashEntity>,

        /// Skip the interactive confirmation prompt
        #[arg(long)]
        yes: bool,
    },
}

pub async fn run(command: TrashCommand, config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        TrashCommand::Process { entity, yes } => process::run(config, entity, yes).await,
    }
}
