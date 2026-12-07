// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use colored::Colorize;
use laterite_core::{
    actor::{Actor, SystemActor},
    config::Config,
    entities::projects::{trash_project, TrashProjectOptions},
};
use sqlx::types::Uuid;

use crate::build_state;

pub async fn run(config: &Config, project: &Uuid) -> Result<(), Box<dyn std::error::Error>> {
    let state = build_state(config).await?;

    match trash_project(
        &state,
        project,
        Actor::System(SystemActor::Cli),
        TrashProjectOptions::Restore,
    )
    .await
    {
        Ok(_) => println!(
            "{} {} {}",
            "Restored".green(),
            project.to_string().cyan(),
            "from the trash".green()
        ),
        Err(e) => eprintln!(
            "{} {}",
            "Failed to restore project:".red(),
            e.to_string().red()
        ),
    }

    Ok(())
}
