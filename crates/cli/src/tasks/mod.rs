// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod recalculate_order;

use clap::Subcommand;

use laterite_core::config::Config;

#[derive(Subcommand, Debug)]
pub enum TaskCommand {
    /// Recalculate all task association order keys, repairing duplicate and missing keys
    RecalculateOrderKeys,
}

pub async fn run(command: TaskCommand, config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        TaskCommand::RecalculateOrderKeys => recalculate_order::run(config).await,
    }
}
