// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

mod grant;

use clap::Subcommand;

use laterite_core::config::Config;
use sqlx::types::Uuid;

#[derive(Subcommand, Debug)]
pub enum AuthPermissionCommand {
    /// Grant a set of permissions to a user
    Grant {
        /// User ID to grant permissions to
        user: Uuid,

        /// Permissions to grant (repeatable)
        #[arg(long, short = 'p')]
        permission: Vec<String>,

        /// Grant all available permissions
        #[arg(long)]
        all: bool,

        /// Skip the interactive confirmation prompt
        #[arg(long)]
        yes: bool,
    },
}

pub async fn run(
    command: AuthPermissionCommand,
    config: &Config,
) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        AuthPermissionCommand::Grant {
            user,
            permission,
            yes,
            all,
        } => grant::run(config, &user, &permission, all, yes).await,
    }
}
