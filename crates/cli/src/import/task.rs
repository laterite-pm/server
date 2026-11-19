// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::path::Path;

use colored::Colorize;
use laterite_core::{
    actor::{Actor, SystemActor},
    config::Config,
    import::{import_task, TaskImport},
};
use sqlx::types::Uuid;

use crate::build_state;

pub async fn run(
    config: &Config,
    file: &Path,
    project: Uuid,
) -> Result<(), Box<dyn std::error::Error>> {
    let data: TaskImport = match serde_json::from_str(&std::fs::read_to_string(file)?) {
        Ok(data) => data,
        Err(e) => {
            eprintln!(
                "{} {} {}",
                file.display().to_string().cyan(),
                "is not a task export:".red(),
                e.to_string().red()
            );

            return Ok(());
        }
    };

    let state = build_state(config).await?;

    match import_task(&state, data, project, Actor::System(SystemActor::Cli)).await {
        Ok(task_id) => println!(
            "{} {} {} {}",
            "Imported task".green(),
            task_id.to_string().cyan(),
            "into project".green(),
            project.to_string().cyan()
        ),
        Err(e) => eprintln!(
            "{} {}",
            "Failed to import task:".red(),
            e.to_string().red()
        ),
    }

    Ok(())
}
