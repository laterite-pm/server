// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use colored::Colorize;
use laterite_core::{
    actor::{Actor, SystemActor},
    config::Config,
    entities::users::set_user_blocked,
};
use sqlx::types::Uuid;

use crate::build_state;

pub async fn run(
    config: &Config,
    user: Uuid,
    blocked: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let state = build_state(config).await?;

    match set_user_blocked(&state, user, Actor::System(SystemActor::Cli), blocked).await {
        Ok(()) => println!(
            "{} {}",
            if blocked { "Blocked user" } else { "Unblocked user" }.green(),
            user.to_string().cyan()
        ),
        Err(e) => eprintln!(
            "{} {}",
            if blocked {
                "Failed to block user:"
            } else {
                "Failed to unblock user:"
            }
            .red(),
            e.to_string().red()
        ),
    }

    Ok(())
}
