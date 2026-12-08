// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod block;
mod permission;
mod register;

use clap::Subcommand;

use laterite_core::config::Config;
use sqlx::types::Uuid;

use crate::auth::permission::AuthPermissionCommand;

#[derive(Subcommand, Debug)]
pub enum AuthCommand {
    /// Register a new user
    Register {
        /// Grant the new user all available permissions
        #[arg(long)]
        superadmin: bool,

        /// Skip the interactive confirmation prompt
        #[arg(long, requires = "superadmin")]
        yes: bool,
    },

    /// Block a user from signing in
    Block {
        /// User ID to block
        user: Uuid,
    },

    /// Lift the block on a user
    Unblock {
        /// User ID to unblock
        user: Uuid,
    },

    /// User permission management
    Permission {
        #[command(subcommand)]
        command: AuthPermissionCommand,
    },
}

pub async fn run(command: AuthCommand, config: &Config) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        AuthCommand::Register { superadmin, yes } => {
            register::run(config, superadmin, yes).await
        }
        AuthCommand::Block { user } => block::run(config, user, true).await,
        AuthCommand::Unblock { user } => block::run(config, user, false).await,
        AuthCommand::Permission { command } => permission::run(command, config).await,
    }
}
