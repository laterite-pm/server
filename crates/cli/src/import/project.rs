// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use std::path::Path;

use colored::Colorize;
use laterite_core::{
    actor::{Actor, SystemActor},
    config::Config,
    export::Schedule,
    import::{import_project, ProjectImport},
};
use serde_json::json;

use crate::build_state;

pub async fn run(
    config: &Config,
    file: &Path,
    name: String,
    start: Option<String>,
    timezone: String,
) -> Result<(), Box<dyn std::error::Error>> {
    let data: ProjectImport = match serde_json::from_str(&std::fs::read_to_string(file)?) {
        Ok(data) => data,
        Err(e) => {
            eprintln!(
                "{} {} {}",
                file.display().to_string().cyan(),
                "is not a project export:".red(),
                e.to_string().red()
            );

            return Ok(());
        }
    };

    let schedule = match start {
        Some(start) => {
            match serde_json::from_value::<Schedule>(json!({ "start": start, "timezone": timezone })) {
                Ok(schedule) => Some(schedule),
                Err(e) => {
                    eprintln!(
                        "{} {}",
                        "Invalid start date or timezone:".red(),
                        e.to_string().red()
                    );

                    return Ok(());
                }
            }
        }
        None => None,
    };

    let state = build_state(config).await?;

    match import_project(
        &state,
        data,
        name.clone(),
        schedule,
        Actor::System(SystemActor::Cli),
    )
    .await
    {
        Ok(project_id) => println!(
            "{} {} {} {}",
            "Imported project".green(),
            name.cyan(),
            "as".green(),
            project_id.to_string().cyan()
        ),
        Err(e) => eprintln!(
            "{} {}",
            "Failed to import project:".red(),
            e.to_string().red()
        ),
    }

    Ok(())
}
